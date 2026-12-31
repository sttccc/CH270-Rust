//! Windowless four-lane controller. The helper samples and restores the board.
//! A direct reply is a proposal. The helper must request a single commit
//! before its first write. Only an explicit full draft changes running plans.
use super::{FanMonitor, FanProfiles, fan_login, fan_regulator::Controller, nvml::Nvml};
use std::{
    io::{self, BufRead, BufReader, Read, Write},
    os::windows::process::CommandExt,
    path::Path,
    process::{Command, Stdio},
    ptr::null_mut,
    sync::{
        Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering},
    },
};
use windows_sys::Win32::{
    Security::Cryptography::{CRYPT_STRING_BASE64, CRYPT_STRING_STRICT, CryptStringToBinaryA},
    System::Threading::CREATE_NO_WINDOW,
};

#[derive(Default)]
enum Queue {
    #[default]
    New,
    Starting,
    Ready,
    Queued(String),
    Awaiting,
    Closed,
}

#[derive(Default)]
pub(super) struct Control {
    stop: AtomicBool,
    queue: Mutex<Queue>,
}

impl Control {
    fn lock(&self) -> MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn claim(&self) -> io::Result<Session<'_>> {
        let mut q = self.lock();
        if !matches!(*q, Queue::New) {
            return Err(io::Error::other("该风扇调速会话已使用。"));
        }
        *q = Queue::Starting;
        Ok(Session(self))
    }

    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Acquire)
    }

    // Called only on a validated next/apply. Don't hold this lock for
    // sensor I/O, IPC, hardware access, or profile serialization.
    fn advance(&self) -> Option<String> {
        let mut q = self.lock();
        match &mut *q {
            Queue::Queued(s) => {
                let value = std::mem::take(s);
                *q = Queue::Awaiting;
                Some(value)
            }
            Queue::Starting | Queue::Awaiting => {
                *q = Queue::Ready;
                None
            }
            _ => None,
        }
    }
}

struct Session<'a>(&'a Control);
impl Drop for Session<'_> {
    fn drop(&mut self) {
        *self.0.lock() = Queue::Closed;
    }
}

fn encode(plans: &FanProfiles, fixed: [Option<u8>; 4]) -> io::Result<String> {
    plans.validate()?;
    plans
        .encode()
        .split(' ')
        .enumerate()
        .map(|(i, token)| match fixed[i] {
            None => Ok(token.to_owned()),
            Some(duty) if (plans.minimum[i]..=100).contains(&duty) => {
                Ok(format!("{}:{duty}", plans.minimum[i]))
            }
            Some(_) => Err(io::Error::other("固定输出必须在本路下限和 100% 之间。")),
        })
        .collect::<io::Result<Vec<_>>>()
        .map(|v| v.join(" "))
}

fn command(dir: &Path, demo: bool) -> Command {
    let mut cmd = Command::new(dir.join("ch270-sensors.exe"));
    cmd.current_dir(dir)
        .arg(if demo {
            "--fan-integrated-demo"
        } else {
            "--fan-integrated"
        })
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    cmd
}

fn authorize(demo: bool, login: bool, elevated: bool) -> io::Result<()> {
    if demo && login {
        return Err(io::Error::other("模拟模式不能登录接管。"));
    }
    if !demo && !elevated {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "实机调速需要管理员权限。",
        ));
    }
    Ok(())
}

impl FanMonitor {
    /// One monitor per run, so that a stop request made even before the worker
    /// thread is scheduled cannot be lost or leak into a later session.
    pub fn stop(&self) {
        self.control().stop.store(true, Ordering::Release);
    }

    pub fn applying(&self) -> bool {
        matches!(*self.control().lock(), Queue::Queued(_) | Queue::Awaiting)
    }

    fn retire(&self) {
        *self.control().lock() = Queue::Closed;
        self.update(None);
    }

    pub fn apply(&self, plans: FanProfiles, fixed: [Option<u8>; 4]) -> io::Result<()> {
        let token = encode(&plans, fixed)?;
        let control = self.control();
        let mut queue = control.lock();
        if control.stopped() || self.frame().is_none() {
            return Err(io::Error::other("调速尚未运行或已停止。"));
        }
        match *queue {
            Queue::Ready => {
                *queue = Queue::Queued(token);
                Ok(())
            }
            Queue::Queued(_) | Queue::Awaiting => Err(io::Error::other("上一份设置仍在应用中。")),
            _ => Err(io::Error::other("请等待调速启动完成。")),
        }
    }

