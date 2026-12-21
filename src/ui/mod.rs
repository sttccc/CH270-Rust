//! Windows UI. The UI thread owns controls and menus. All device and pipe I/O
//! takes place on a separate worker, including when the window is in the tray.
mod instance;
mod paint;
mod tray;

use ch270::{
    model::{CpuField, Mode, Page, PsuField, Settings, Source, Unit},
    runner::{Output, Status, Worker},
    startup,
    win::{elevated, instance_lock, wide},
};
use std::{
    cell::RefCell,
    env, io,
    ptr::{null, null_mut},
};
use windows_sys::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Controls::{DRAWITEMSTRUCT, ODT_BUTTON},
            HiDpi::*,
            Input::KeyboardAndMouse::*,
            WindowsAndMessaging::*,
        },
    },
    core::{PCWSTR, w},
};

const CLASS: PCWSTR = w!("Ch270Rust.MainWindow");
const PREVIEW_CLASS: PCWSTR = w!("Ch270Rust.PreviewWindow");
const TITLE: PCWSTR = w!("CH270 DIGITAL · 数显底座  v0.3.1");
const WIDTH: i32 = 708;
const HEIGHT: i32 = 586;
const STYLE: u32 = WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN;
const TRAY: u32 = WM_APP + 1;
const OPEN: u32 = WM_APP + 2;
const SHOW: usize = 100;
const POWER: usize = 101;
const CPU: usize = 102;
const GPU: usize = 103;
const PSU: usize = 104;
const C: usize = 105;
const F: usize = 106;
const FAN: usize = 107;
const RPM: usize = 108;
const CLOCK_OR_POWER: usize = 109;
const AUTO: usize = 111;
const QUIT: usize = 112;
const SOURCE_AUTO: usize = 113;
const SOURCE_PAWN: usize = 114;
const SOURCE_HWINFO: usize = 115;
const SOURCE_DEEPCOOL: usize = 116;
const ADMIN: usize = 117;

#[derive(Clone, Copy)]
struct Button {
    id: usize,
    text: &'static str,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}

const fn button(id: usize, text: &'static str, x: i32, y: i32, w: i32, h: i32) -> Button {
    Button {
        id,
        text,
        x,
        y,
        w,
        h,
    }
}
const BUTTONS: [Button; 16] = [
    button(POWER, "数显开关", 624, 17, 58, 34),
    button(CPU, "CPU", 44, 313, 94, 37),
    button(GPU, "GPU", 145, 313, 94, 37),
    button(PSU, "PSU", 246, 313, 94, 37),
    button(C, "摄氏度  °C", 368, 313, 144, 37),
    button(F, "华氏度  °F", 519, 313, 145, 37),
    button(FAN, "选择风扇接口", 44, 391, 296, 37),
    button(RPM, "转速  RPM", 368, 391, 144, 37),
    button(CLOCK_OR_POWER, "频率  MHz", 519, 391, 145, 37),
    button(SOURCE_AUTO, "自动", 168, 451, 100, 37),
    button(SOURCE_PAWN, "PawnIO", 275, 451, 119, 37),
    button(SOURCE_HWINFO, "HWiNFO", 401, 451, 124, 37),
    button(SOURCE_DEEPCOOL, "DeepCool", 532, 451, 132, 37),
    button(AUTO, "登录时自动启动", 24, 519, 179, 36),
    button(ADMIN, "以管理员身份重启", 410, 527, 160, 36),
    button(QUIT, "退出程序", 584, 527, 100, 36),
];

struct App {
    settings: Settings,
    status: Status,
    worker: Worker,
    autorun: bool,
    vendor_autorun: bool,
    other_autorun: bool,
    preview: bool,
    admin: bool,
    taskbar: u32,
    tray_ok: bool,
    last_tip: String,
}

impl App {
    fn enabled(&self, id: usize) -> bool {
        match id {
            FAN => self.settings.page() == Page::CpuFan && !self.status.snapshot.fans.is_empty(),
            RPM | CLOCK_OR_POWER => self.settings.mode != Mode::Gpu,
            AUTO => !self.preview,
            ADMIN => !self.preview && !self.admin,
            _ => true,
        }
    }
    fn selected(&self, id: usize) -> bool {
        let s = &self.settings;
        match id {
            POWER => s.enabled,
            AUTO => self.autorun,
            CPU => s.mode == Mode::Cpu,
            GPU => s.mode == Mode::Gpu,
            PSU => s.mode == Mode::Psu,
            C => s.unit == Unit::C,
            F => s.unit == Unit::F,
            SOURCE_AUTO..=SOURCE_DEEPCOOL => s.source == Source::ALL[id - SOURCE_AUTO],
            RPM => matches!(s.page(), Page::CpuFan | Page::PsuFan),
            CLOCK_OR_POWER => matches!(s.page(), Page::CpuClock | Page::PsuPower | Page::Gpu),
            _ => false,
        }
    }

