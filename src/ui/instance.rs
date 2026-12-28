//! Have one USB writer per desktop session. A new administrator instance
//! must own the writer lock itself before starting a worker.
use super::*;
use std::{
    os::windows::{
        ffi::OsStrExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::Path,
};
use windows_sys::Win32::{
    Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation},
    System::Threading::*,
    UI::Shell::ShellExecuteW,
};

pub(super) fn restart_as_admin(hwnd: HWND, parameters: &str) -> io::Result<()> {
    let exe = env::current_exe()?;
    let path: Vec<u16> = exe.as_os_str().encode_wide().chain(Some(0)).collect();
    // The existing window stays alive until a user-approved instance asks it
    // to exit. Declining UAC therefore never turns off the screen.
    let result = unsafe {
        ShellExecuteW(
            hwnd,
            w!("runas"),
            path.as_ptr(),
            wide(parameters).as_ptr(),
            null(),
            SW_SHOWNORMAL,
        )
    };
    if result as isize <= 32 {
        return Err(io::Error::other(
            "未能以管理员身份启动。当前程序将继续运行。",
        ));
    }
    Ok(())
}

fn is_admin(process: &OwnedHandle) -> io::Result<bool> {
    unsafe {
        let mut token = null_mut();
        if OpenProcessToken(process.as_raw_handle(), TOKEN_QUERY, &mut token) == 0 {
            return Err(io::Error::last_os_error());
        }
        let token = OwnedHandle::from_raw_handle(token);
        let mut info = TOKEN_ELEVATION { TokenIsElevated: 0 };
        let mut size = 0;
        if GetTokenInformation(
            token.as_raw_handle(),
            TokenElevation,
            (&mut info as *mut TOKEN_ELEVATION).cast(),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut size,
        ) == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(info.TokenIsElevated != 0)
    }
}

fn should_replace(admin: bool, previous_admin: bool, title: &str, exe: &str) -> bool {
    if !exe.eq_ignore_ascii_case("ch270.exe") {
        return false;
    }
    let Some(version) = title.strip_prefix("CH270 DIGITAL · 数显底座  v") else {
        return false;
    };
    // These releases share our window class, writer lock and normal Exit
    // command. Never send that command to an unknown release.
    if previous_admin {
        return admin && matches!(version, "0.3.1" | "0.3.2" | "0.4.0" | "0.4.1" | "0.5.0");
    }
    matches!(
        version,
        "0.2.0" | "0.3.0" | "0.3.1" | "0.3.2" | "0.4.0" | "0.4.1" | "0.5.0"
    ) || (admin && version == env!("CARGO_PKG_VERSION"))
}

fn replace_if_needed(hwnd: HWND) -> io::Result<bool> {
    unsafe {
        let mut pid = 0;
        if GetWindowThreadProcessId(hwnd, &mut pid) == 0 || pid == 0 {
            return Ok(false);
        }
        let handle = OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
            0,
            pid,
        );
        if handle.is_null() {
            return Ok(false);
        }
        let process = OwnedHandle::from_raw_handle(handle);
        let mut path = vec![0u16; 32768];
        let mut len = path.len() as u32;
        if QueryFullProcessImageNameW(handle, 0, path.as_mut_ptr(), &mut len) == 0 {
            return Ok(false);
        }
        let path = String::from_utf16_lossy(&path[..len as usize]);
        let exe = Path::new(&path)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("");
        let mut buf = [0u16; 160];
        let n = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
        let title = String::from_utf16_lossy(&buf[..n.max(0) as usize]);
        if !should_replace(elevated(), is_admin(&process).unwrap_or(true), &title, exe) {
            return Ok(false);
        }
        let mut current_pid = 0;
        if GetWindowThreadProcessId(hwnd, &mut current_pid) == 0
            || current_pid != pid
            || PostMessageW(hwnd, WM_COMMAND, QUIT, 0) == 0
        {
            return Err(io::Error::other(
                "旧版 CH270 无法正常退出，请从系统托盘退出后再试。",
            ));
        }
        if WaitForSingleObject(handle, 16000) != WAIT_OBJECT_0 {
            return Err(io::Error::other(
                "等待旧版 CH270 退出超时，为避免同时写屏，已停止接管。",
            ));
        }
        Ok(true)
    }
}