    /// Called on the background session thread, never the display worker.
    pub fn run_integrated(
        &self,
        demo: bool,
        plans: FanProfiles,
        login: bool,
    ) -> io::Result<String> {
        let _session = self.control().claim()?;
        plans.validate()?;
        authorize(demo, login, crate::win::elevated())?;
        if self.control().stopped() {
            return Ok("已取消，未接管风扇。".into());
        }
        let dir = crate::runtime::collector_dir()?;
        if login && fan_login::approved()? != plans {
            return Err(io::Error::other(
                "登录授权与当前四路曲线不一致，请重新确认。",
            ));
        }
        self.run_worker(&dir, demo, &plans)
    }

    fn run_worker(&self, dir: &Path, demo: bool, plans: &FanProfiles) -> io::Result<String> {
        if self.control().stopped() {
            return Ok("已取消，未接管风扇。".into());
        }
        let mut child = command(dir, demo).spawn()?;
        let _attached = self.attach(child.id());
        let result = communicate(
            self,
            demo,
            plans,
            BufReader::new(child.stdout.take().expect("integrated sensor output")),
            child.stdin.take().expect("integrated sensor input"),
        );
        // Closing the pipe also requests release on protocol failure. Do
        // not terminate the process during the slower recovery readback.
        self.retire();
        let status = child.wait()?;
        let summary = result?;
        if !status.success() {
            return Err(io::Error::other("调速助手退出异常，请核对风扇状态。"));
        }
        Ok(summary)
    }
}

fn invalid() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "调速通信异常，请核对接口和恢复结果。",
    )
}

fn summary(line: &str) -> io::Result<String> {
    let (state, data) = line.split_once(' ').ok_or_else(invalid)?;
    let payload = data.trim_end_matches('=');
    if !matches!(state, "ok" | "error")
        || data.is_empty()
        || !data.len().is_multiple_of(4)
        || data.len() - payload.len() > 2
        || !payload
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/'))
    {
        return Err(invalid());
    }
    let mut bytes = vec![0; data.len()];
    let mut len = bytes.len() as u32;
    // Bounded ASCII input. Decoded bytes never exceed the input length.
    let ok = unsafe {
        CryptStringToBinaryA(
            data.as_ptr(),
            data.len() as u32,
            CRYPT_STRING_BASE64 | CRYPT_STRING_STRICT,
            bytes.as_mut_ptr(),
            &mut len,
            null_mut(),
            null_mut(),
        )
    };
    if ok == 0 || len == 0 {
        return Err(invalid());
    }
    bytes.truncate(len as usize);
    let text = String::from_utf8(bytes).map_err(|_| invalid())?;
    if text.contains('\0') || text.trim().is_empty() {
        return Err(invalid());
    }
    if state == "ok" {
        Ok(text)
    } else {
        Err(io::Error::other(text))
    }
}

#[derive(PartialEq)]
enum Phase {
    Direct,
    Commit,
    Running,
    Ended,
}

