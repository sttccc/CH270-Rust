//! The session launched here owns the control dialog. The independent
//! single-output preview and display worker can never change its plans.
use super::*;
use ch270::curves::{Curves, History, Input, Mode as Profile, Point as Node};
pub(super) use ch270::sensors::FanLogin;
use ch270::sensors::{FanFrame, FanMonitor, FanSession};
mod login;
pub(super) use login::{login_command, refresh_login, schedule_login};
use std::thread::{self, JoinHandle};
use std::time::Instant;

pub(super) const CURVES_TAB: usize = 213;
pub(super) const CURVE_LIVE: usize = 214;
pub(super) const CURVE_IDLE: usize = 215;
pub(super) const CURVE_GAME: usize = 216;
pub(super) const CURVE_RENDER: usize = 217;
pub(super) const CURVE_MIX: usize = 218;
pub(super) const CURVE_CPU: usize = 219;
pub(super) const CURVE_GPU: usize = 220;
pub(super) const CURVE_FIXED: usize = 221;
pub(super) const CURVE_LINE_CPU: usize = 222;
pub(super) const CURVE_LINE_GPU: usize = 223;
pub(super) const CURVE_EDIT: usize = 224;
pub(super) const CURVE_DELETE: usize = 225;
pub(super) const CURVE_RPM: usize = 226;
pub(super) const CURVE_RESET: usize = 227;
pub(super) const CURVE_SAVE: usize = 228;
pub(super) const CURVE_HISTORY: usize = 229;
pub(super) const CURVE_BACK: usize = 230;
pub(super) const CURVE_PREV: usize = 231;
pub(super) const CURVE_NEXT: usize = 232;
pub(super) const CURVE_CUSTOM: usize = 233;
pub(super) const CURVE_SESSION: usize = 234;
pub(super) const CURVE_CONTROL: usize = 235;
pub(super) const MANUAL_CONTROL: usize = 236;
pub(super) const CURVE_PREVIEW: usize = 237;
pub(super) const CURVE_HOME: usize = 238;
pub(super) const FAN_HISTORY: usize = 239;
pub(super) const FAN_LOGIN: usize = 240;
pub(super) const FAN_DIRECT: usize = 241;

struct Session {
    handle: JoinHandle<io::Result<()>>,
    monitor: FanMonitor,
    background: bool,
}

pub(super) fn fan_session(id: usize, preview: bool, admin: bool) -> FanSession {
    match (id, admin && !preview) {
        (MANUAL_CONTROL, true) => FanSession::Auto,
        (MANUAL_CONTROL, false) => FanSession::AutoDemo,
        (CURVE_CONTROL, true) => FanSession::Curve,
        (CURVE_CONTROL, false) => FanSession::CurveDemo,
        (CURVE_SESSION, true) => FanSession::Supervised,
        _ => FanSession::Demo,
    }
}

// Capture the curve once. Editing a draft or changing the preview temperature
// while the dialog is open cannot change its profile or its live inputs.
pub(super) fn session_profile(mode: FanSession, saved: &Curves, draft: &Curves) -> Option<Curves> {
    match mode {
        FanSession::Curve => Some(saved.clone()),
        FanSession::CurveDemo => Some(draft.clone()),
        FanSession::Supervised
        | FanSession::Demo
        | FanSession::Manual
        | FanSession::ManualDemo
        | FanSession::Auto
        | FanSession::AutoDemo => None,
    }
}

impl App {
    pub(super) fn fan_session_label(&self, id: usize) -> &'static str {
        if id == FAN_LOGIN {
            return match self.curve.login {
                FanLogin::On => "登录自动接管 · 开",
                FanLogin::Changed => "重新确认登录接管",
                FanLogin::Off | FanLogin::Unavailable => "登录自动接管 · 关",
            };
        }
        if id == FAN_DIRECT {
            return if self.curve.pending.is_some() {
                "取消本次接管"
            } else if self.curve.background() && self.curve.all_active() {
                "停止并恢复 · 4 路"
            } else if self.curve.background() {
                "停止并恢复"
            } else {
                "按曲线接管"
            };
        }
        if id == MANUAL_CONTROL && self.curve.open() {
            return "返回调速窗口";
        }
        match fan_session(id, self.preview, self.admin) {
            FanSession::Demo => "模拟试转",
            FanSession::Supervised => "单路验证",
            FanSession::CurveDemo => "模拟接管",
            FanSession::Curve => "风扇接管",
            FanSession::ManualDemo => "模拟手动调速",
            FanSession::Manual => "手动调速",
            FanSession::AutoDemo => "模拟自动调速",
            FanSession::Auto => "打开自动调速",
        }
    }
}

