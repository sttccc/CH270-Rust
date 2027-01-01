//! One editor and one active controller. Edits stay local until Apply.
use super::*;
pub(super) use ch270::sensors::{FanInput, FanLogin};
use ch270::{
    curves::{History, Point as Node},
    sensors::{FanFrame, FanMonitor, FanOutcome, FanProfiles, FanResponse},
};
use std::{
    thread::{self, JoinHandle},
    time::Instant,
};
mod login;
mod recovery;
pub(super) use login::{
    cancel, exit_when_restored, interrupt, poll_session, refresh_login, resume, schedule_login,
};
pub(super) use recovery::Pause;

pub(super) const CURVES_TAB: usize = 213;
pub(super) const FAN_FIRST: usize = 214;
pub(super) const FAN_LAST: usize = 217;
pub(super) const CURVE_CPU: usize = 218;
pub(super) const CURVE_GPU: usize = 219;
pub(super) const CURVE_MIX: usize = 220;
pub(super) const CURVE_FIXED: usize = 221;
pub(super) const MIN_MINUS: usize = 222;
pub(super) const MIN_PLUS: usize = 223;
pub(super) const CURVE_DELETE: usize = 224;
pub(super) const CURVE_RESET: usize = 225;
pub(super) const CURVE_SAVE: usize = 226;
pub(super) const FAN_HISTORY: usize = 227;
pub(super) const CURVE_BACK: usize = 228;
pub(super) const CURVE_PREV: usize = 229;
pub(super) const CURVE_NEXT: usize = 230;
pub(super) const RESPONSE_FIRST: usize = 231;
pub(super) const RESPONSE_LAST: usize = 234;
pub(super) const RESPONSE_CUSTOM: usize = 235;
pub(super) const TEMP_MINUS: usize = 236;
pub(super) const TEMP_PLUS: usize = 237;
pub(super) const DUTY_MINUS: usize = 238;
pub(super) const DUTY_PLUS: usize = 239;
pub(super) const RESPONSE_MINUS: usize = 242;
pub(super) const RESPONSE_END: usize = 253;
pub(super) const FAN_LOGIN: usize = 240;
pub(super) const FAN_DIRECT: usize = 241;
pub(super) const HEADERS: [(&str, &str); 4] = [
    ("CPU_FAN", "CPU"),
    ("SYS_FAN1", "System 1"),
    ("SYS_FAN2", "System 2"),
    ("SYS_FAN4", "System 4"),
];
pub(super) const X0: i32 = 90;
pub(super) const X1: i32 = 638;
pub(super) const Y0: i32 = 300;
pub(super) const Y1: i32 = 573;
const SOURCES: [FanInput; 3] = [FanInput::Cpu, FanInput::Gpu, FanInput::Max];

struct Session {
    handle: JoinHandle<io::Result<FanOutcome>>,
    monitor: FanMonitor,
    stopping: bool,
    stalled: bool,
    attempt: u8,
    exit: bool,
}

#[derive(Clone, PartialEq, Default)]
pub(super) struct Plan {
    pub curves: FanProfiles,
    pub fixed: [Option<u8>; 4],
}

pub(super) struct Editor {
    pub draft: Plan,
    saved: Plan,
    pub lane: usize,
    pub index: usize,
    pub response_open: bool,
    drag: Option<(i32, i32)>,
    pub history: History,
    pub page: usize,
    pub message: &'static str,
    invalid: bool,
    session: Option<Session>,
    pub live: Option<FanFrame>,
    pub login: FanLogin,
    automatic: recovery::AutoStart,
    sandbox: bool,
    applying: bool,
    pub(super) handoff: upgrade::Handoff,
    release_error: bool,
}