fn communicate(
    monitor: &FanMonitor,
    demo: bool,
    plans: &FanProfiles,
    mut input: impl BufRead,
    mut output: impl Write,
) -> io::Result<String> {
    let approved = plans.encode();
    writeln!(
        output,
        "manual2 {} login {approved}",
        if demo { "demo" } else { "real" }
    )?;
    output.flush()?;
    let mut controller = Controller::for_login(approved);
    let mut nvml = Nvml::default();
    let control = monitor.control();
    let mut expected: Option<String> = None;
    let mut phase = Phase::Direct;
    let mut failed = false;
    let mut line = String::new();
    loop {
        line.clear();
        (&mut input).take(16385).read_line(&mut line)?;
        if !line.ends_with('\n') || !line.is_ascii() || line.len() > 16384 {
            return Err(invalid());
        }
        let line = line.trim_end_matches(['\r', '\n']);
        if let Some(result) = line.strip_prefix("result ") {
            monitor.retire();
            writeln!(output, "bye")?;
            output.flush()?;
            let text = summary(result)?;
            return if failed || !controller.idle() {
                Err(invalid())
            } else {
                Ok(text)
            };
        }

        let op = line.split_ascii_whitespace().next().unwrap_or("");
        let reply = if line == "end" {
            failed |= phase == Phase::Ended;
            phase = Phase::Ended;
            monitor.retire();
            controller = Controller::default();
            "idle".to_owned()
        } else if control.stopped() {
            "stop".to_owned()
        } else if op == "commit" {
            // Recheck cancellation after the helper's final board checks.
            // An invalid/replayed commit permanently disarms this session.
            if !failed && phase == Phase::Commit && line == "commit" {
                phase = Phase::Running;
                "go".to_owned()
            } else {
                failed = true;
                "stop".to_owned()
            }
        } else if failed
            || line.len() > 512
            || !match op {
                "direct" => phase == Phase::Direct,
                "next" => phase == Phase::Running,
                "apply" => phase == Phase::Running && expected.is_some(),
                _ => false,
            }
        {
            failed = true;
            "error selection".to_owned()
        } else {
            match controller.exchange(
                line,
                demo,
                || nvml.temperature_tenths(),
                expected.as_deref(),
            ) {
                Ok(_) if control.stopped() => "stop".to_owned(),
                Ok(mut reply) => {
                    if op == "direct" {
                        phase = Phase::Commit;
                    } else {
                        monitor.update(controller.frame);
                        expected = control.advance();
                        if let Some(token) = &expected {
                            reply.push_str("|set ");
                            reply.push_str(token);
                        }
                    }
                    reply
                }
                Err(e) => {
                    failed = true;
                    format!("error {e}")
                }
            }
        };
        if failed {
            monitor.retire();
        }
        writeln!(output, "{reply}")?;
        output.flush()?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sensors::FanInput;

    #[test]
    fn real_sessions_require_admin_and_demo_never_starts_at_login() {
        for login in [true, false] {
            assert_eq!(
                authorize(false, login, false).unwrap_err().kind(),
                io::ErrorKind::PermissionDenied
            );
            authorize(false, login, true).unwrap();
        }
        for elevated in [true, false] {
            assert!(authorize(true, true, elevated).is_err());
            authorize(true, false, elevated).unwrap();
        }
        let dir = Path::new(r"C:\Example Path\sensors");
        for (demo, expected) in [(true, "--fan-integrated-demo"), (false, "--fan-integrated")] {
            let cmd = command(dir, demo);
            assert_eq!(Path::new(cmd.get_program()), dir.join("ch270-sensors.exe"));
            assert_eq!(cmd.get_current_dir(), Some(dir));
            assert!(cmd.get_args().eq([std::ffi::OsStr::new(expected)]));
        }
    }

    #[test]
    #[ignore = "set CH270_FAN_DEMO_DIR to the built C# helper directory, simulated fans only"]
    fn smoke_test_windowless_demo() {
        use std::{thread, time::Duration};
        let dir = std::env::var_os("CH270_FAN_DEMO_DIR").unwrap();
        let m = FanMonitor::default();
        let worker = m.clone();
        let handle = thread::spawn(move || {
            let _session = worker.control().claim()?;
            worker.run_worker(Path::new(&dir), true, &FanProfiles::default())
        });
        let mut submitted = false;
        let mut observed = false;
        for _ in 0..400 {
            if handle.is_finished() {
                break;
            }
            if let Some(frame) = m.frame() {
                if !submitted {
                    let mut next = FanProfiles::default();
                    next.source[3] = FanInput::Gpu;
                    submitted = m.apply(next, [None, Some(75), None, None]).is_ok();
                } else if !m.applying()
                    && frame.lanes[1].is_some_and(|v| v.source.is_none() && v.target == 75)
                    && frame.lanes[3].is_some_and(|v| v.source == Some(FanInput::Gpu))
                {
                    observed = true;
                    break;
                }
            }
            thread::sleep(Duration::from_millis(50));
        }
        m.stop();
        let summary = handle.join().unwrap().unwrap();
        assert!(observed, "No full update was acknowledged: {summary}");
        assert_eq!(m.pid(), 0);
        assert!(m.frame().is_none());
        println!("{summary}");
    }

    struct Peer<F>(Vec<u8>, F);
    impl<F: FnMut(&str)> Write for Peer<F> {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0.extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            self.1(std::str::from_utf8(&self.0).unwrap().trim_end());
            self.0.clear();
            Ok(())
        }
    }
    fn simulate(m: &FanMonitor, stream: &str, on_line: impl FnMut(&str)) -> io::Result<String> {
        let _session = m.control().claim()?;
        let _attached = m.attach(9);
        communicate(
            m,
            true,
            &FanProfiles::default(),
            stream.as_bytes(),
            Peer(Vec::new(), on_line),
        )
    }

    #[test]
    fn running_accepts_exact_full_updates_and_waits_for_echo() {
        let m = FanMonitor::default();
        let mut p = FanProfiles::default();
        let before = p.encode();
        p.source[2] = FanInput::Gpu;
        p.response[0].rise = 4;
        p.line_mut(3)[1].duty = 46;
        p.minimum[1] = 20;
        let fixed = [None, Some(48), None, None];
        let after = encode(&p, fixed).unwrap();
        assert_eq!(after.split(' ').nth(1), Some("20:48"));
        let stream = format!(
            "direct 450 400 570 {before}\ncommit\nnext 450 400 570 {before}\nnext 450 400 570 {before}\n\
             apply 450 400 570 {after}\nnext 450 400 570 {after}\nnext 450 400 570 {after}\n\
             next 450 400 570 {after}\nend\nresult ok 5bey5oGi5aSN\n"
        );
        assert!(m.apply(p.clone(), fixed).is_err());
        let mut i = 0;
        let result = simulate(&m, &stream, |reply| {
            match i {
                0 => assert_eq!(reply, format!("manual2 demo login {before}")),
                1 => {
                    assert!(reply.starts_with("outputs 570 "));
                    assert!(!reply.contains("|set "));
                    assert!(m.apply(p.clone(), fixed).is_err());
                }
                2 => {
                    assert_eq!(reply, "go");
                    assert!(m.frame().is_none());
                    assert!(m.apply(p.clone(), fixed).is_err());
                }
                3 | 5 => {
                    assert!(!m.applying());
                    assert!(reply.starts_with("outputs 570 "));
                    if i == 5 {
                        let frame = m.frame().unwrap();
                        let fixed_lane = frame.lanes[1].unwrap();
                        assert_eq!(fixed_lane.source, None);
                        assert_eq!(fixed_lane.filtered, None);
                        assert_eq!(fixed_lane.target, 48);
                        assert_eq!(frame.lanes[2].unwrap().source, Some(FanInput::Gpu));
                    }
                    m.apply(p.clone(), fixed).unwrap();
                    assert!(m.applying());
                    assert!(m.apply(p.clone(), fixed).is_err());
                }
                4 | 6 => {
                    assert_eq!(reply.split_once("|set ").unwrap().1, after);
                    assert!(m.applying());
                    assert!(m.apply(p.clone(), fixed).is_err());
                }
                7 => {
                    assert!(!m.applying());
                    m.stop();
                    assert!(m.apply(p.clone(), fixed).is_err());
                }
                8 => assert_eq!(reply, "stop"),
                9 => {
                    assert_eq!(reply, "idle");
                    assert!(m.frame().is_none());
                }
                10 => assert_eq!(reply, "bye"),
                _ => panic!("unexpected reply"),
            }
            i += 1;
        });
        assert_eq!(result.unwrap(), "已恢复");
        assert_eq!(i, 11);
        assert_eq!(m.pid(), 0);
        assert!(m.apply(p, fixed).is_err());
        assert!(m.control().claim().is_err());
    }

    #[test]
    fn stop_before_first_tick_cannot_be_lost() {
        let m = FanMonitor::default();
        m.stop();
        let stream = format!(
            "direct 450 400 570 {}\nend\nresult ok 5bey5oGi5aSN\n",
            FanProfiles::default().encode()
        );
        let mut replies = Vec::new();
        simulate(&m, &stream, |s| replies.push(s.to_string())).unwrap();
        assert_eq!(&replies[1..], &["stop", "idle", "bye"]);
    }

    #[test]
    fn stop_after_direct_prevents_first_write() {
        let m = FanMonitor::default();
        let stream = format!(
            "direct 450 400 570 {}\ncommit\nend\nresult ok 5bey5oGi5aSN\n",
            FanProfiles::default().encode()
        );
        let mut replies = Vec::new();
        simulate(&m, &stream, |s| {
            if s.starts_with("outputs ") {
                m.stop();
            }
            replies.push(s.to_string());
        })
        .unwrap();
        assert!(replies[1].starts_with("outputs "));
        assert_eq!(&replies[2..], &["stop", "idle", "bye"]);
    }

    #[test]
    fn commit_is_single_use_and_only_after_valid_direct() {
        let sample = format!("450 400 570 {}", FanProfiles::default().encode());
        for (requests, grants) in [
            ("commit".to_string(), 0),
            ("direct invalid\ncommit".to_string(), 0),
            (format!("direct {sample}\ncommit invalid\ncommit"), 0),
            (format!("direct {sample}\nnext {sample}\ncommit"), 0),
            (format!("direct {sample}\nend\ncommit"), 0),
            (format!("direct {sample}\ncommit\ncommit"), 1),
            (format!("direct {sample}\ncommit\nnext {sample}\ncommit"), 1),
        ] {
            let m = FanMonitor::default();
            let stream = format!("{requests}\nend\nresult ok 5bey5oGi5aSN\n");
            let mut replies = Vec::new();
            assert!(simulate(&m, &stream, |s| replies.push(s.to_owned())).is_err());
            assert_eq!(replies.iter().filter(|s| *s == "go").count(), grants);
            assert!(replies.ends_with(&["stop".into(), "idle".into(), "bye".into()]));
        }
    }

    #[test]
    fn rejects_unsolicited_start_apply_and_wrong_acknowledgements() {
        let p = FanProfiles::default();
        let old = p.encode();
        let original = format!("450 400 570 {old}");
        let changed = format!("450 400 -1 {}", encode(&p, [Some(85); 4]).unwrap());
        for request in [
            format!("start {original}"),
            format!("direct {changed}"),
            format!("direct {original}\ncommit\napply {changed}"),
            format!("direct {original}\ncommit\nnext {changed}"),
            format!("direct {original}\nend\ndirect {original}"),
        ] {
            let m = FanMonitor::default();
            let mut replies = Vec::new();
            let stream = format!("{request}\nend\nresult ok 5bey5oGi5aSN\n");
            assert!(simulate(&m, &stream, |s| replies.push(s.to_string())).is_err());
            assert!(replies.contains(&"error selection".to_owned()));
        }
        for wrong in [format!("next {original}"), format!("apply {changed}")] {
            let m = FanMonitor::default();
            let stream = format!(
                "direct {original}\ncommit\nnext {original}\nnext {original}\n{wrong}\nend\nresult ok 5bey5oGi5aSN\n"
            );
            let mut replies = Vec::new();
            let result = simulate(&m, &stream, |s| {
                if replies.len() == 3 {
                    m.apply(p.clone(), [Some(80); 4]).unwrap();
                }
                replies.push(s.to_string());
            });
            assert!(result.is_err());
            assert!(replies[4].contains("|set "));
            assert_eq!(replies[5], "error selection");
        }
    }

    #[test]
    fn preserves_failure_details_even_before_direct_and_rejects_broken_data() {
        let m = FanMonitor::default();
        let mut last = String::new();
        let error = simulate(&m, "result error 5bey5oGi5aSN\r\n", |s| last = s.into()).unwrap_err();
        assert_eq!(last, "bye");
        assert_eq!(error.to_string(), "已恢复");
        for bad in [
            "ok", "ok ", "ok /w==", "ok AA==", "ok AA=A", "ok x!", "xx YQ==",
        ] {
            assert_eq!(summary(bad).unwrap_err().kind(), io::ErrorKind::InvalidData);
        }
        assert_eq!(summary("ok YQ==").unwrap(), "a");
        assert!(simulate(&FanMonitor::default(), "result ok YQ==", |_| {}).is_err());
    }

    #[test]
    fn fixed_overrides_live_only_and_cannot_bypass_curve_validation() {
        let mut p = FanProfiles::default();
        let original = p.encode();
        assert_eq!(encode(&p, [None; 4]).unwrap(), original);
        assert!(encode(&p, [Some(59), None, None, None]).is_err());
        assert!(encode(&p, [Some(101); 4]).is_err());
        assert_eq!(
            encode(&p, [Some(100); 4]).unwrap(),
            "60:100 40:100 40:100 40:100"
        );
        assert_eq!(p.encode(), original);
        for i in 0..4 {
            let saved = p.lines()[i][1].duty;
            p.line_mut(i)[1].duty = 1;
            assert!(encode(&p, [Some(100); 4]).is_err());
            p.line_mut(i)[1].duty = saved;
            let saved = p.response[i];
            p.response[i].up = 0;
            assert!(encode(&p, [Some(100); 4]).is_err());
            p.response[i] = saved;
            p.validate().unwrap();
        }
    }
}