pub(super) const X0: i32 = 540;
pub(super) const X1: i32 = 892;
pub(super) const Y0: i32 = 371;
pub(super) const Y1: i32 = 517;
const MODES: [Profile; 4] = [Profile::Mix, Profile::Cpu, Profile::Gpu, Profile::Fixed];

pub(super) struct Editor {
    pub draft: Curves,
    pub input: Input,
    pub index: usize,
    pub sample: usize,
    pub history: History,
    pub page: usize,
    pub rpm: Option<String>,
    pub message: &'static str,
    drag: Option<(i32, i32)>,
    pub last_click: Option<(Instant, i32, i32)>,
    custom: (u8, u8),
    session: Option<Session>,
    pub live: Option<FanFrame>,
    pub login: FanLogin,
    pub pending: Option<Instant>,
}

pub(super) fn position(p: Node) -> (i32, i32) {
    (
        X0 + ((i32::from(p.temp) - 20) * (X1 - X0) + 40) / 80,
        Y1 - (i32::from(p.duty) * (Y1 - Y0) + 50) / 100,
    )
}
pub(super) fn in_plot(x: i32, y: i32) -> bool {
    (X0 - 6..=X1 + 6).contains(&x) && (Y0 - 6..=Y1 + 6).contains(&y)
}
fn node_at(x: i32, y: i32) -> Node {
    Node {
        temp: (20.0 + 80.0 * (x - X0) as f32 / (X1 - X0) as f32)
            .round()
            .clamp(20., 100.) as u8,
        duty: (100.0 * (Y1 - y) as f32 / (Y1 - Y0) as f32)
            .round()
            .clamp(0., 100.) as u8,
    }
}

impl Editor {
    pub fn new(s: &Settings) -> Self {
        Self {
            draft: s.curves.clone(),
            input: if s.curves.mode == Profile::Gpu {
                Input::Gpu
            } else {
                Input::Cpu
            },
            index: 0,
            sample: CURVE_LIVE,
            history: History::default(),
            page: 0,
            rpm: Some(s.fan.clone()),
            message: "",
            drag: None,
            last_click: None,
            custom: (60, 60),
            session: None,
            live: None,
            login: FanLogin::Unavailable,
            pending: None,
        }
    }
    pub(super) fn all_active(&self) -> bool {
        self.live
            .as_ref()
            .is_some_and(|v| v.lanes.iter().all(Option::is_some))
    }

