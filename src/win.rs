use std::fs::File;
use std::io::{self, Read, Write};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::{null, null_mut};
use windows_sys::{
    Win32::{
        Foundation::*,
        Storage::FileSystem::{ReadFile, WriteFile},
        System::{Diagnostics::ToolHelp::*, IO::*, Threading::*},
    },
    core::w,
};

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

pub fn elevated() -> bool {
    unsafe { windows_sys::Win32::UI::Shell::IsUserAnAdmin() != 0 }
}

pub fn from_wide(buf: &[u16]) -> String {
    String::from_utf16_lossy(&buf[..buf.iter().position(|&c| c == 0).unwrap_or(buf.len())])
}

pub fn instance_lock() -> io::Result<OwnedHandle> {
    exclusive(
        w!("Local\\Ch270Rust.ScreenWriter"),
        "已有 CH270 控制程序在运行",
    )
}

pub(crate) fn idle_fans() -> io::Result<OwnedHandle> {
    exclusive(
        w!("Global\\CH270.MS7E92.SingleFan"),
        "风扇控制会话尚未退出，未切换登录任务。",
    )
}

fn exclusive(name: windows_sys::core::PCWSTR, reason: &'static str) -> io::Result<OwnedHandle> {
    unsafe {
        let handle = CreateMutexW(null(), 0, name);
        let code = GetLastError();
        if handle.is_null() {
            return Err(io::Error::from_raw_os_error(code as i32));
        }
        let lock = OwnedHandle::from_raw_handle(handle);
        if code == ERROR_ALREADY_EXISTS {
            return Err(io::Error::new(io::ErrorKind::AlreadyExists, reason));
        }
        Ok(lock)
    }
}

fn desktop_process(name: &[u16]) -> bool {
    const EXE: &str = "DeepCool.exe";
    name.get(EXE.len()) == Some(&0)
        && name[..EXE.len()]
            .iter()
            .zip(EXE.bytes())
            .all(|(&ch, expected)| {
                ch == u16::from(expected.to_ascii_lowercase())
                    || ch == u16::from(expected.to_ascii_uppercase())
            })
}

/// Do not confuse the vendor's headless sensor server with the desktop app.
/// An enumeration error also inhibits writes.
pub fn vendor_running() -> io::Result<bool> {
    unsafe {
        let raw = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if raw == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        let handle = OwnedHandle::from_raw_handle(raw);
        let mut item = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        if Process32FirstW(handle.as_raw_handle(), &mut item) == 0 {
            return Err(io::Error::last_os_error());
        }
        loop {
            if desktop_process(&item.szExeFile) {
                return Ok(true);
            }
            if Process32NextW(handle.as_raw_handle(), &mut item) == 0 {
                return if GetLastError() == ERROR_NO_MORE_FILES {
                    Ok(false)
                } else {
                    Err(io::Error::last_os_error())
                };
            }
        }
    }
}

/// One outstanding operation per handle. Both the named pipe and the HID
/// output can disappear during sleep, unplugging or service restarts.
pub(crate) struct Port(pub File);

impl Port {
    fn transfer(&mut self, buf: *mut u8, len: usize, read: bool) -> io::Result<usize> {
        if len == 0 {
            return Ok(0);
        }
        let len = u32::try_from(len).map_err(io::Error::other)?;
        let raw = self.0.as_raw_handle();
        unsafe {
            let event = CreateEventW(null(), 1, 0, null());
            if event.is_null() {
                return Err(io::Error::last_os_error());
            }
            let event = OwnedHandle::from_raw_handle(event);
            let mut op = OVERLAPPED {
                hEvent: event.as_raw_handle(),
                ..Default::default()
            };
            let mut count = 0;
            let result = if read {
                ReadFile(raw, buf, len, null_mut(), &mut op)
            } else {
                WriteFile(raw, buf, len, null_mut(), &mut op)
            };
            if result == 0 && GetLastError() != ERROR_IO_PENDING {
                return Err(io::Error::last_os_error());
            }
            if GetOverlappedResultEx(raw, &op, &mut count, 1600, 0) == 0 {
                let err = io::Error::last_os_error();
                // The stack-allocated OVERLAPPED and the caller's buffer must
                // outlive cancellation, including a completion racing the timeout.
                CancelIoEx(raw, &op);
                GetOverlappedResult(raw, &op, &mut count, 1);
                if err.raw_os_error() == Some(WAIT_TIMEOUT as i32) {
                    return Err(io::Error::new(io::ErrorKind::TimedOut, "设备响应超时"));
                }
                return Err(err);
            }
            Ok(count as usize)
        }
    }
}
impl Read for Port {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.transfer(buf.as_mut_ptr(), buf.len(), true)
    }
}
impl Write for Port {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.transfer(buf.as_ptr().cast_mut(), buf.len(), false)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn matches_only_the_vendor_desktop_process() {
        for exe in ["DeepCool.exe", "DEEPCOOL.EXE", "deepcool.exe"] {
            assert!(desktop_process(&wide(exe)));
        }
        for exe in [
            "",
            "DeepCool.exe.old",
            "SensorWorker.exe",
            "JZFSSensorBridgeServer.exe",
            "ch270.exe",
        ] {
            assert!(!desktop_process(&wide(exe)));
        }
    }
}
