//! Run from an extracted build, never during tray startup. All changes are
//! made by the current user's elevated process after an explicit confirmation.
use super::*;
use std::{
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    path::Path,
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::System::Threading::*;

pub(super) const MESSAGE: u32 = WM_APP + 25;
const BEGIN: usize = 1;
const CHECK: usize = 2;
const HEALTH: usize = 3;
const CLOSE: usize = 4;
const WAIT: isize = 0x2701;
const READY: isize = 0x2702;
const STOPPED: isize = 0x2703;
const ACTIVE: isize = 0x2704;
const DENIED: &str =
    "无法确认旧版已恢复并退出，未切换登录任务。请在旧版 F7 核对四路和登录接管状态。";

// The first releases have no receipt protocol. Never fall back to this
// path for a newer version, even if the old window is unavailable.
fn legacy(version: &str) -> bool {
    matches!(version, "0.6.4" | "0.6.5" | "0.6.6-alpha.1")
}

#[derive(Default)]
pub(super) enum Handoff {
    #[default]
    Idle,
    Releasing(isize, Instant),
    Released(isize, Instant),
}

impl Handoff {
    pub(super) fn complete(&mut self, restored: bool) {
        if let Self::Releasing(id, start) = *self {
            *self = if restored {
                Self::Released(id, start)
            } else {
                Self::Idle
            };
        }
    }
    fn state(&self, id: isize, now: Instant) -> isize {
        match *self {
            Self::Releasing(owner, at) | Self::Released(owner, at)
                if id == owner && now.saturating_duration_since(at) < Duration::from_secs(45) =>
            {
                if matches!(self, Self::Released(..)) {
                    READY
                } else {
                    WAIT
                }
            }
            _ => 0,
        }
    }
}

// Use a bounded transaction, separate from QUIT. An error dialog, a stale
// reply, an unattended lock or the end of a process alone is never a receipt.
pub(super) fn receive(hwnd: HWND, op: usize, id: isize) -> isize {
    if id == 0
        || unsafe { IsWindowEnabled(hwnd) } == 0
        || !with_app(|a| a.admin && !a.preview && a.startup.login == Login::PawnIo)
    {
        return 0;
    }
    match op {
        HEALTH => with_app(|a| {
            if matches!(a.status.output, Output::Starting) || !a.curve.available_for_upgrade() {
                WAIT
            } else if a.curve.all_active() && a.curve.login == FanLogin::On {
                ACTIVE
            } else if a.curve.login == FanLogin::Off {
                STOPPED
            } else {
                WAIT
            }
        }),
        BEGIN => {
            let Some(active) = change_app(|a| {
                let c = &mut a.curve;
                if !c.available_for_upgrade() {
                    return None;
                }
                let active = c.open();
                c.handoff = if active {
                    Handoff::Releasing(id, Instant::now())
                } else {
                    Handoff::Released(id, Instant::now())
                };
                Some(active)
            }) else {
                return 0;
            };
            if active {
                curve_ui::cancel();
                refresh(hwnd);
            }
            WAIT
        }
        CHECK | CLOSE => {
            let result = with_app(|a| {
                let c = &a.curve;
                let result = c.handoff.state(id, Instant::now());
                if c.dirty() || c.pending() || (result == READY && c.open()) {
                    0
                } else {
                    result
                }
            });
            if result == READY {
                // Return the receipt before closing a window that is currently
                // inside SendMessageTimeout. Recheck the state on dispatch.
                if op == CHECK {
                    if unsafe { PostMessageW(hwnd, MESSAGE, CLOSE, id) } == 0 {
                        return 0;
                    }
                } else {
                    change_app(|a| a.curve.handoff = Handoff::Idle);
                    request_exit(hwnd);
                }
            }
            result
        }
        _ => 0,
    }
}

fn confirm(text: &str) -> bool {
    unsafe {
        MessageBoxW(
            null_mut(),
            wide(text).as_ptr(),
            wide(TITLE).as_ptr(),
            MB_YESNO | MB_DEFBUTTON2 | MB_SETFOREGROUND | MB_ICONQUESTION,
        ) == IDYES
    }
}

fn wait_for_manual_exit(
    mut exited: impl FnMut() -> io::Result<bool>,
    mut retry: impl FnMut() -> bool,
) -> io::Result<bool> {
    // A premature confirmation must not exhaust the UAC session. A failed
    // exit check, unlike a window that's still running, is never retried.
    while !exited()? {
        if !retry() {
            return Ok(false);
        }
    }
    Ok(true)
}

fn window() -> HWND {
    unsafe { FindWindowW(CLASS, null()) }
}

fn window_hint(title: &str, installed: impl FnOnce(&str) -> bool) -> bool {
    title
        .strip_prefix("CH270 DIGITAL · 数显底座  v")
        .is_some_and(|version| version != env!("CARGO_PKG_VERSION") && installed(version))
}

pub(super) fn detected() -> bool {
    if !env::current_exe().is_ok_and(|p| p.with_file_name("ch270.exe.sha256").is_file()) {
        return false;
    }
    let hwnd = window();
    if hwnd.is_null() {
        return startup::upgrade_available();
    }
    let mut title = [0; 160];
    unsafe {
        GetWindowTextW(hwnd, title.as_mut_ptr(), title.len() as i32);
    }
    let title = ch270::win::from_wide(&title);
    // An unelevated user may not be able to query the elevated task.
    window_hint(&title, startup::Upgrade::installed_candidate)
        || (title != TITLE && startup::upgrade_available())
}

pub(super) fn offer() -> io::Result<()> {
    let sid = startup::user_sid()?;
    if !elevated() {
        if confirm(
            "要更新已安装的 CH270 吗？\n\n请保持旧版运行。授权后会核对旧版、曲线和登录任务，再请你确认是否切换。",
        ) {
            instance::restart_as_admin(null_mut(), &format!("--upgrade-elevated {sid}"))?;
        } else {
            let h = window();
            if !h.is_null() {
                unsafe {
                    PostMessageW(h, OPEN, 0, 0);
                }
            }
        }
        return Ok(());
    }
    run(&sid)
}

// A small native status label exists only during the transition. The old
// and new control windows remain responsive on their own UI threads.
struct Progress(HWND);

impl Progress {
    fn new() -> Self {
        const CENTERED: u32 = 0x0001 | 0x0200; // SS_CENTER | SS_CENTERIMAGE
        unsafe {
            let width = px(GetDpiForSystem(), 440);
            let height = px(GetDpiForSystem(), 76);
            let h = CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                w!("STATIC"),
                null(),
                WS_POPUP | WS_BORDER | WS_DISABLED | CENTERED,
                (GetSystemMetrics(SM_CXSCREEN) - width) / 2,
                (GetSystemMetrics(SM_CYSCREEN) - height) / 2,
                width,
                height,
                null_mut(),
                null_mut(),
                GetModuleHandleW(null()),
                null(),
            );
            if !h.is_null() {
                SendMessageW(h, WM_SETFONT, GetStockObject(DEFAULT_GUI_FONT) as usize, 0);
            }
            Self(h)
        }
    }

    fn show(&self, text: &str) {
        if self.0.is_null() {
            return;
        }
        unsafe {
            SetWindowTextW(self.0, wide(text).as_ptr());
            ShowWindow(self.0, SW_SHOWNOACTIVATE);
            UpdateWindow(self.0);
        }
    }

    fn pump(&self) {
        if self.0.is_null() {
            return;
        }
        unsafe {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, self.0, 0, 0, PM_REMOVE) != 0 {
                DispatchMessageW(&msg);
            }
        }
    }
}
impl Drop for Progress {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                DestroyWindow(self.0);
            }
        }
    }
}