pub(super) fn position(p: Node) -> (i32, i32) {
    (
        X0 + ((i32::from(p.temp) - 20) * (X1 - X0) + 40) / 80,
        Y1 - (i32::from(p.duty) * (Y1 - Y0) + 50) / 100,
    )
}
pub(super) fn conditional(id: usize) -> bool {
    matches!(id, CURVE_CPU..=MIN_PLUS | RESPONSE_FIRST..=RESPONSE_LAST | RESPONSE_MINUS..=RESPONSE_END)
}
pub(super) fn in_plot(x: i32, y: i32) -> bool {
    (X0 - 10..=X1 + 10).contains(&x) && (Y0 - 10..=Y1 + 10).contains(&y)
}
fn node_at(x: i32, y: i32) -> Node {
    Node {
        temp: (20. + 80. * (x - X0) as f32 / (X1 - X0) as f32)
            .round()
            .clamp(20., 100.) as u8,
        duty: (100. * (Y1 - y) as f32 / (Y1 - Y0) as f32)
            .round()
            .clamp(1., 100.) as u8,
    }
}
impl Editor {
    pub fn new(sandbox: bool) -> Self {
        let plans = if sandbox {
            Ok(FanProfiles::default())
        } else {
            FanProfiles::load()
        };
        let invalid = plans.is_err();
        let saved = Plan {
            curves: plans.unwrap_or_default(),
            ..Default::default()
        };
        Self {
            draft: saved.clone(),
            saved,
            lane: 0,
            index: 0,
            response_open: false,
            drag: None,
            history: History::default(),
            page: 0,
            message: "",
            invalid,
            session: None,
            live: None,
            login: FanLogin::Unavailable,
            automatic: recovery::AutoStart::default(),
            sandbox,
            applying: false,
            handoff: Default::default(),
            release_error: false,
        }
    }
    pub(super) fn available_for_upgrade(&self) -> bool {
        !self.invalid
            && !self.release_error
            && !self.applying
            && !self.dirty()
            && !self.pending()
            && !self.stopping()
            && self.saved.fixed == [None; 4]
            && match self.login {
                FanLogin::On => self.session.as_ref().is_some_and(|s| {
                    !s.exit
                        && !s.handle.is_finished()
                        && !s.monitor.applying()
                        && s.monitor
                            .frame()
                            .is_some_and(|frame| frame.lanes.iter().all(Option::is_some))
                }),
                FanLogin::Off => !self.open(),
                _ => false,
            }
    }
    pub fn pending(&self) -> bool {
        self.automatic.pending()
    }
    pub fn dirty(&self) -> bool {
        self.draft != self.saved
    }
    pub fn open(&self) -> bool {
        self.session.is_some()
    }
    pub fn stopping(&self) -> bool {
        self.session.as_ref().is_some_and(|s| s.stopping)
    }
    pub fn all_active(&self) -> bool {
        self.live
            .as_ref()
            .is_some_and(|v| v.lanes.iter().all(Option::is_some))
    }
    pub fn clamp_page(&mut self, count: usize) {
        self.page = self
            .page
            .min(count.saturating_sub(1) / paint::curve_monitor::PER_PAGE)
    }
    pub fn line(&self) -> &[Node] {
        self.draft.curves.lines()[self.lane]
    }
    pub fn fixed(&self) -> Option<u8> {
        self.draft.fixed[self.lane]
    }
    pub fn minimum(&self) -> u8 {
        self.draft.curves.minimum[self.lane]
    }
    pub fn source(&self) -> FanInput {
        self.draft.curves.source[self.lane]
    }
    pub fn select(&mut self, lane: usize) {
        self.response_open = false;
        self.lane = lane;
        self.index = 0;
        self.drag = None;
        self.message = "";
    }
    pub fn response(&self) -> FanResponse {
        self.draft.curves.response[self.lane]
    }
    pub fn visible(&self, id: usize) -> bool {
        match id {
            RESPONSE_MINUS..=RESPONSE_END => self.response_open,
            CURVE_CPU..=MIN_PLUS | RESPONSE_FIRST..=RESPONSE_LAST => !self.response_open,
            _ => true,
        }
    }
    fn adjusted(&self, id: usize) -> FanResponse {
        let mut r = self.response();
        let step = if id.is_multiple_of(2) { -1 } else { 1 };
        let value = match (id - RESPONSE_MINUS) / 2 {
            0 => &mut r.window,
            1 => &mut r.band,
            2 => &mut r.rise,
            3 => &mut r.fall,
            4 => &mut r.up,
            _ => &mut r.down,
        };
        *value = value.saturating_add_signed(if id <= RESPONSE_MINUS + 1 {
            2 * step
        } else {
            step
        });
        if r.valid() { r } else { self.response() }
    }
    pub fn attempt(&self) -> u8 {
        self.session.as_ref().map_or(0, |s| s.attempt)
    }
    pub fn status(&self) -> &'static str {
        if self.stopping() {
            "正在恢复"
        } else if self.pending() {
            "准备中"
        } else if self.applying {
            "应用中"
        } else if self.all_active() {
            "4 路调速中"
        } else if self.open() {
            match self.attempt() {
                1 => "重试 1/3",
                2 => "重试 2/3",
                3 => "重试 3/3",
                _ => "连接中",
            }
        } else {
            "未接管"
        }
    }
    pub fn hint(&self, admin: bool) -> &'static str {
        if self.invalid {
            "无法读取曲线文件。请核对 fan-control.json 后重启。"
        } else if self.session.as_ref().is_some_and(|s| s.stalled) {
            "调速反馈超时，正在等待恢复确认，请核对实际转速。"
        } else if self.stopping() {
            "正在恢复原控制模式，请等待转速反馈。"
        } else if self.applying {
            "正在等待控制器回报新的设置。"
        } else if self.pending() {
            "等待桌面和传感器就绪，将按已保存的曲线调速。"
        } else if self.attempt() > 0 {
            "暂未识别到主板控制器，正在重新检测。可取消本次接管。"
        } else if self.open() && self.live.is_none() {
            "正在核对主板和四路风扇反馈，可取消本次接管。"
        } else if !self.message.is_empty() {
            self.message
        } else if self.login == FanLogin::Changed {
            "已保存的曲线有变化，请重新确认登录接管。"
        } else if !admin && !self.sandbox {
            "调速需要管理员权限。点下方按钮重新启动。"
        } else if self.fixed().is_some() {
            "上下拖动水平线设置固定输出，仅在本次调速生效。"
        } else if self.response_open {
            "曲线和响应参数可同时编辑。按 Esc 收起参数。"
        } else if self.dirty() {
            "有改动尚未应用。保存后按新曲线调速。"
        } else if self.login == FanLogin::Unavailable && !self.open() {
            "如需登录接管，在设置中开启 PawnIO 管理员登录启动。"
        } else {
            "拖动节点调整曲线，单击空白加点，右键删点。选中后可用方向键微调。"
        }
    }
    pub fn enabled(&self, id: usize, a: &App) -> bool {
        if !self.visible(id) {
            return false;
        }
        let ready = !self.invalid
            && !self.applying
            && !self.stopping()
            && !self.pending()
            && (!self.open() || self.all_active());
        match id {
            FAN_DIRECT => self.pending() || (!self.stopping() && (self.open() || !self.invalid)),
            FAN_LOGIN => {
                self.login != FanLogin::Unavailable && (self.login == FanLogin::On || ready)
            }
            CURVE_SAVE => ready && (self.dirty() || self.login == FanLogin::Changed),
            CURVE_RESET => self.dirty(),
            RESPONSE_FIRST..=RESPONSE_CUSTOM => self.fixed().is_none(),
            RESPONSE_MINUS..=RESPONSE_END => {
                self.fixed().is_none() && self.adjusted(id) != self.response()
            }
            CURVE_FIXED => self.all_active() && ready,
            TEMP_MINUS..=DUTY_PLUS => self.adjusted_point(id) != self.point(),
            CURVE_DELETE => self.fixed().is_none() && self.line().len() > 2,
            MIN_MINUS => self.minimum() > 1,
            MIN_PLUS => self.minimum() < 100,
            CURVE_PREV => self.page > 0,
            CURVE_NEXT => {
                (self.page + 1) * paint::curve_monitor::PER_PAGE < a.status.snapshot.controls.len()
            }
            _ => true,
        }
    }
    pub fn selected(&self, id: usize) -> bool {
        match id {
            FAN_FIRST..=FAN_LAST => self.lane == id - FAN_FIRST,
            CURVE_CPU..=CURVE_MIX => {
                self.fixed().is_none() && self.source() == SOURCES[id - CURVE_CPU]
            }
            CURVE_FIXED => self.fixed().is_some(),
            CURVE_SAVE => self.dirty(),
            RESPONSE_FIRST..=RESPONSE_LAST => {
                !self.response_open
                    && self.fixed().is_none()
                    && self.response() == FanResponse::PRESETS[id - RESPONSE_FIRST]
            }
            RESPONSE_CUSTOM => {
                self.fixed().is_none()
                    && (self.response_open || !FanResponse::PRESETS.contains(&self.response()))
            }
            FAN_LOGIN => self.login == FanLogin::On,
            FAN_DIRECT => !self.open(),
            _ => false,
        }
    }
    fn delete(&mut self) {
        if self.fixed().is_none() && self.line().len() > 2 {
            self.draft.curves.line_mut(self.lane).remove(self.index);
            self.index = self.index.min(self.line().len() - 1);
            self.message = "";
        }
    }
    fn action(&mut self, id: usize) {
        self.message = "";
        self.drag = None;
        let i = self.lane;
        match id {
            FAN_FIRST..=FAN_LAST => self.select(id - FAN_FIRST),
            CURVE_CPU..=CURVE_MIX => {
                self.draft.curves.source[i] = SOURCES[id - CURVE_CPU];
                self.draft.fixed[i] = None;
            }
            RESPONSE_FIRST..=RESPONSE_LAST if self.fixed().is_none() => {
                self.draft.curves.response[i] = FanResponse::PRESETS[id - RESPONSE_FIRST];
                self.response_open = false;
            }
            RESPONSE_CUSTOM if self.fixed().is_none() => self.response_open = !self.response_open,
            RESPONSE_MINUS..=RESPONSE_END if self.response_open => {
                self.draft.curves.response[i] = self.adjusted(id);
            }
            CURVE_FIXED => {
                self.response_open = false;
                let demand = self
                    .live
                    .and_then(|f| f.lanes[i])
                    .map(|v| v.command)
                    .unwrap_or(100);
                self.draft.fixed[i] = Some(self.fixed().unwrap_or(demand).max(self.minimum()));
            }
            MIN_MINUS | MIN_PLUS => {
                let low = self
                    .minimum()
                    .saturating_add_signed(if id == MIN_PLUS { 1 } else { -1 })
                    .clamp(1, 100);
                self.draft.curves.minimum[i] = low;
                self.draft.fixed[i] = self.fixed().map(|d| d.max(low));
            }
            TEMP_MINUS..=DUTY_PLUS => self.set_point(self.adjusted_point(id)),
            CURVE_DELETE => self.delete(),
            CURVE_RESET => {
                self.draft = self.saved.clone();
                self.select(i);
            }
            CURVE_PREV => self.page = self.page.saturating_sub(1),
            CURVE_NEXT => self.page += 1,
            _ => {}
        }
    }
    pub fn point(&self) -> Node {
        let mut node = self.line()[self.index];
        if let Some(fixed) = self.fixed() {
            node.duty = fixed;
        }
        node
    }
    fn adjusted_point(&self, id: usize) -> Node {
        let mut p = self.point();
        match id {
            TEMP_MINUS => p.temp -= 1,
            TEMP_PLUS => p.temp += 1,
            DUTY_MINUS => p.duty -= 1,
            DUTY_PLUS => p.duty += 1,
            _ => {}
        }
        self.constrain(p)
    }
    fn set_point(&mut self, p: Node) {
        let p = self.constrain(p);
        self.message = "";
        if self.fixed().is_some() {
            self.draft.fixed[self.lane] = Some(p.duty);
        } else {
            self.draft.curves.line_mut(self.lane)[self.index] = p;
        }
    }
    fn constrain(&self, mut p: Node) -> Node {
        let line = self.line();
        if self.fixed().is_some() {
            return Node {
                temp: line[self.index].temp,
                duty: p.duty.clamp(self.minimum(), 100),
            };
        }
        p.temp = p.temp.clamp(20, 100);
        p.duty = p.duty.clamp(1, 100);
        if self.index > 0 {
            let prev = line[self.index - 1];
            p.temp = p.temp.max(prev.temp + 1);
            p.duty = p.duty.max(prev.duty);
        }
        if let Some(next) = line.get(self.index + 1) {
            p.temp = p.temp.min(next.temp - 1);
            p.duty = p.duty.min(next.duty);
        }
        p
    }
    pub fn near_node(&self, x: i32, y: i32) -> Option<(usize, i32, i32)> {
        self.line()
            .iter()
            .enumerate()
            .filter_map(|(i, &node)| {
                let (px, py) = position(node);
                let dist = (px - x).pow(2) + (py - y).pow(2);
                (dist <= 14 * 14).then_some((dist, i, px, py))
            })
            .min()
            .map(|(_, i, px, py)| (i, px, py))
    }
    fn press(&mut self, x: i32, y: i32, right: bool) {
        self.drag = None;
        self.message = "";
        let p = node_at(x, y);
        if self.fixed().is_some() {
            if !right {
                self.set_point(p);
                self.drag = Some((0, 0));
            }
            return;
        }
        if let Some((index, px, py)) = self.near_node(x, y) {
            self.index = index;
            if right {
                self.delete()
            } else {
                self.drag = Some((px - x, py - y))
            }
        } else if !right {
            if self.line().len() >= 12 {
                self.message = "每路最多 12 个节点。";
                return;
            }
            let Ok(index) = self.line().binary_search_by_key(&p.temp, |n| n.temp) else {
                let index = self.line().partition_point(|n| n.temp < p.temp);
                self.draft.curves.line_mut(self.lane).insert(index, p);
                self.index = index;
                self.set_point(p);
                self.drag = Some((0, 0));
                return;
            };
            self.index = index;
            self.message = "已选中同温度节点，请拖动调节。";
        }
    }
    fn motion(&mut self, x: i32, y: i32) {
        if let Some((dx, dy)) = self.drag {
            self.set_point(node_at(x + dx, y + dy));
        }
    }
    pub fn end_drag(&mut self) {
        self.drag = None;
    }
    pub fn dragging(&self) -> bool {
        self.drag.is_some()
    }
}