    fn change(&mut self, id: usize, fan: Option<String>) -> io::Result<()> {
        if !self.enabled(id) {
            return Ok(());
        }
        let mut s = self.settings.clone();
        match id {
            POWER => s.enabled = !s.enabled,
            CPU => s.mode = Mode::Cpu,
            GPU => s.mode = Mode::Gpu,
            PSU => s.mode = Mode::Psu,
            C => s.unit = Unit::C,
            F => s.unit = Unit::F,
            SOURCE_AUTO..=SOURCE_DEEPCOOL => s.source = Source::ALL[id - SOURCE_AUTO],
            RPM if s.mode == Mode::Psu => s.psu_field = PsuField::Fan,
            CLOCK_OR_POWER if s.mode == Mode::Psu => s.psu_field = PsuField::Power,
            RPM => s.cpu_field = CpuField::Fan,
            CLOCK_OR_POWER => s.cpu_field = CpuField::Clock,
            FAN => {
                if let Some(name) = fan {
                    s.fan = name;
                }
            }
            AUTO => {
                startup::set(!self.autorun)?;
                self.autorun = startup::enabled();
                self.vendor_autorun = startup::vendor_enabled();
                self.other_autorun = startup::other_copy_enabled();
                return Ok(());
            }
            _ => return Ok(()),
        }
        if s != self.settings {
            if !self.preview {
                s.save()?;
            }
            if self.settings.source != s.source {
                self.status = Status::default();
            } else {
                self.status.page = Page::select(&s, &self.status.snapshot);
            }
            self.worker.update(&s);
            self.settings = s;
        }
        Ok(())
    }

    fn hint(&self) -> (&'static str, String) {
        let source = self.status.active.unwrap_or(self.settings.source).label();
        let (level, text) = self.display_hint();
        (level, format!("{source}  ·  {text}"))
    }