    pub fn background(&self) -> bool {
        self.session.as_ref().is_some_and(|s| s.background)
    }
    pub fn open(&self) -> bool {
        self.session.is_some()
    }
    pub fn temperatures(&self, snap: &ch270::model::Snapshot) -> (Option<f32>, Option<f32>) {
        let (c, g) = match self.sample {
            CURVE_IDLE => (43., 36.),
            CURVE_GAME => (57., 73.),
            CURVE_RENDER => (83., 46.),
            CURVE_CUSTOM => (self.custom.0 as f32, self.custom.1 as f32),
            _ => return snap.curve_temperatures(),
        };
        (Some(c), Some(g))
    }
    pub fn clamp_page(&mut self, count: usize) {
        self.page = self
            .page
            .min(count.saturating_sub(1) / paint::curve_monitor::PER_PAGE);
    }
    pub fn enabled(&self, id: usize, a: &App) -> bool {
        match id {
            FAN_LOGIN => self.login != FanLogin::Unavailable,
            FAN_DIRECT => {
                self.pending.is_some()
                    || self.background()
                    || (!self.open() && self.login == FanLogin::On)
            }
            CURVE_SESSION | CURVE_CONTROL => !self.open() && self.pending.is_none(),
            MANUAL_CONTROL => self.pending.is_none(),
            CURVE_PREV => self.page > 0,
            CURVE_NEXT => {
                (self.page + 1) * paint::curve_monitor::PER_PAGE < a.status.snapshot.controls.len()
            }
            CURVE_RPM => !a.status.snapshot.fans.is_empty(),
            CURVE_DELETE => self.draft.mode != Profile::Fixed && self.line().len() > 2,
            CURVE_LINE_CPU | CURVE_LINE_GPU => self.draft.mode == Profile::Mix,
            CURVE_SAVE => !a.preview || self.draft != a.settings.curves,
            _ => true,
        }
    }
    pub fn selected(&self, id: usize) -> bool {
        match id {
            CURVE_CUSTOM | CURVE_LIVE..=CURVE_RENDER => id == self.sample,
            CURVE_MIX..=CURVE_FIXED => self.draft.mode == MODES[id - CURVE_MIX],
            CURVE_LINE_CPU | CURVE_LINE_GPU => {
                self.draft.mode != Profile::Fixed
                    && (id == CURVE_LINE_CPU) == (self.input == Input::Cpu)
            }
            _ => false,
        }
    }
    fn select(&mut self, input: Input) {
        if self.input != input {
            self.input = input;
            self.index = 0;
        }
    }
    pub fn line(&self) -> &[Node] {
        self.draft.points(self.input)
    }
    pub fn point(&self) -> Node {
        self.line()[self.index]
    }
    fn delete(&mut self) {
        if self.draft.remove(self.input, self.index) {
            self.index = self.index.min(self.line().len() - 1);
            self.message = "";
        } else {
            self.message = "每条曲线至少保留两个节点";
        }
    }
    fn action(&mut self, id: usize) {
        self.message = "";
        self.last_click = None;
        match id {
            CURVE_LIVE..=CURVE_RENDER => self.sample = id,
            CURVE_MIX..=CURVE_FIXED => {
                self.draft.mode = MODES[id - CURVE_MIX];
                match self.draft.mode {
                    Profile::Cpu => self.select(Input::Cpu),
                    Profile::Gpu => self.select(Input::Gpu),
                    _ => {}
                }
            }
            CURVE_LINE_CPU => self.select(Input::Cpu),
            CURVE_LINE_GPU => self.select(Input::Gpu),
            CURVE_DELETE => self.delete(),
            CURVE_RESET => {
                self.draft = Curves::default();
                self.index = 0;
                self.input = Input::Cpu;
            }
            CURVE_PREV => self.page = self.page.saturating_sub(1),
            CURVE_NEXT => self.page += 1,
            _ => {}
        }
    }
    fn hit(&self, x: i32, y: i32) -> Option<usize> {
        self.line()
            .iter()
            .enumerate()
            .map(|(i, &p)| {
                let (px, py) = position(p);
                (i, (px - x).pow(2) + (py - y).pow(2))
            })
            .filter(|&(_, d)| d <= 81)
            .min_by_key(|&(_, d)| d)
            .map(|(i, _)| i)
    }
    fn press(&mut self, x: i32, y: i32, right: bool) {
        self.message = "";
        self.end_drag();
        let p = node_at(x, y);
        if self.draft.mode == Profile::Fixed {
            if !right {
                self.draft.fixed = p.duty;
                self.drag = Some((0, 0));
            }
        } else if let Some(index) = self.hit(x, y) {
            self.index = index;
            if right {
                self.delete()
            } else {
                let (px, py) = position(self.point());
                self.drag = Some((px - x, py - y));
            }
        } else if !right {
            if let Some(index) = self.draft.insert(self.input, p) {
                self.index = index;
                self.drag = Some((0, 0));
            } else if self.line().iter().any(|n| n.temp == p.temp) {
                self.message = "该温度已有节点，请拖动原点";
            } else {
                self.message = "每条曲线最多 12 个节点";
            }
        }
    }
    fn motion(&mut self, x: i32, y: i32) {
        let Some((dx, dy)) = self.drag else { return };
        let mut p = node_at(x + dx, y + dy);
        if self.draft.mode == Profile::Fixed {
            self.draft.fixed = p.duty;
            return;
        }
        let line = self.line();
        if self.index > 0 {
            p.temp = p.temp.max(line[self.index - 1].temp + 1);
        }
        if let Some(next) = line.get(self.index + 1) {
            p.temp = p.temp.min(next.temp - 1);
        }
        self.draft.set(self.input, self.index, p);
    }
    pub fn end_drag(&mut self) {
        self.drag = None;
    }
    pub fn dragging(&self) -> bool {
        self.drag.is_some()
    }
    fn numeric(&mut self, s: &str) -> bool {
        if self.draft.mode == Profile::Fixed {
            if let Ok(value @ 0..=100) = s.trim().parse::<u8>() {
                self.draft.fixed = value;
                return true;
            }
            return false;
        }
        pair(s)
            .is_some_and(|(temp, duty)| self.draft.set(self.input, self.index, Node { temp, duty }))
    }
    fn simulate(&mut self, s: &str) -> bool {
        if let Some(v @ (20..=100, 20..=100)) = pair(s) {
            self.custom = v;
            self.sample = CURVE_CUSTOM;
            return true;
        }
        false
    }
}