/// The user approved elevation for login. Release the previous writer
/// before starting the registered copy. The caller can fall back to the
/// current process if Windows won't start the task on demand.
pub(super) fn hand_over_to_task() -> io::Result<bool> {
    let Some(lock) = claim(false)? else {
        return Ok(true);
    };
    drop(lock);
    if startup::start_registered().is_err() {
        return Ok(false);
    }
    let title = wide(TITLE);
    for _ in 0..80 {
        let hwnd = unsafe { FindWindowW(CLASS, title.as_ptr()) };
        if !hwnd.is_null() {
            unsafe {
                PostMessageW(hwnd, OPEN, 0, 0);
            }
            return Ok(true);
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    Ok(false)
}

// None means an existing GUI keeps ownership. A preview never calls claim().
pub(super) fn claim(hidden: bool) -> io::Result<Option<OwnedHandle>> {
    match instance_lock() {
        Ok(lock) => Ok(Some(lock)),
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::AlreadyExists | io::ErrorKind::PermissionDenied
            ) =>
        {
            let existing = unsafe { FindWindowW(CLASS, null()) };
            if existing.is_null() {
                return Err(e);
            }
            if hidden {
                return Ok(None);
            }
            if replace_if_needed(existing)? {
                return instance_lock().map(Some);
            }
            if unsafe { PostMessageW(existing, OPEN, 0, 0) } == 0 {
                return Err(io::Error::other(
                    "CH270 已在运行，请从系统托盘打开已有窗口。",
                ));
            }
            Ok(None)
        }
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn elevated_request_replaces_a_standard_window_only() {
        let title = concat!("CH270 DIGITAL · 数显底座  v", env!("CARGO_PKG_VERSION"));
        assert!(should_replace(true, false, title, "ch270.exe"));
        assert!(!should_replace(false, false, title, "ch270.exe"));
        assert!(!should_replace(true, true, title, "ch270.exe"));
        assert!(!should_replace(false, true, title, "ch270.exe"));
        assert!(!should_replace(true, false, title, "other.exe"));
        assert!(!should_replace(
            true,
            false,
            "CH270 DIGITAL · 数显底座  v99.0",
            "ch270.exe"
        ));
    }
    #[test]
    fn only_an_elevated_upgrade_can_take_over_the_previous_admin_copy() {
        let previous = "CH270 DIGITAL · 数显底座  v0.5.0";
        assert!(should_replace(true, true, previous, "ch270.exe"));
        assert!(should_replace(false, false, previous, "ch270.exe"));
        assert!(!should_replace(false, true, previous, "ch270.exe"));
        let last = "CH270 DIGITAL · 数显底座  v0.3.2";
        assert!(!should_replace(false, true, last, "ch270.exe"));
        assert!(should_replace(true, true, last, "ch270.exe"));
        assert!(should_replace(false, false, last, "ch270.exe"));
        let title = "CH270 DIGITAL · 数显底座  v0.3.1";
        assert!(!should_replace(false, true, title, "ch270.exe"));
        assert!(should_replace(true, true, title, "ch270.exe"));
        assert!(!should_replace(true, true, title, "DeepCool.exe"));
    }
    #[test]
    fn older_non_elevated_gui_can_hand_over_on_upgrade() {
        let title = "CH270 DIGITAL · 数显底座  v0.3.0";
        assert!(should_replace(false, false, title, "CH270.exe"));
        assert!(should_replace(true, false, title, "ch270.exe"));
        assert!(!should_replace(true, true, title, "ch270.exe"));
    }
}
