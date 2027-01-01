//! Supervise the private LHM helper. All sample requests are read-only.
use super::metrics::{Device, snapshot};
use crate::model::Snapshot;
use serde::Deserialize;
use std::{
    fmt::Write as _,
    io::{self, BufRead, BufReader, Read, Write},
    os::windows::process::CommandExt,
    process::{Child, ChildStdin, Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, RecvTimeoutError, sync_channel},
    },
    thread,
    time::{Duration, Instant},
};
use windows_sys::{
    Win32::System::{Registry::*, Threading::CREATE_NO_WINDOW},
    core::w,
};

pub fn installed() -> bool {
    let mut len = 0;
    unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!("SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\PawnIO"),
            w!("DisplayVersion"),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut len,
        ) == 0
            && len > 2
    }
}
#[derive(Deserialize)]
struct Reply {
    admin: bool,
    #[serde(default)]
    supports_tray: bool,
    #[serde(default)]
    driver: String,
    #[serde(default)]
    library: String,
    #[serde(default)]
    devices: Vec<Device>,
    error: Option<String>,
    #[serde(default)]
    errors: Vec<String>,
}

impl Reply {
    fn describe(&self, dst: &mut String) {
        let _ = writeln!(
            dst,
            "Collector admin={} | PawnIO={} | LHM={} | errors={:?}",
            self.admin, self.driver, self.library, self.errors
        );
        for d in &self.devices {
            let _ = writeln!(dst, "{} {}", d.kind, d.name);
            for (kind, label, value) in &d.readings {
                if kind == "Load" && (label.starts_with("CPU Core #") || label.starts_with("D3D")) {
                    continue;
                }
                let _ = writeln!(dst, "  {kind} {label} = {value}");
            }
            for c in &d.controls {
                let _ = write!(dst, "  Control {} ({}) = ", c.name, c.id);
                if let Some(duty) = c.percent {
                    let _ = writeln!(dst, "{duty:.1} %");
                } else {
                    dst.push_str("--\n");
                }
            }
        }
    }
}

pub(super) struct Collector {
    child: Child,
    input: Option<ChildStdin>,
    replies: Receiver<io::Result<Reply>>,
    first: bool,
    supports_tray: bool,
}

fn command(storage: bool, tray: bool, supports_tray: bool) -> &'static [u8] {
    if storage {
        b"read+storage\n"
    } else if tray && supports_tray {
        b"read+tray\n"
    } else {
        b"read\n"
    }
}

fn wait_reply(
    replies: &Receiver<io::Result<Reply>>,
    timeout: Duration,
    preview_stop: Option<&AtomicBool>,
) -> io::Result<Reply> {
    let deadline = Instant::now() + timeout;
    loop {
        let mut wait = deadline.saturating_duration_since(Instant::now());
        // A preview can close during the initial 12 s enumeration. Only
        // that mode interrupts long waits. A normal reply wakes immediately.
        if let Some(stop) = preview_stop {
            if stop.load(Ordering::Relaxed) {
                return Err(io::ErrorKind::Interrupted.into());
            }
            wait = wait.min(Duration::from_millis(100));
        }
        match replies.recv_timeout(wait) {
            Ok(reply) => return reply,
            Err(RecvTimeoutError::Timeout) if Instant::now() < deadline => continue,
            Err(RecvTimeoutError::Timeout) => {
                return Err(io::Error::new(io::ErrorKind::TimedOut, "PawnIO 采集超时"));
            }
            Err(RecvTimeoutError::Disconnected) => {
                return Err(io::Error::other(
                    "采集模块已退出，请检查 .NET Framework 和防护软件的隔离记录",
                ));
            }
        }
    }
}