fn pair(s: &str) -> Option<(u8, u8)> {
    let (a, b) = s.trim().split_once([',', '，'])?;
    Some((a.trim().parse().ok()?, b.trim().parse().ok()?))
}
fn custom(hwnd: HWND) {
    let (cpu, gpu) = with_app(|a| a.curve.custom);
    if let Some(input) = rename::show_prompt(
        hwnd,
        "自定义模拟温度",
        "CPU 温度，GPU 温度（°C）",
        &format!("{cpu}，{gpu}"),
        "例如 65，72",
        "用逗号隔开两个 20 至 100 的整数，不影响实时读数。",
        true,
    ) {
        change_app(|a| {
            if a.panel == Panel::Curves {
                a.curve.message = if a.curve.simulate(&input) {
                    ""
                } else {
                    "请输入两项温度，例如 65，72"
                };
            }
        })
    }
}
fn precise(hwnd: HWND) {
    let (fixed, text) = with_app(|a| {
        let e = &a.curve;
        if e.draft.mode == Profile::Fixed {
            (true, e.draft.fixed.to_string())
        } else {
            let p = e.point();
            (false, format!("{}，{}", p.temp, p.duty))
        }
    });
    let (title, detail, help) = if fixed {
        (
            "固定占空比",
            "目标占空比（%）",
            "输入 0 至 100 的整数。仅用于预演。",
        )
    } else {
        (
            "精确编辑节点",
            "温度（°C），占空比（%）",
            "用逗号隔开。温度 20 至 100，不能越过相邻节点。",
        )
    };
    if let Some(value) = rename::show_prompt(hwnd, title, detail, &text, "请输入数值", help, true)
    {
        change_app(|a| {
            if a.panel == Panel::Curves {
                let c = &mut a.curve;
                c.message = if c.numeric(&value) {
                    ""
                } else {
                    "输入无效，请检查范围和节点顺序"
                };
            }
        });
    }
}
pub(super) fn curve_command(hwnd: HWND, id: usize) {
    if !with_app(|a| {
        // The manual panel can also be opened from the tray. Permissions
        // always come from this instance, even for a tray command.
        (id == MANUAL_CONTROL || matches!(a.panel, Panel::Curves | Panel::History))
            && a.enabled(id)
            && (id == MANUAL_CONTROL || BUTTONS.iter().any(|b| b.id == id && b.visible(a.panel)))
    }) {
        return;
    }
    match id {
        CURVE_SESSION | CURVE_CONTROL | MANUAL_CONTROL => {
            if return_to_session() {
                return;
            }
            let (mode, profile) = with_app(|a| {
                let mode = fan_session(id, a.preview, a.admin);
                (
                    mode,
                    session_profile(mode, &a.settings.curves, &a.curve.draft),
                )
            });
            if mode == FanSession::Curve && with_app(|a| a.curve.draft != a.settings.curves) {
                error(hwnd, "请先返回曲线页保存或撤销草稿，再打开实机调速。");
                return;
            }
            // Deployment and waiting stay off the UI thread. Dropping the
            // handle never kills the helper during recovery.
            let monitor = FanMonitor::default();
            let observer = monitor.clone();
            match thread::Builder::new()
                .name("fan-dialog".into())
                .spawn(move || mode.run_with_profile(profile.as_ref(), &observer))
            {
                Ok(handle) => change_app(|a| {
                    a.curve.session = Some(Session {
                        handle,
                        monitor,
                        background: false,
                    })
                }),
                Err(e) => error(hwnd, &format!("无法打开风扇验证窗口。{e}")),
            }
        }
        CURVE_RPM => {
            let rows = with_app(|a| {
                a.status
                    .snapshot
                    .fans
                    .iter()
                    .map(|(name, n)| {
                        (
                            name.clone(),
                            (
                                format!("{name}   ·   {n} RPM"),
                                a.curve.rpm.as_ref() == Some(name),
                            ),
                        )
                    })
                    .collect::<Vec<_>>()
            });
            let labels = rows.iter().map(|(_, l)| l.clone()).collect::<Vec<_>>();
            if let Some(i) = tray::choose(hwnd, id, &labels)
                && let Some((name, _)) = rows.get(i)
            {
                change_app(|a| a.curve.rpm = Some(name.clone()));
            }
        }
        CURVE_EDIT => precise(hwnd),
        CURVE_CUSTOM => custom(hwnd),
        CURVE_SAVE => {
            let result = change_app(|a| {
                let mut s = a.settings.clone();
                s.curves = a.curve.draft.clone();
                if !a.preview && s == a.settings {
                    // Explicitly persist a migrated profile with default nodes.
                    s.save()?;
                } else {
                    a.apply_settings(s)?;
                }
                a.curve.message = if a.preview {
                    "已暂存，仅本次预览有效"
                } else {
                    "已保存，不影响已打开的调速会话"
                };
                Ok::<_, io::Error>(())
            });
            if let Err(e) = result {
                error(hwnd, &format!("曲线保存失败。{e}"))
            }
        }
        _ => change_app(|a| a.curve.action(id)),
    }
    refresh(hwnd);
}
// Match a top-level dialog owned by this particular child only. Never
// activate another copy of CH270, a sensor collector or an arbitrary title.
unsafe extern "system" fn find_dialog(hwnd: HWND, data: LPARAM) -> i32 {
    unsafe {
        let (pid, found) = &mut *(data as *mut (u32, HWND));
        let mut owner = 0;
        GetWindowThreadProcessId(hwnd, &mut owner);
        if *pid != owner {
            return 1;
        }
        let mut title = [0u16; 96];
        let n = GetWindowTextW(hwnd, title.as_mut_ptr(), title.len() as i32);
        let title = String::from_utf16_lossy(&title[..n as usize]);
        if let Some((kind, mode)) = title.rsplit_once(" · ")
            && matches!(
                kind,
                "CH270 · 多路调速" | "CH270 · 风扇持续调速" | "CH270 · 风扇单路验证"
            )
            && matches!(mode, "实机" | "离线模拟")
        {
            *found = hwnd;
            return 0;
        }
        1
    }
}

