//! One USB writer per desktop session and one independent read-only preview
//! per user and executable path. Claim ownership before starting a worker.
use super::*;
use std::{
    hash::{DefaultHasher, Hash, Hasher},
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

// A named auto-reset event doubles as the preview lock and a request to show
// the existing window. A second launch can signal it even during startup,
// before the first window exists. No writer or other preview receives OPEN.
pub(super) struct Preview(OwnedHandle);

impl Preview {
    fn name(sid: &str, exe: &Path) -> String {
        let mut hash = DefaultHasher::new();
        exe.hash(&mut hash);
        format!(r"Local\Ch270Rust.Preview.{sid}.{:016x}", hash.finish())
    }

    pub(super) fn claim(hidden: bool) -> io::Result<Option<Self>> {
        let exe = env::current_exe()?.canonicalize()?;
        Self::claim_named(&Self::name(&startup::user_sid()?, &exe), hidden)
    }

    fn claim_named(name: &str, hidden: bool) -> io::Result<Option<Self>> {
        let name = wide(name);
        unsafe {
            let raw = CreateEventExW(
                null(),
                name.as_ptr(),
                0,
                SYNCHRONIZATION_SYNCHRONIZE | EVENT_MODIFY_STATE,
            );
            let code = GetLastError();
            if raw.is_null() {
                return Err(if code == ERROR_ACCESS_DENIED {
                    io::Error::new(
                        io::ErrorKind::PermissionDenied,
                        "无法唤回只读预览。请使用相同权限打开，或先退出已有预览。",
                    )
                } else {
                    io::Error::from_raw_os_error(code as i32)
                });
            }
            let event = OwnedHandle::from_raw_handle(raw);
            if code != ERROR_ALREADY_EXISTS {
                return Ok(Some(Self(event)));
            }
            if !hidden && SetEvent(raw) == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(None)
        }
    }

    pub(super) fn take_open_request(&self) -> bool {
        unsafe { WaitForSingleObject(self.0.as_raw_handle(), 0) == WAIT_OBJECT_0 }
    }
}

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
    fn preview_events_are_scoped_to_user_session_and_executable() {
        let sid = format!("test-{}", std::process::id());
        let path = Path::new(r"C:\预览A\ch270.exe");
        let name = Preview::name(&sid, path);
        assert!(name.starts_with(r"Local\Ch270Rust.Preview."));
        let owner = Preview::claim_named(&name, true).unwrap().unwrap();
        let other_user = Preview::name("another-user", path);
        assert_ne!(name, other_user);
        let other_path = Preview::name(&sid, Path::new(r"C:\预览B\ch270.exe"));
        let other = Preview::claim_named(&other_path, false).unwrap().unwrap();
        assert!(Preview::claim_named(&name, true).unwrap().is_none());
        assert!(!owner.take_open_request());
        assert!(Preview::claim_named(&name, false).unwrap().is_none());
        assert!(owner.take_open_request());
        assert!(!owner.take_open_request());
        assert!(!other.take_open_request());
        drop(owner);
        assert!(Preview::claim_named(&name, false).unwrap().is_some());
    }

    #[test]
    fn concurrent_preview_launches_have_one_owner_and_coalesce_open_requests() {
        let name = Preview::name(
            &format!("test-{}", std::process::id()),
            Path::new(r"C:\并发\ch270.exe"),
        );
        let start = std::sync::Barrier::new(5);
        let owners = std::thread::scope(|scope| {
            let launches: Vec<_> = (0..5)
                .map(|_| {
                    scope.spawn(|| {
                        start.wait();
                        Preview::claim_named(&name, false).unwrap()
                    })
                })
                .collect();
            launches
                .into_iter()
                .filter_map(|launch| launch.join().unwrap())
                .collect::<Vec<_>>()
        });
        assert_eq!(owners.len(), 1);
        assert!(owners[0].take_open_request());
        assert!(!owners[0].take_open_request());
    }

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