fn mutex(name: PCWSTR, reason: &str) -> io::Result<OwnedHandle> {
    unsafe {
        let handle = CreateMutexW(null(), 0, name);
        let code = GetLastError();
        if handle.is_null() {
            return Err(io::Error::from_raw_os_error(code as i32));
        }
        let lock = OwnedHandle::from_raw_handle(handle);
        if code == ERROR_ALREADY_EXISTS {
            return Err(io::Error::other(reason));
        }
        Ok(lock)
    }
}

struct Controller {
    hwnd: HWND,
    process: OwnedHandle,
}

impl Controller {
    fn find(expected: &Path) -> io::Result<Option<Self>> {
        let hwnd = window();
        if hwnd.is_null() {
            return Ok(None);
        }
        unsafe {
            let mut pid = 0;
            GetWindowThreadProcessId(hwnd, &mut pid);
            let handle = OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
                0,
                pid,
            );
            if handle.is_null() {
                return Err(io::Error::last_os_error());
            }
            let process = OwnedHandle::from_raw_handle(handle);
            let mut buf = vec![0; 32768];
            let mut len = buf.len() as u32;
            if QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut len) == 0
                || Path::new(&String::from_utf16_lossy(&buf[..len as usize])) != expected
                || !instance::is_admin(&process)?
            {
                return Err(io::Error::other(
                    "运行中的程序与当前用户受保护的登录副本不一致，已停止更新。",
                ));
            }
            Ok(Some(Self { hwnd, process }))
        }
    }

    fn request(&self, op: usize) -> io::Result<isize> {
        unsafe {
            let mut owner = 0;
            let mut reply = 0;
            let handle = self.process.as_raw_handle();
            if GetWindowThreadProcessId(self.hwnd, &mut owner) == 0
                || owner != GetProcessId(handle)
                || WaitForSingleObject(handle, 0) != WAIT_TIMEOUT
                || SendMessageTimeoutW(
                    self.hwnd,
                    MESSAGE,
                    op,
                    GetCurrentProcessId() as isize,
                    SMTO_ABORTIFHUNG | SMTO_BLOCK,
                    1500,
                    &mut reply,
                ) == 0
            {
                return Err(io::Error::other(
                    "控制窗口未响应，已停止升级。请在托盘核对运行状态。",
                ));
            }
            Ok(reply as isize)
        }
    }

    fn exited(&self, wait_ms: u32) -> io::Result<bool> {
        let mut code = 1;
        let handle = self.process.as_raw_handle();
        unsafe {
            let wait = WaitForSingleObject(handle, wait_ms);
            if wait == WAIT_TIMEOUT {
                return Ok(false);
            }
            if wait != WAIT_OBJECT_0 || GetExitCodeProcess(handle, &mut code) == 0 || code != 0 {
                return Err(io::Error::other(DENIED));
            }
        }
        Ok(true)
    }

    fn release(&self, progress: &Progress) -> io::Result<()> {
        progress.show("CH270   ·   正在等待旧版确认风扇恢复状态…");
        if self.request(BEGIN)? != WAIT {
            return Err(io::Error::other(
                "旧版暂时不能交接。请在 F7 检查调速和登录授权状态，处理未保存的曲线或临时固定输出后再试。未更改登录任务。",
            ));
        }
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(40) {
            thread::sleep(Duration::from_millis(250));
            progress.pump();
            match self.request(CHECK)? {
                WAIT => continue,
                READY => {
                    progress.show("CH270   ·   已收到旧版确认，正在等待正常退出…");
                    let begin = Instant::now();
                    while begin.elapsed() < Duration::from_secs(30) {
                        if self.exited(250)? {
                            return Ok(());
                        }
                        progress.pump();
                    }
                    break;
                }
                _ => break,
            }
        }
        Err(io::Error::other(DENIED))
    }
}