/// A pending open or release also occupies the slot. The owner must be
/// able to finish recovery even if the user clicks Exit twice.
pub(super) fn return_to_session() -> bool {
    session_action(false)
}

fn session_action(stop: bool) -> bool {
    let Some(pid) = with_app(|a| a.curve.session.as_ref().map(|s| s.monitor.pid())) else {
        return false;
    };
    if pid != 0 {
        let mut query: (u32, HWND) = (pid, null_mut());
        unsafe {
            EnumWindows(Some(find_dialog), std::ptr::addr_of_mut!(query) as LPARAM);
            let hwnd = query.1;
            if !hwnd.is_null()
                && with_app(|a| {
                    a.curve
                        .session
                        .as_ref()
                        .is_some_and(|s| s.monitor.pid() == pid && !s.handle.is_finished())
                })
            {
                if stop && with_app(|a| a.curve.background()) {
                    return PostMessageW(hwnd, WM_CLOSE, 0, 0) != 0;
                }
                if IsWindowVisible(hwnd) == 0 && with_app(|a| a.curve.background()) {
                    PostMessageW(hwnd, WM_APP + 64, 0, 0);
                    return true;
                }
                if IsIconic(hwnd) != 0 {
                    ShowWindowAsync(hwnd, SW_RESTORE);
                }
                let popup = GetLastActivePopup(hwnd);
                let mut owner = 0;
                GetWindowThreadProcessId(popup, &mut owner);
                SetForegroundWindow(if owner == pid && IsWindowVisible(popup) != 0 {
                    popup
                } else {
                    hwnd
                });
            }
        }
    }
    !stop
}

