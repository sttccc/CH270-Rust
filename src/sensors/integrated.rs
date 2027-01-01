//! Windowless four-lane controller. The helper samples and restores the board.
//! A direct reply is a proposal. The helper must request a single commit
//! before its first write. Only an explicit full draft changes running plans.
use super::{FanMonitor, FanProfiles, fan_login, fan_regulator::Controller, nvml::Nvml};
use std::{
    io::{self, BufRead, BufReader, Read, Write},
    os::windows::process::CommandExt,
    path::Path,
    process::{Command, ExitStatus, Stdio},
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

/// Final state reported by the helper after releasing the board. A missing
/// confirmation, partial restoration or abnormal process exit is an error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FanOutcome {
    Untouched,
    Restored,
}

#[derive(Default)]
enum Queue {
    #[default]
    New,
    Starting(u8),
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
        *q = Queue::Starting(0);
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
            Queue::Starting(_) | Queue::Awaiting => {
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

    /// Some(0) before discovery, Some(1..=3) on a fresh attempt. Once
    /// feedback starts, changing the login preference affects future runs.
    pub fn discovery(&self) -> Option<u8> {
        match *self.control().lock() {
            Queue::New => Some(0),
            Queue::Starting(n) => Some(n),
            _ => None,
        }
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
    ) -> io::Result<FanOutcome> {
        let _session = self.control().claim()?;
        plans.validate()?;
        authorize(demo, login, crate::win::elevated())?;
        if self.control().stopped() {
            return Ok(FanOutcome::Untouched);
        }
        let dir = crate::runtime::collector_dir()?;
        if login && fan_login::approved()? != plans {
            return Err(io::Error::other(
                "登录授权与当前四路曲线不一致，请重新确认。",
            ));
        }
        self.run_worker(&dir, demo, &plans)
    }

    fn run_worker(&self, dir: &Path, demo: bool, plans: &FanProfiles) -> io::Result<FanOutcome> {
        if self.control().stopped() {
            return Ok(FanOutcome::Untouched);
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
        completed(result, child.wait())
    }
}

fn completed(
    result: io::Result<FanOutcome>,
    exit: io::Result<ExitStatus>,
) -> io::Result<FanOutcome> {
    // Preserve any specific failure reported by the helper. A successful
    // terminal frame is provisional until the child has exited normally.
    let outcome = result?;
    if !exit?.success() {
        return Err(io::Error::other("调速助手退出异常，请核对风扇状态。"));
    }
    Ok(outcome)
}

fn invalid() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "调速通信异常，请核对接口和恢复结果。",
    )
}