    fn display_hint(&self) -> (&'static str, String) {
        match &self.status.output {
            Output::Starting => ("wait", "正在连接底座和传感器…".into()),
            Output::Unavailable(e) => ("warn", format!("{e}，正在重试")),
            _ if self.status.sensor_issue.is_some()
                && self.settings.enabled
                && self.settings.mode != Mode::Psu =>
            {
                let issue = self.status.sensor_issue.as_deref().unwrap();
                if issue.contains("管理员") && self.enabled(ADMIN) {
                    ("warn", format!("{issue}，请点击下方“以管理员身份重启”"))
                } else if issue.contains("管理员") {
                    ("warn", issue.to_string())
                } else {
                    ("warn", format!("{issue}，正在重试"))
                }
            }
            Output::Preview => ("wait", "仅预览 · 不写入底座，不保存设置".into()),
            Output::Vendor => (
                "wait",
                "仅预览 · 请从系统托盘退出原厂 DeepCool，随后将自动接管底座".into(),
            ),
            Output::Active if !self.settings.enabled => ("ok", "已连接 · 底座已熄屏".into()),
            Output::Active if self.settings.mode == Mode::Psu => {
                ("warn", "当前无电源传感器数据，底座的 PSU 栏位显示 0".into())
            }
            Output::Active if self.status.page == Page::Off => (
                "warn",
                format!("缺少 {} 读数，已暂停显示", self.settings.mode.label()),
            ),
            Output::Active
                if self.settings.page() == Page::CpuFan
                    && !self.status.snapshot.fans.contains_key(&self.settings.fan) =>
            {
                (
                    "warn",
                    format!(
                        "未检测到 {} 转速，底座转速栏暂显 0。可选择其他接口",
                        self.settings.fan
                    ),
                )
            }
            Output::Active => (
                "ok",
                match &self.status.note {
                    Some(note) => format!("底座已连接 · {note}"),
                    None => "底座已连接 · 正在同步实时读数".into(),
                },
            ),
        }
    }
}

// Keep window state on the message thread. Never hold a mutable borrow over
// a modal UI call, which can dispatch further messages synchronously.
thread_local! {
    static APP:RefCell<Option<App>>=const {RefCell::new(None)};
}

fn with_app<T>(f: impl FnOnce(&App) -> T) -> T {
    APP.with_borrow(|cell| f(cell.as_ref().unwrap()))
}
fn change_app<T>(f: impl FnOnce(&mut App) -> T) -> T {
    APP.with_borrow_mut(|cell| f(cell.as_mut().unwrap()))
}

pub fn error(hwnd: HWND, text: &str) {
    unsafe {
        MessageBoxW(hwnd, wide(text).as_ptr(), TITLE, MB_OK | MB_ICONERROR);
    }
}

fn px(dpi: u32, x: i32) -> i32 {
    (x * dpi as i32 + 48) / 96
}
fn dimensions(dpi: u32) -> (i32, i32) {
    let mut r = RECT {
        right: px(dpi, WIDTH),
        bottom: px(dpi, HEIGHT),
        ..Default::default()
    };
    unsafe {
        AdjustWindowRectExForDpi(&mut r, STYLE, 0, 0, dpi);
    }
    (r.right - r.left, r.bottom - r.top)
}
fn layout(hwnd: HWND, create: bool) -> io::Result<()> {
    unsafe {
        let dpi = GetDpiForWindow(hwnd);
        for b in BUTTONS {
            let (x, y, w, h) = (px(dpi, b.x), px(dpi, b.y), px(dpi, b.w), px(dpi, b.h));
            if create {
                let btn = CreateWindowExW(
                    0,
                    w!("BUTTON"),
                    wide(b.text).as_ptr(),
                    WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW as u32,
                    x,
                    y,
                    w,
                    h,
                    hwnd,
                    b.id as HMENU,
                    GetModuleHandleW(null()),
                    null(),
                );
                if btn.is_null() {
                    return Err(io::Error::last_os_error());
                }
            } else {
                MoveWindow(GetDlgItem(hwnd, b.id as i32), x, y, w, h, 1);
            }
        }
    }
    Ok(())
}

fn refresh(hwnd: HWND) {
    unsafe {
        InvalidateRect(hwnd, null(), 0);
        for b in BUTTONS {
            let btn = GetDlgItem(hwnd, b.id as i32);
            let enabled = with_app(|a| a.enabled(b.id));
            if b.id == CLOCK_OR_POWER {
                let label = with_app(|a| {
                    if a.settings.mode == Mode::Psu {
                        "功率  W"
                    } else {
                        b.text
                    }
                });
                SetWindowTextW(btn, wide(label).as_ptr());
            }
            EnableWindow(btn, enabled as i32);
            InvalidateRect(btn, null(), 0);
        }
    }
}
fn show(hwnd: HWND) {
    change_app(|a| {
        a.autorun = startup::enabled();
        a.vendor_autorun = startup::vendor_enabled();
        a.other_autorun = startup::other_copy_enabled();
    });
    unsafe {
        ShowWindow(hwnd, SW_RESTORE);
        SetForegroundWindow(hwnd);
    }
    refresh(hwnd);
}

fn command(hwnd: HWND, id: usize) {
    match id {
        SHOW => show(hwnd),
        ADMIN if with_app(|a| a.enabled(ADMIN)) => {
            if let Err(e) = instance::restart_as_admin(hwnd) {
                error(hwnd, &e.to_string());
            }
        }
        QUIT => unsafe {
            DestroyWindow(hwnd);
        },
        _ => {
            let fan = if id == FAN {
                tray::choose_fan(hwnd)
            } else {
                None
            };
            if let Err(e) = change_app(|a| a.change(id, fan)) {
                error(hwnd, &format!("设置未能保存。\n{e}"));
            }
            refresh(hwnd);
        }
    }
}

fn poll(hwnd: HWND) {
    let (redraw, fan_changed, fan_enabled) = change_app(|a| {
        let current = a.worker.status();
        let fan_changed = current.snapshot.fans.get(&a.settings.fan)
            != a.status.snapshot.fans.get(&a.settings.fan)
            || current.snapshot.fans.is_empty() != a.status.snapshot.fans.is_empty();
        let redraw = current != a.status;
        a.status = current;
        (redraw, fan_changed, a.enabled(FAN))
    });
    tray::update(hwnd, false);
    unsafe {
        if fan_changed {
            EnableWindow(GetDlgItem(hwnd, FAN as i32), fan_enabled as i32);
        }
        if redraw && IsWindowVisible(hwnd) != 0 && IsIconic(hwnd) == 0 {
            InvalidateRect(hwnd, null(), 0);
            if fan_changed {
                InvalidateRect(GetDlgItem(hwnd, FAN as i32), null(), 0);
            }
        }
    }
}

unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_ERASEBKGND => return 1,
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let dc = BeginPaint(hwnd, &mut ps);
                with_app(|app| paint::window(hwnd, dc, app));
                EndPaint(hwnd, &ps);
            }
            WM_PRINTCLIENT => with_app(|app| paint::window(hwnd, wp as HDC, app)),
            WM_DRAWITEM if lp != 0 && wp != 0 => {
                let di = &*(lp as *const DRAWITEMSTRUCT);
                if di.CtlType == ODT_BUTTON {
                    with_app(|a| paint::button_face(hwnd, di, a));
                    return 1;
                }
            }
            WM_COMMAND if wp >> 16 == BN_CLICKED as usize => command(hwnd, wp & 0xffff),
            WM_TIMER => poll(hwnd),
            WM_DPICHANGED => {
                let r = &*(lp as *const RECT);
                let (w, h) = dimensions((wp & 0xffff) as u32);
                SetWindowPos(
                    hwnd,
                    null_mut(),
                    r.left,
                    r.top,
                    w,
                    h,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
                let _ = layout(hwnd, false);
                refresh(hwnd);
            }
            TRAY => match lp as u32 {
                WM_LBUTTONUP => show(hwnd),
                WM_RBUTTONUP => {
                    if let Some(id) = tray::context(hwnd) {
                        command(hwnd, id);
                    }
                }
                _ => {}
            },
            OPEN => show(hwnd),
            WM_CLOSE => {
                if with_app(|a| a.tray_ok) {
                    ShowWindow(hwnd, SW_HIDE);
                } else {
                    DestroyWindow(hwnd);
                }
            }
            WM_ENDSESSION if wp != 0 => {
                DestroyWindow(hwnd);
            }
            WM_DESTROY => {
                KillTimer(hwnd, 1);
                tray::remove(hwnd);
                PostQuitMessage(0);
            }
            _ if msg >= 0xc000 && with_app(|a| a.taskbar == msg) => tray::update(hwnd, true),
            _ => return DefWindowProcW(hwnd, msg, wp, lp),
        }
        0
    }
}