impl App {
    pub(super) fn fan_session_label(&self, id: usize) -> &'static str {
        let c = &self.curve;
        match id {
            FAN_LOGIN => match c.login {
                FanLogin::On => "登录接管 · 开",
                FanLogin::Changed => "确认登录曲线",
                _ => "登录接管 · 关",
            },
            FAN_DIRECT if c.pending() || (c.attempt() > 0 && !c.stopping()) => "取消本次接管",
            FAN_DIRECT if c.stopping() => "正在恢复…",
            FAN_DIRECT if c.open() => "停止并恢复",
            FAN_DIRECT if !self.admin && !c.sandbox => "切换到管理员",
            FAN_DIRECT => "开始调速",
            RESPONSE_CUSTOM if c.response_open => "收起",
            RESPONSE_CUSTOM => "自定义",
            CURVE_SAVE if c.open() => "保存并应用",
            CURVE_SAVE => "保存曲线",
            _ => "",
        }
    }
}
pub(super) fn curve_command(hwnd: HWND, id: usize) {
    if !with_app(|a| {
        a.enabled(id)
            && (id == FAN_DIRECT && (a.curve.open() || a.curve.pending())
                || BUTTONS.iter().any(|b| b.id == id && b.visible(a.panel)))
    }) {
        return;
    }
    match id {
        FAN_LOGIN | FAN_DIRECT | CURVE_SAVE => login::command(hwnd, id),
        _ => change_app(|a| a.curve.action(id)),
    }
    if matches!(id, TEMP_MINUS..=DUTY_PLUS | CURVE_DELETE) {
        refresh_edit(hwnd);
    } else {
        refresh(hwnd);
    }
}