pub(super) fn poll_session(hwnd: HWND) -> bool {
    login::poll(hwnd);
    let previous = with_app(|a| a.fan_session_label(FAN_DIRECT));
    let (done, changed) = change_app(|a| {
        let c = &mut a.curve;
        if c.session.as_ref().is_some_and(|s| s.handle.is_finished()) {
            c.live = None;
            return (c.session.take(), true);
        }
        let next = c.session.as_ref().and_then(|s| s.monitor.frame());
        let changed = next != c.live;
        c.live = next;
        (None, changed)
    });
    if let Some(session) = done {
        refresh_login();
        refresh(hwnd);
        if let Err(e) = session
            .handle
            .join()
            .unwrap_or_else(|_| Err(io::Error::other("风扇调速启动线程异常退出")))
        {
            error(hwnd, &e.to_string());
        }
    } else if changed {
        // Keep the accessible status in sync even with the main window in the tray.
        let label = with_app(|a| a.fan_session_label(FAN_DIRECT));
        if previous != label {
            unsafe { SetWindowTextW(GetDlgItem(hwnd, FAN_DIRECT as i32), wide(label).as_ptr()) };
        }
    }
    changed
}

pub(super) fn refresh_live(hwnd: HWND) {
    let panel = with_app(|a| a.panel);
    let ids: &[usize] = match panel {
        Panel::FanControl => &[MANUAL_CONTROL, FAN_DIRECT, FAN_LOGIN],
        Panel::Curves => &[CURVE_RPM],
        Panel::History => &[CURVE_PREV, CURVE_NEXT, CURVE_SESSION, CURVE_CONTROL],
        _ => return,
    };
    for &id in ids {
        let enabled = with_app(|a| a.enabled(id));
        unsafe {
            let btn = GetDlgItem(hwnd, id as i32);
            if (IsWindowEnabled(btn) != 0) != enabled {
                EnableWindow(btn, enabled as i32);
            }
            InvalidateRect(btn, null(), 0);
        }
    }
}
pub(super) fn down(hwnd: HWND, x: i32, y: i32, msg: u32) -> bool {
    if !in_plot(x, y) {
        return false;
    }
    let right = msg == WM_RBUTTONDOWN;
    let double = change_app(|a| {
        let c = &mut a.curve;
        if !right
            && c.last_click.take().is_some_and(|(t, x0, y0)| {
                t.elapsed().as_millis() <= unsafe { GetDoubleClickTime() } as u128
                    && (x0 - x).abs() < 5
                    && (y0 - y).abs() < 5
            })
            && (c.draft.mode == Profile::Fixed || c.hit(x, y) == Some(c.index))
        {
            return true;
        }
        c.last_click = (!right).then_some((Instant::now(), x, y));
        c.press(x, y, right);
        false
    });
    if double {
        curve_command(hwnd, CURVE_EDIT);
        return true;
    }
    unsafe {
        SetFocus(hwnd);
        if with_app(|a| a.curve.dragging()) {
            SetCapture(hwnd);
        }
    }
    refresh(hwnd);
    true
}
pub(super) fn drag(hwnd: HWND, x: i32, y: i32, finish: bool) {
    change_app(|a| {
        a.curve.motion(x, y);
        if finish {
            a.curve.end_drag();
        }
    });
    unsafe {
        if finish {
            ReleaseCapture();
            refresh(hwnd);
        } else {
            InvalidateRect(hwnd, null(), 0);
        }
    }
}
pub(super) fn key(hwnd: HWND, vk: u16) -> bool {
    if with_app(|a| a.curve.dragging()) {
        return false;
    }
    match vk {
        VK_DELETE => curve_command(hwnd, CURVE_DELETE),
        VK_LEFT | VK_RIGHT if unsafe { GetFocus() } == hwnd => {
            change_app(|a| {
                let c = &mut a.curve;
                let n = c.line().len();
                c.index = if vk == VK_LEFT {
                    (c.index + n - 1) % n
                } else {
                    (c.index + 1) % n
                };
            });
            refresh(hwnd);
        }
        VK_RETURN if unsafe { GetFocus() } == hwnd => curve_command(hwnd, CURVE_EDIT),
        _ => return false,
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn temperature_scenarios_do_not_edit_the_live_profile() {
        let settings = Settings::default();
        let mut editor = Editor::new(&settings);
        let empty = ch270::model::Snapshot::default();
        for (id, expected) in [(CURVE_IDLE, 30), (CURVE_GAME, 78), (CURVE_RENDER, 87)] {
            editor.action(id);
            let (cpu, gpu) = editor.temperatures(&empty);
            assert_eq!(editor.draft.evaluate(cpu, gpu).target, Some(expected));
        }
        assert!(editor.simulate("62， 60"));
        assert!(!editor.simulate("62, 60,"));
        assert!(!editor.simulate("101,60"));
        let (cpu, gpu) = editor.temperatures(&empty);
        assert_eq!(editor.draft.evaluate(cpu, gpu).target, Some(53));
        editor.action(CURVE_LIVE);
        assert_eq!(editor.temperatures(&empty), (None, None));
        assert_eq!(editor.draft, settings.curves);
    }

    #[test]
    fn plot_round_trips_every_editable_coordinate() {
        for temp in 20..=100 {
            for duty in 0..=100 {
                let p = Node { temp, duty };
                let (x, y) = position(p);
                assert!(in_plot(x, y));
                assert_eq!(node_at(x, y), p);
            }
        }
    }

    #[test]
    fn inserted_node_stops_before_neighbor_and_deletes_at_its_visible_position() {
        let mut c = Editor::new(&Settings::default());
        let original = c.draft.clone();
        c.press(659, 400, false);
        assert_eq!(c.line().len(), 7);
        c.motion(676, 410);
        assert_eq!(c.point(), Node { temp: 47, duty: 73 });
        c.end_drag();
        let (x, y) = position(c.point());
        c.press(x, y, true);
        assert_eq!(c.draft, original);
        assert!(!c.dragging());
    }

    #[test]
    fn precise_entry_rejects_invalid_edits_and_fixed_does_not_move_nodes() {
        let mut c = Editor::new(&Settings::default());
        c.action(CURVE_GPU);
        assert_eq!(c.input, Input::Gpu);
        let old = c.draft.clone();
        for s in ["40,20", "29,101", "30,,22", "30,", "-1,0", "30.5,30"] {
            assert!(!c.numeric(s));
            assert_eq!(c.draft, old);
        }
        assert!(c.numeric("35, 29"));
        assert_eq!(c.point(), Node { temp: 35, duty: 29 });
        c.action(CURVE_FIXED);
        assert!(!c.numeric("30,22"));
        assert!(c.numeric("55"));
        c.press(590, 440, false);
        c.motion(670, Y0 - 10);
        c.end_drag();
        assert_eq!(c.draft.fixed, 100);
        assert_eq!(c.point(), Node { temp: 35, duty: 29 });
        c.action(CURVE_RESET);
        assert_eq!(c.draft, Curves::default());
    }
}