pub fn run() -> io::Result<()> {
    let mut hidden = false;
    let mut preview = false;
    for arg in env::args().skip(1) {
        match arg.as_str() {
            "--tray" => hidden = true,
            "--preview" => preview = true,
            _ => return Err(io::Error::other("支持的启动参数为 --tray 和 --preview")),
        }
    }
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        // A read-only preview can run alongside the user's old installation.
        let class_name = if preview { PREVIEW_CLASS } else { CLASS };
        let settings = Settings::load().map_err(|e| {
            io::Error::other(format!(
                "无法加载 %APPDATA%\\CH270-Rust\\settings.json\n{e}"
            ))
        })?;
        let _lock = if preview {
            None
        } else {
            let Some(lock) = instance::claim(hidden)? else {
                return Ok(());
            };
            Some(lock)
        };
        let module = GetModuleHandleW(null());
        let class = WNDCLASSW {
            lpfnWndProc: Some(procedure),
            hInstance: module,
            hIcon: LoadIconW(module, 1 as PCWSTR),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            lpszClassName: class_name,
            ..Default::default()
        };
        if RegisterClassW(&class) == 0 {
            return Err(io::Error::last_os_error());
        }
        let app = App {
            worker: Worker::start(settings.clone(), preview),
            settings,
            status: Status::default(),
            autorun: startup::enabled(),
            vendor_autorun: startup::vendor_enabled(),
            other_autorun: startup::other_copy_enabled(),
            preview,
            admin: elevated(),
            taskbar: RegisterWindowMessageW(w!("TaskbarCreated")),
            tray_ok: false,
            last_tip: String::new(),
        };
        APP.set(Some(app));
        let (w, h) = dimensions(GetDpiForSystem());
        let mut area = RECT::default();
        SystemParametersInfoW(SPI_GETWORKAREA, 0, (&mut area as *mut RECT).cast(), 0);
        let x = area.left + ((area.right - area.left - w) / 2).max(0);
        let y = area.top + ((area.bottom - area.top - h) / 2).max(0);
        let hwnd = CreateWindowExW(
            0,
            class_name,
            TITLE,
            STYLE,
            x,
            y,
            w,
            h,
            null_mut(),
            null_mut(),
            module,
            null(),
        );
        if hwnd.is_null() {
            return Err(io::Error::last_os_error());
        }
        layout(hwnd, true)?;
        tray::update(hwnd, true);
        refresh(hwnd);
        if !hidden || !with_app(|a| a.tray_ok) {
            ShowWindow(hwnd, SW_SHOWNORMAL);
        }
        SetTimer(hwnd, 1, 500, None);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            if msg.message == WM_KEYDOWN && msg.wParam == VK_ESCAPE as usize {
                PostMessageW(hwnd, WM_CLOSE, 0, 0);
            } else if IsDialogMessageW(hwnd, &msg) == 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        APP.set(None);
    }
    Ok(())
}