pub(super) fn run(sid: &str) -> io::Result<()> {
    if !elevated() || sid != startup::user_sid()? {
        return Err(io::Error::other("请使用当前登录用户的管理员权限升级。"));
    }
    let _once = mutex(w!("Local\\Ch270Rust.Upgrade"), "已打开一个升级窗口。")?;
    let plan = startup::Upgrade::prepare()?;
    let old = Controller::find(plan.previous_exe())?;
    let version = plan
        .previous_exe()
        .parent()
        .unwrap()
        .file_name()
        .unwrap()
        .to_string_lossy();
    let manual = legacy(&version);
    if !manual && old.is_none() {
        return Err(io::Error::other(
            "未找到可确认恢复结果的旧版窗口。请先从原登录任务打开旧版，再升级。",
        ));
    }
    let fans = if plan.approved() {
        "新版启动后将按已授权的四路曲线接管。"
    } else {
        "风扇登录接管保持关闭。"
    };
    let steps = if manual {
        "请先保留此窗口。若旧版正在调速，请在旧版 F7 点「停止并恢复」，看到已恢复后右键托盘图标，选「退出程序」。\n\n如恢复失败或状态不明，请选「否」。已确认旧版正常释放并退出，继续更新吗？"
    } else {
        "请保持旧版运行，无需手动停止调速。程序将请求旧版恢复并退出，收到确认后再切换登录任务。现在继续吗？"
    };
    if !confirm(&format!(
        "v{version}  →  v{}\n保留原程序、设置和登录任务。{fans}\n\n{steps}",
        env!("CARGO_PKG_VERSION")
    )) {
        return Ok(());
    }
    if manual
        && let Some(old) = &old
        && !wait_for_manual_exit(
            || old.exited(1000),
            || {
                confirm(
                    "旧版仍在运行，登录任务尚未切换。\n\n请先在旧版 F7 停止调速并确认已恢复，再右键任务栏托盘里的 CH270 图标，选「退出程序」。点窗口右上角的 × 只会收进托盘。\n\n确认旧版已恢复并退出后点「是」重试。如恢复结果不明，请点「否」取消。",
                )
            },
        )?
    {
        return Ok(());
    }
    let progress = Progress::new();
    if !manual && let Some(old) = old {
        plan.recheck()?;
        old.release(&progress)?;
    }
    if !window().is_null() {
        return Err(io::Error::other(DENIED));
    }
    progress.show("CH270   ·   正在核对授权并切换登录任务…");
    plan.switch()?;
    progress.show(if plan.approved() {
        "CH270   ·   新版已请求启动，正在核对四路调速…"
    } else {
        "CH270   ·   新版已请求启动，正在核对运行状态…"
    });
    let start = Instant::now();
    let wanted = if plan.approved() { ACTIVE } else { STOPPED };
    let mut healthy_since = None;
    let mut previous = None;
    while start.elapsed() < Duration::from_secs(60) {
        thread::sleep(Duration::from_millis(500));
        progress.pump();
        if let Some(controller) = Controller::find(plan.installed_exe())? {
            let pid = unsafe { GetProcessId(controller.process.as_raw_handle()) };
            if previous.replace(pid).is_some_and(|old| old != pid) {
                break;
            }
            // The new window can still be building its first frame. Only a
            // health query can be retried without restarting any operation.
            if controller.request(HEALTH).ok() == Some(wanted) {
                if healthy_since.get_or_insert_with(Instant::now).elapsed()
                    >= Duration::from_secs(3)
                {
                    unsafe {
                        PostMessageW(controller.hwnd, OPEN, 0, 0);
                    }
                    return Ok(());
                }
                continue;
            }
        } else if previous.is_some() {
            break;
        }
        healthy_since = None;
    }
    Err(io::Error::other(
        "登录任务已切换，但尚未确认新版运行状态。未启动第二个控制器，请从托盘核对 F7。",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn early_legacy_confirmation_can_retry_but_errors_and_cancellation_stop() {
        let mut checks = [false, false, true].into_iter();
        let mut retries = 0;
        assert!(
            wait_for_manual_exit(
                || Ok(checks.next().unwrap()),
                || {
                    retries += 1;
                    true
                }
            )
            .unwrap()
        );
        assert_eq!(retries, 2);
        assert!(!wait_for_manual_exit(|| Ok(false), || false).unwrap());
        assert!(
            wait_for_manual_exit(|| Err(io::Error::other("abnormal exit")), || panic!()).is_err()
        );
    }
    #[test]
    fn double_click_can_offer_receipt_upgrade_without_access_to_task_xml() {
        let title = "CH270 DIGITAL · 数显底座  v0.6.6";
        assert!(window_hint(title, |v| v == "0.6.6"));
        assert!(!window_hint(title, |_| false));
        assert!(!window_hint(TITLE, |_| true));
        assert!(!window_hint(PREVIEW_TITLE, |_| true));
        for v in ["0.6.6", "0.6.7", "0.6.8", "0.6.6-alpha.2", ""] {
            assert!(!legacy(v));
        }
        for v in ["0.6.4", "0.6.5", "0.6.6-alpha.1"] {
            assert!(legacy(v));
        }
    }
    #[test]
    fn only_matching_live_release_can_acknowledge_handoff() {
        let now = Instant::now();
        let mut state = Handoff::Releasing(19, now);
        assert_eq!(state.state(19, now), WAIT);
        assert_eq!(state.state(41, now), 0);
        state.complete(false);
        assert_eq!(state.state(19, now), 0);
        state.complete(true);
        assert_eq!(state.state(19, now), 0);
        let mut state = Handoff::Releasing(42, now);
        state.complete(true);
        assert_eq!(state.state(42, now), READY);
        assert_eq!(state.state(41, now), 0);
        assert_eq!(state.state(42, now + Duration::from_secs(45)), 0);
    }
}