impl Collector {
    pub(super) fn start() -> io::Result<Self> {
        let dir = crate::runtime::collector_dir()?;
        let mut child = Command::new(dir.join("ch270-sensors.exe"))
            .current_dir(&dir)
            .creation_flags(CREATE_NO_WINDOW)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| {
                if e.kind() == io::ErrorKind::NotFound {
                    io::Error::other("找不到内置采集模块，请检查防护软件的隔离记录")
                } else {
                    e
                }
            })?;
        let input = child.stdin.take();
        let stdout = child.stdout.take().unwrap();
        let (tx, replies) = sync_channel(1);
        // Read on a separate thread so a hung hardware provider cannot indefinitely
        // freeze the UI, sensor fallback or shutdown. The child owns no USB output.
        thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            const MAX: u64 = 1024 * 1024;
            let mut buf = Vec::new();
            loop {
                buf.clear();
                match reader.by_ref().take(MAX).read_until(b'\n', &mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(_) if buf.last() != Some(&b'\n') => break,
                    _ => {}
                }
                let reply = serde_json::from_slice(&buf).map_err(io::Error::from);
                if tx.send(reply).is_err() {
                    break;
                }
            }
        });
        Ok(Self {
            child,
            input,
            replies,
            first: true,
            supports_tray: false,
        })
    }
    pub(super) fn read(
        &mut self,
        details: Option<&mut String>,
        storage: bool,
        tray: bool,
        preview_stop: Option<&AtomicBool>,
    ) -> io::Result<Snapshot> {
        // Legacy helpers close the pipe on unknown commands. Always negotiate
        // capability via an ordinary first read, including after a restart.
        self.input
            .as_mut()
            .unwrap()
            .write_all(command(storage, tray, self.supports_tray))?;
        let timeout = if self.first { 12 } else { 3 };
        self.first = false;
        let data = wait_reply(&self.replies, Duration::from_secs(timeout), preview_stop)?;
        self.supports_tray = data.supports_tray;
        if let Some(dst) = details {
            data.describe(dst);
        }
        if let Some(msg) = data.error {
            return Err(io::Error::other(if msg == "missing" {
                "未安装 PawnIO".to_string()
            } else {
                msg
            }));
        }
        let s = snapshot(&data.devices);
        // The caller can still use separate board, RAM, disk or fan groups.
        if s.cpu.is_none() && s.gpu.is_none() && s.points.is_empty() && s.controls.is_empty() {
            return Err(io::Error::other(if !data.admin {
                "请以管理员身份运行以读取 PawnIO".to_string()
            } else if !data.errors.is_empty() {
                data.errors.join(", ")
            } else {
                "PawnIO 未读到完整数据，请检查驱动及硬件支持".to_string()
            }));
        }
        Ok(s)
    }
}
impl Drop for Collector {
    fn drop(&mut self) {
        // Close stdin first so the normal exit path can release the library.
        drop(self.input.take());
        let until = Instant::now() + Duration::from_millis(800);
        while matches!(self.child.try_wait(), Ok(None)) {
            if Instant::now() >= until {
                let _ = self.child.kill();
                let _ = self.child.wait();
                break;
            }
            thread::sleep(Duration::from_millis(15));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tray_request_is_negotiated_and_never_sticky() {
        let legacy: Reply = serde_json::from_str(r#"{"admin":true}"#).unwrap();
        let current: Reply =
            serde_json::from_str(r#"{"admin":true,"supports_tray":true}"#).unwrap();
        assert_eq!(command(false, true, legacy.supports_tray), b"read\n");
        assert_eq!(command(false, true, current.supports_tray), b"read+tray\n");
        assert_eq!(command(false, false, current.supports_tray), b"read\n");
        assert_eq!(
            command(true, true, current.supports_tray),
            b"read+storage\n"
        );
    }

    #[test]
    fn a_closing_preview_interrupts_an_in_flight_collector_wait() {
        let (tx, replies) = sync_channel(1);
        let stop = AtomicBool::new(false);
        thread::scope(|scope| {
            scope.spawn(|| {
                thread::sleep(Duration::from_millis(20));
                stop.store(true, Ordering::Relaxed);
            });
            let error = wait_reply(&replies, Duration::from_secs(2), Some(&stop))
                .err()
                .unwrap();
            assert_eq!(error.kind(), io::ErrorKind::Interrupted);
        });
        // The controller and CLI have no preview cancellation signal.
        let timeout = wait_reply(&replies, Duration::ZERO, None).err().unwrap();
        assert_eq!(timeout.kind(), io::ErrorKind::TimedOut);
        drop(tx);
        let closed = wait_reply(&replies, Duration::ZERO, None).err().unwrap();
        assert!(closed.to_string().contains("采集模块已退出"));
    }
}