fn summary(line: &str) -> io::Result<FanOutcome> {
    let (state, rest) = line.split_once(' ').ok_or_else(invalid)?;
    let (outcome, data) = rest.split_once(' ').ok_or_else(invalid)?;
    let payload = data.trim_end_matches('=');
    if data.is_empty()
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
    match (state, outcome) {
        ("ok", "restored") => Ok(FanOutcome::Restored),
        ("ok", "untouched") => Ok(FanOutcome::Untouched),
        ("error", "uncertain" | "restored" | "untouched") => Err(io::Error::other(text)),
        _ => Err(invalid()),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Direct,
    Waiting(u8),
    Commit,
    Granted,
    Running,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tail {
    Open,
    StopSent,
    Ended,
    Failed,
}

impl Phase {
    // A retry is only a pre-write operation. The helper owns the 250 ms
    // clock. Counting its messages keeps stop responsive without sleeping
    // here or admitting an immediate replay of an earlier proposal.
    fn accept(&mut self, op: &str, line: &str, retries: &mut usize) -> bool {
        match (*self, op) {
            (Self::Direct | Self::Commit, "retry") => {
                let Some(&ticks) = [8, 20, 40].get(*retries) else {
                    return false;
                };
                let stage = if *self == Self::Direct {
                    "probe"
                } else {
                    "rebind"
                };
                if line != format!("retry {stage} {}", *retries + 1) {
                    return false;
                }
                *retries += 1;
                *self = Self::Waiting(ticks);
            }
            (Self::Waiting(n), "waiting") if line == "waiting" => {
                *self = if n == 1 {
                    Self::Direct
                } else {
                    Self::Waiting(n - 1)
                };
            }
            (Self::Direct, "direct") => *self = Self::Commit,
            (Self::Commit, "commit") if line == "commit" => {}
            (Self::Granted | Self::Running, "next" | "apply") => *self = Self::Running,
            _ => return false,
        }
        true
    }

    fn confirms(self, tail: Tail, retries: usize, outcome: FanOutcome) -> bool {
        if self == Self::Direct && retries == 0 {
            // Interrupted before the first contact, hence no end/idle.
            return tail == Tail::Open && outcome == FanOutcome::Untouched;
        }
        // Cancellation may land between go and touching the first output.
        // A later feedback request proves that this window has passed.
        tail == Tail::Ended
            && match outcome {
                FanOutcome::Untouched => self != Self::Running,
                FanOutcome::Restored => matches!(self, Self::Granted | Self::Running),
            }
    }
}

fn communicate(
    monitor: &FanMonitor,
    demo: bool,
    plans: &FanProfiles,
    mut input: impl BufRead,
    mut output: impl Write,
) -> io::Result<FanOutcome> {
    let approved = plans.encode();
    writeln!(
        output,
        "manual2 {} login {approved}",
        if demo { "demo" } else { "real" }
    )?;
    output.flush()?;
    let mut controller = Controller::for_login(approved.clone());
    let mut nvml = Nvml::default();
    let control = monitor.control();
    let mut expected: Option<String> = None;
    let mut phase = Phase::Direct;
    let mut tail = Tail::Open;
    let mut retries = 0;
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
            let outcome = summary(result)?;
            return phase
                .confirms(tail, retries, outcome)
                .then_some(outcome)
                .ok_or_else(invalid);
        }

        let op = line.split_ascii_whitespace().next().unwrap_or("");
        let reply = if line == "end" {
            tail = match tail {
                Tail::Open | Tail::StopSent => Tail::Ended,
                Tail::Ended | Tail::Failed => Tail::Failed,
            };
            "idle".to_owned()
        } else if tail != Tail::Open
            || line.len() > 512
            || (op == "apply" && expected.is_none())
            || !phase.accept(op, line, &mut retries)
        {
            tail = Tail::Failed;
            if matches!(op, "commit" | "retry" | "waiting") {
                "stop".to_owned()
            } else {
                "error selection".to_owned()
            }
        } else if control.stopped() {
            tail = Tail::StopSent;
            "stop".to_owned()
        } else if op == "commit" {
            phase = Phase::Granted;
            "go".to_owned()
        } else if matches!(op, "retry" | "waiting") {
            if op == "retry" {
                // Discard the proposal and all filter history. The next direct
                // must still present the exact four curves approved at launch.
                *control.lock() = Queue::Starting(retries as u8);
                controller = Controller::for_login(approved.clone());
            }
            "wait".to_owned()
        } else {
            match controller.exchange(
                line,
                demo,
                || nvml.temperature_tenths(),
                expected.as_deref(),
            ) {
                Ok(_) if control.stopped() => {
                    tail = Tail::StopSent;
                    "stop".to_owned()
                }
                Ok(mut reply) => {
                    if op != "direct" {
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
                    tail = Tail::Failed;
                    format!("error {e}")
                }
            }
        };
        if tail != Tail::Open {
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
        let outcome = handle.join().unwrap().unwrap();
        assert!(observed, "No full update was acknowledged: {outcome:?}");
        assert_eq!(outcome, FanOutcome::Restored);
        assert_eq!(m.pid(), 0);
        assert!(m.frame().is_none());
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
    fn simulate(m: &FanMonitor, stream: &str, on_line: impl FnMut(&str)) -> io::Result<FanOutcome> {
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
    fn probe_and_rebind_share_a_budget_and_start_a_fresh_proposal() {
        let plans = FanProfiles::default().encode();
        let stream = format!(
            "retry probe 1\n{}direct 400 410 400 {plans}\nretry rebind 2\n{}retry probe 3\n{}\
             direct 850 410 850 {plans}\ncommit\nend\nresult ok restored YQ==\n",
            "waiting\n".repeat(8),
            "waiting\n".repeat(20),
            "waiting\n".repeat(40)
        );
        let m = FanMonitor::default();
        let mut waits = 0;
        let mut replies = Vec::new();
        let outcome = simulate(&m, &stream, |line| {
            if line == "wait" {
                waits += 1;
                assert_eq!(
                    m.discovery(),
                    Some(match waits {
                        1..=9 => 1,
                        10..=30 => 2,
                        _ => 3,
                    })
                );
                assert!(m.frame().is_none());
            } else if !line.starts_with("manual2 ") {
                replies.push(line.to_owned());
            }
        });
        assert_eq!(outcome.unwrap(), FanOutcome::Restored);
        assert_eq!(waits, 3 + 8 + 20 + 40);
        assert_eq!(m.discovery(), None);
        assert_eq!(
            replies,
            [
                "outputs 400 65:65 45:45 45:45 45:45",
                "outputs 850 100:100 100:100 100:100 100:100",
                "go",
                "idle",
                "bye",
            ]
        );
    }

    #[test]
    fn cancellation_during_discovery_requires_end_and_never_sends_go() {
        for waits_before_stop in [0, 1, 8] {
            let m = FanMonitor::default();
            let stream = format!(
                "retry probe 1\n{}end\nresult ok untouched YQ==\n",
                "waiting\n".repeat(waits_before_stop)
            );
            let mut replies = Vec::new();
            let result = simulate(&m, &stream, |line| {
                if replies.len() == waits_before_stop {
                    m.stop();
                }
                replies.push(line.to_owned());
            });
            assert_eq!(result.unwrap(), FanOutcome::Untouched);
            assert_eq!(&replies[1 + waits_before_stop..], &["stop", "idle", "bye"]);
        }
    }

    #[test]
    fn malformed_retries_never_allow_another_commit() {
        let plans = FanProfiles::default().encode();
        let direct = format!("direct 400 410 400 {plans}\n");
        let first = format!("retry probe 1\n{}", "waiting\n".repeat(8));
        let exhausted = format!(
            "{first}retry probe 2\n{}retry probe 3\n{}",
            "waiting\n".repeat(20),
            "waiting\n".repeat(40)
        );
        for bad in [
            "waiting\n".to_owned(),
            "retry rebind 1\n".to_owned(),
            "retry probe 2\n".to_owned(),
            "retry probe 01\n".to_owned(),
            "retry probe 1\nwaiting\n".to_owned(),
            format!("{direct}retry probe 1\n"),
            format!("{direct}retry rebind 1\ncommit\n"),
            format!("{first}waiting\n"),
            format!("{first}retry probe 1\n"),
            format!("{exhausted}retry probe 4\n"),
            format!(
                "{direct}retry rebind 1\n{}{}",
                "waiting\n".repeat(8),
                direct.replacen("cpu@", "gpu@", 1)
            ),
        ] {
            let stream = format!("{bad}{direct}commit\nend\nresult ok restored YQ==\n");
            let mut grants = 0;
            let result = simulate(&FanMonitor::default(), &stream, |s| {
                grants += usize::from(s == "go")
            });
            assert!(result.is_err(), "{bad}");
            assert_eq!(grants, 0, "{bad}");
        }
        for bad in ["retry probe 1", "retry rebind 1", "waiting"] {
            let stream = format!("{direct}commit\n{bad}\nend\nresult ok restored YQ==\n");
            assert!(simulate(&FanMonitor::default(), &stream, |_| {}).is_err());
        }
    }

    #[test]
    fn end_is_not_a_recovery_report_and_an_exit_code_cannot_replace_it() {
        use std::os::windows::process::ExitStatusExt;
        let sample = format!("450 410 570 {}", FanProfiles::default().encode());
        let grant = format!("direct {sample}\ncommit\n");
        let run = |s: &str| simulate(&FanMonitor::default(), s, |_| {});
        // The detail deliberately says "已恢复" in the untouched cases.
        for prefix in [
            String::new(),
            "retry probe 1\nend\n".into(),
            format!("{grant}end\n"),
        ] {
            let result = run(&format!("{prefix}result ok untouched 5bey5oGi5aSN\n"));
            assert_eq!(result.unwrap(), FanOutcome::Untouched);
        }
        for prefix in [
            String::new(),
            "end\n".into(),
            "retry probe 1\nend\n".into(),
            format!("direct {sample}\nend\n"),
            grant.clone(),
            format!("{grant}end\nend\n"),
        ] {
            assert!(run(&format!("{prefix}result ok restored YQ==\n")).is_err());
        }
        let active = format!("{grant}next {sample}\nend\n");
        for result in [
            "",
            "result ok untouched YQ==\n",
            "result ok uncertain YQ==\n",
            "result ok restored YQ==",
        ] {
            assert!(run(&format!("{active}{result}")).is_err());
        }
        for state in ["uncertain", "restored"] {
            let err = run(&format!("{active}result error {state} 5bey5oGi5aSN\n"));
            assert_eq!(
                completed(err, Ok(ExitStatus::from_raw(1)))
                    .unwrap_err()
                    .to_string(),
                "已恢复"
            );
        }
        let restored = format!("{active}result ok restored YQ==\n");
        assert!(completed(run(&restored), Ok(ExitStatus::from_raw(1))).is_err());
        assert!(completed(run(&active), Ok(ExitStatus::from_raw(0))).is_err());
        assert_eq!(
            completed(run(&restored), Ok(ExitStatus::from_raw(0))).unwrap(),
            FanOutcome::Restored
        );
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
             next 450 400 570 {after}\nend\nresult ok restored 5bey5oGi5aSN\n"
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
        assert_eq!(result.unwrap(), FanOutcome::Restored);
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
            "direct 450 400 570 {}\nend\nresult ok untouched 5bey5oGi5aSN\n",
            FanProfiles::default().encode()
        );
        let mut replies = Vec::new();
        let result = simulate(&m, &stream, |s| replies.push(s.to_string())).unwrap();
        assert_eq!(result, FanOutcome::Untouched);
        assert_eq!(&replies[1..], &["stop", "idle", "bye"]);
    }

    #[test]
    fn stop_after_direct_prevents_first_write() {
        let m = FanMonitor::default();
        let stream = format!(
            "direct 450 400 570 {}\ncommit\nend\nresult ok untouched 5bey5oGi5aSN\n",
            FanProfiles::default().encode()
        );
        let mut replies = Vec::new();
        let result = simulate(&m, &stream, |s| {
            if s.starts_with("outputs ") {
                m.stop();
            }
            replies.push(s.to_string());
        })
        .unwrap();
        assert_eq!(result, FanOutcome::Untouched);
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
            let stream = format!("{requests}\nend\nresult ok restored 5bey5oGi5aSN\n");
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
            let stream = format!("{request}\nend\nresult ok restored 5bey5oGi5aSN\n");
            assert!(simulate(&m, &stream, |s| replies.push(s.to_string())).is_err());
            assert!(replies.contains(&"error selection".to_owned()));
        }
        for wrong in [format!("next {original}"), format!("apply {changed}")] {
            let m = FanMonitor::default();
            let stream = format!(
                "direct {original}\ncommit\nnext {original}\nnext {original}\n{wrong}\nend\nresult ok restored 5bey5oGi5aSN\n"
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
        let error = simulate(&m, "result error untouched 5bey5oGi5aSN\r\n", |s| {
            last = s.into()
        })
        .unwrap_err();
        assert_eq!(last, "bye");
        assert_eq!(error.to_string(), "已恢复");
        for bad in [
            "ok",
            "ok restored ",
            "ok restored /w==",
            "ok restored AA==",
            "ok restored AA=A",
            "ok restored x!",
            "xx restored YQ==",
            "ok YQ==",
            "ok uncertain YQ==",
            "ok unknown YQ==",
            "error unknown YQ==",
        ] {
            assert_eq!(summary(bad).unwrap_err().kind(), io::ErrorKind::InvalidData);
        }
        assert_eq!(summary("ok restored YQ==").unwrap(), FanOutcome::Restored);
        assert!(simulate(&FanMonitor::default(), "result ok untouched YQ==", |_| {}).is_err());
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