// A node edit cannot change sources, button titles or unrelated pages.
pub(super) fn refresh_edit(hwnd: HWND) {
    unsafe {
        let dpi = scale(hwnd);
        let edit = RECT {
            left: px(dpi, 32),
            top: px(dpi, 238),
            right: px(dpi, 928),
            bottom: px(dpi, 684),
        };
        InvalidateRect(hwnd, &edit, 0);
        for id in [
            TEMP_MINUS,
            TEMP_PLUS,
            DUTY_MINUS,
            DUTY_PLUS,
            CURVE_DELETE,
            CURVE_RESET,
            CURVE_SAVE,
        ] {
            let button = GetDlgItem(hwnd, id as i32);
            let enabled = with_app(|a| a.enabled(id));
            if (IsWindowEnabled(button) != 0) != enabled {
                EnableWindow(button, enabled as i32);
                InvalidateRect(button, null(), 0);
            }
        }
    }
}
pub(super) fn refresh_live(hwnd: HWND) {
    let panel = with_app(|a| a.panel);
    if !panel.full_width() {
        return;
    }
    for b in BUTTONS
        .iter()
        .filter(|b| b.id > CURVES_TAB && b.visible(panel))
    {
        let enabled = with_app(|a| a.enabled(b.id));
        unsafe {
            let btn = GetDlgItem(hwnd, b.id as i32);
            if (IsWindowEnabled(btn) != 0) != enabled {
                EnableWindow(btn, enabled as i32);
            }
            if matches!(
                b.id,
                FAN_FIRST..=FAN_LAST | FAN_DIRECT | FAN_LOGIN | CURVE_FIXED | CURVE_SAVE
            ) {
                InvalidateRect(btn, null(), 0);
            }
        }
    }
}
pub(super) fn down(hwnd: HWND, x: i32, y: i32, msg: u32) -> bool {
    if !in_plot(x, y) {
        return false;
    }
    change_app(|a| a.curve.press(x, y, msg == WM_RBUTTONDOWN));
    unsafe {
        SetFocus(hwnd);
        if with_app(|a| a.curve.dragging()) {
            SetCapture(hwnd);
        }
    }
    refresh_edit(hwnd);
    true
}
pub(super) fn drag(hwnd: HWND, x: i32, y: i32, finish: bool) {
    let changed = change_app(|a| {
        let previous = a.curve.point();
        a.curve.motion(x, y);
        if finish {
            a.curve.end_drag();
        }
        a.curve.point() != previous
    });
    unsafe {
        if finish {
            ReleaseCapture();
            refresh_edit(hwnd);
        } else if changed {
            let dpi = scale(hwnd);
            let area = RECT {
                left: px(dpi, 32),
                top: px(dpi, 238),
                right: px(dpi, 668),
                bottom: px(dpi, 658),
            };
            InvalidateRect(hwnd, &area, 0);
        }
    }
}
pub(super) fn key(hwnd: HWND, vk: u16) -> bool {
    if unsafe { GetFocus() } != hwnd || with_app(|a| a.curve.dragging()) {
        return false;
    }
    let id = match vk {
        VK_DELETE => CURVE_DELETE,
        VK_LEFT => TEMP_MINUS,
        VK_RIGHT => TEMP_PLUS,
        VK_UP => DUTY_PLUS,
        VK_DOWN => DUTY_MINUS,
        _ => return false,
    };
    curve_command(hwnd, id);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn graph_changes_only_one_draft_and_constrains_neighbors() {
        let mut c = Editor::new(true);
        c.select(2);
        let (x, y) = position(Node { temp: 49, duty: 52 });
        c.press(x, y, false);
        c.motion(2000, 0);
        c.end_drag();
        assert_eq!(c.line()[c.index], Node { temp: 54, duty: 60 });
        assert!(c.dirty());
        assert_eq!(c.draft.curves.lines()[1], c.saved.curves.lines()[1]);
        c.draft.curves.validate().unwrap();
        c.delete();
        assert!(!c.dirty());
    }
    #[test]
    fn floor_fixed_and_undo_respect_individual_fan() {
        let mut c = Editor::new(true);
        c.select(3);
        c.action(CURVE_FIXED);
        c.press(X1, Y1, false);
        c.end_drag();
        assert_eq!(c.fixed(), Some(40));
        c.action(MIN_PLUS);
        assert_eq!(c.fixed(), Some(41));
        c.action(CURVE_GPU);
        assert_eq!(c.fixed(), None);
        assert_eq!(c.source(), FanInput::Gpu);
        c.action(CURVE_RESET);
        assert!(!c.dirty());
    }
    #[test]
    fn response_editor_preserves_other_lanes_and_undo() {
        let mut c = Editor::new(true);
        assert!(c.selected(RESPONSE_FIRST + 2));
        c.select(2);
        assert!(c.selected(RESPONSE_LAST));
        c.action(RESPONSE_FIRST);
        c.action(RESPONSE_CUSTOM);
        assert!(!c.visible(MIN_PLUS) && c.visible(RESPONSE_MINUS));
        for id in RESPONSE_MINUS..=RESPONSE_END {
            for _ in 0..105 {
                c.action(id);
            }
            assert!(c.response().valid());
            assert_eq!(c.adjusted(id), c.response());
        }
        c.action(RESPONSE_CUSTOM);
        assert!(c.selected(RESPONSE_CUSTOM) && !c.response_open);
        let mut expected = c.saved.clone();
        expected.curves.response[2] = c.response();
        assert!(expected == c.draft && c.dirty());
        c.action(RESPONSE_CUSTOM);
        c.action(CURVE_FIXED);
        assert!(!c.response_open && !c.selected(RESPONSE_CUSTOM));
        c.action(RESPONSE_FIRST);
        c.action(RESPONSE_CUSTOM);
        assert!(!c.response_open && expected.curves == c.draft.curves);
        c.action(CURVE_RESET);
        assert!(c.selected(RESPONSE_LAST) && !c.dirty());
    }
    #[test]
    fn wide_graph_uses_the_same_limits_for_drag_buttons_and_arrows() {
        let mut c = Editor::new(true);
        c.action(RESPONSE_CUSTOM);
        let old = c.point();
        let (x, y) = position(old);
        c.press(x + 12, y, false);
        assert!(c.dragging() && !c.dirty());
        c.motion(x + 12, y);
        c.end_drag();
        assert_eq!(c.point(), old);
        c.action(TEMP_PLUS);
        c.action(DUTY_PLUS);
        assert_eq!(
            c.point(),
            Node {
                temp: old.temp + 1,
                duty: old.duty + 1
            }
        );
        for _ in 0..100 {
            c.action(TEMP_PLUS);
            c.action(DUTY_PLUS);
        }
        assert_eq!(c.point().temp + 1, c.line()[1].temp);
        assert_eq!(c.point().duty, c.line()[1].duty);
        assert!(c.response_open);
        c.action(CURVE_FIXED);
        let fixed = c.point();
        c.action(TEMP_MINUS);
        assert_eq!(c.point(), fixed);
        for _ in 0..101 {
            c.action(DUTY_MINUS);
        }
        assert_eq!(c.fixed(), Some(c.minimum()));
    }
    #[test]
    fn graph_roundtrips_every_editable_value() {
        for temp in 20..=100 {
            for duty in 1..=100 {
                let point = Node { temp, duty };
                let (x, y) = position(point);
                assert_eq!(node_at(x, y), point);
            }
        }
    }
}
