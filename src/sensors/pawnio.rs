//! Supervise the private LHM helper. Both request types are read-only.
use super::metrics::{Device, snapshot};
use crate::model::Snapshot;
use serde::Deserialize;
use std::{
    fmt::Write as _,
    io::{self, BufRead, BufReader, Read, Write},
    os::windows::process::CommandExt,
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc::{Receiver, sync_channel},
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
        }
    }
}

pub(super) struct Collector {
    child: Child,
    input: Option<ChildStdin>,
    replies: Receiver<io::Result<Reply>>,
    first: bool,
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
            loop {
                let mut buf = Vec::new();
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
        })
    }
    pub(super) fn read(
        &mut self,
        details: Option<&mut String>,
        storage: bool,
    ) -> io::Result<Snapshot> {
        self.input.as_mut().unwrap().write_all(if storage {
            b"read+storage\n"
        } else {
            b"read\n"
        })?;
        let timeout = if self.first { 12 } else { 3 };
        self.first = false;
        let data = self
            .replies
            .recv_timeout(Duration::from_secs(timeout))
            .map_err(|e| match e {
                std::sync::mpsc::RecvTimeoutError::Timeout => {
                    io::Error::new(io::ErrorKind::TimedOut, "PawnIO 采集超时")
                }
                _ => io::Error::other("采集模块已退出，请检查 .NET Framework 和防护软件的隔离记录"),
            })??;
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
        if s.cpu.is_none() && s.gpu.is_none() && s.points.is_empty() {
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
