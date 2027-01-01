//! Windows UI. The UI thread owns controls and menus. All device and pipe I/O
//! takes place on a separate worker, including when the window is in the tray.
mod curve_ui;
use curve_ui::*;
mod instance;
mod name_tips;
mod names;
use names::{
    NAME_COMPONENTS, NAME_DISKS, NAME_FANS, NAME_FIRST, NAME_LAST, NAME_NEXT, NAME_PREV, NameList,
    OPEN_NAMES, RENAME_FAN, RESET_NAMES,
};
#[cfg(test)]
mod navigation_tests;
mod paint;
mod rename;
mod sensor_ui;
use sensor_ui::*;
mod setup;
mod tray;
mod twin;
mod update_download;
mod upgrade;
use paint::inspector::{self, Action};

use ch270::{
    model::{
        CpuField, DiskKey, FanSlot, Hardware, Mode, NameKey, Page, Point, PsuField, Quality,
        Settings, SideSize, Source, Target, Unit,
    },
    runner::{Output, Status, Worker},
    startup::{self, Login},
    win::{elevated, instance_lock, wide},
};
use std::{
    cell::RefCell,
    env, io,
    ptr::{null, null_mut},
    sync::Arc,
};
use windows_sys::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::{
            LibraryLoader::GetModuleHandleW,
            RemoteDesktop::{
                NOTIFY_FOR_THIS_SESSION, WTSRegisterSessionNotification,
                WTSUnRegisterSessionNotification,
            },
        },
        UI::{
            Controls::{DRAWITEMSTRUCT, ODT_BUTTON, WM_MOUSELEAVE},
            HiDpi::*,
            Input::KeyboardAndMouse::*,
            WindowsAndMessaging::*,
        },
    },
    core::{PCWSTR, w},
};

const CLASS: PCWSTR = w!("Ch270Rust.MainWindow");
const PREVIEW_CLASS: PCWSTR = w!("Ch270Rust.PreviewWindow");
const TITLE: &str = concat!("CH270 DIGITAL · 数显底座  v", env!("CARGO_PKG_VERSION"));
const PREVIEW_TITLE: &str = concat!(
    "CH270 DIGITAL · UI TEST  v",
    env!("CARGO_PKG_VERSION"),
    " · 关闭后不保存"
);
const WIDTH: i32 = twin::WIDTH;
const ACCENT: u32 = 0x00c9a7;
const HEIGHT: i32 = twin::TOP + twin::HEIGHT + 52;
const PANEL: RECT = RECT {
    left: 472,
    top: twin::TOP + 12,
    right: 936,
    bottom: HEIGHT - 12,
};
const VIEW_MENU: RECT = RECT {
    left: 590,
    top: twin::TOP + 12,
    right: 936,
    bottom: 340,
};
const STYLE: u32 = WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN;
const TRAY: u32 = WM_APP + 1;
const OPEN: u32 = WM_APP + 2;
const ANIMATION: usize = 3;
const FAN_HOVER: usize = 4;
const RELEASE_DEVICE: usize = 5;
const DEVICE_GRACE_MS: u32 = 5_000;
const CHECK_UPDATE: usize = 3001;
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
const SETUP: usize = 118;
const LABELS: usize = 119;
const EXPLODE: usize = 120;
const RESET: usize = 121;
const TOP_VIEW: usize = 122;
const LEFT_VIEW: usize = 123;
const OPEN_BASE: usize = 124;
const CLOSE_PANEL: usize = 125;
const DONE: usize = 126;
const OPEN_CHASSIS: usize = 127;
const SPIN: usize = 128;
const THERMAL: usize = 129;
const HEADER_FIRST: usize = 130;
const HEADER_LAST: usize = 135;
const EDIT_LAYOUT: usize = 137;
const SIDE_120: usize = 139;
const SIDE_140: usize = 140;
const SLOT_FIRST: usize = 141;
const SLOT_LAST: usize = 146;
const INSTALL: usize = 147;
const BLADE_NORMAL: usize = 148;
const BLADE_REVERSE: usize = 149;
const MOUNT_NORMAL: usize = 150;
const MOUNT_FLIPPED: usize = 151;

const OPEN_VIEW: usize = 155;
const OPEN_GENERAL: usize = 156;
const QUALITY_ECO: usize = 206;
const QUALITY_BALANCED: usize = 207;
const QUALITY_HIGH: usize = 208;
const OPEN_DETAIL: usize = 209;
const ALL_FLOWS: usize = 210;
const HOME_AIRFLOW: usize = 212;
const QUALITIES: [Quality; 3] = [Quality::Eco, Quality::Balanced, Quality::High];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Panel {
    Closed,
    View,
    Base,
    Fans,
    FanControl,
    History,
    General,
    Sources,
    Points,
    Names,
}

impl Panel {
    fn settings(self) -> bool {
        matches!(
            self,
            Self::General | Self::Sources | Self::Points | Self::Names
        )
    }
    fn chassis(self) -> bool {
        matches!(self, Self::Fans | Self::FanControl | Self::History)
    }

    // The view menu floats over the current camera, including an inspector.
    // Only a side sheet needs a separate camera.
    fn sheet(self) -> bool {
        !matches!(self, Self::Closed | Self::View)
    }

    fn full_width(self) -> bool {
        matches!(self, Self::FanControl | Self::History)
    }
    fn contains(self, x: i32, y: i32) -> bool {
        if self.full_width() {
            return (0..WIDTH).contains(&x) && (0..HEIGHT).contains(&y);
        }
        let rect = if self == Self::View { VIEW_MENU } else { PANEL };
        (rect.left..rect.right).contains(&x) && (rect.top..rect.bottom).contains(&y)
    }

    fn toggle(self, target: Self) -> Self {
        if self == target { Self::Closed } else { target }
    }

    fn shortcut(self, key: u16, ctrl: bool) -> Option<Self> {
        Some(self.toggle(match key {
            VK_F2 => Self::Base,
            VK_F3 => Self::Fans,
            VK_F5 => Self::Points,
            VK_F6 => Self::Names,
            VK_F7 => Self::FanControl,
            VK_OEM_COMMA if ctrl => Self::General,
            _ => return None,
        }))
    }

    fn hardware_target(self, hardware: Hardware, view: &twin::View) -> twin::Target {
        use ch270::chassis::Drive;
        use twin::{Part, Target};
        if matches!(self, Self::Sources | Self::Points) {
            return match hardware {
                Hardware::Fans => Target::Fan(view.active_fan.unwrap_or(Drive::Cpu)),
                Hardware::Cpu => Target::Part(Part::Cpu),
                Hardware::Gpu => Target::Part(Part::Gpu),
                Hardware::Board => Target::Part(Part::Board),
                Hardware::Memory => Target::Part(Part::Memory),
                Hardware::Storage => Target::Part(Part::Storage),
            };
        }
        // From a panel go straight back to the current inspection. Only
        // cycle devices when an inspection is already in the foreground.
        if self != Self::Closed {
            if let Some(drive) = view.active_fan {
                return Target::Fan(drive);
            }
            if view.details() {
                return Target::Part(view.selected);
            }
        }
        let next = twin::DETAILS
            .iter()
            .position(|&p| p == view.selected)
            .map_or(Part::Gpu, |i| twin::DETAILS[(i + 1) % twin::DETAILS.len()]);
        Target::Part(next)
    }
}

// Only the top-level section buttons resume a tab. Function keys and the
// tray menu continue to open their named destinations. Never write this to
// settings: every new session starts on General and the fan overview.
struct SectionTabs {
    chassis: Panel,
    settings: Panel,
}

impl Default for SectionTabs {
    fn default() -> Self {
        Self {
            chassis: Panel::Fans,
            settings: Panel::General,
        }
    }
}

impl SectionTabs {
    fn remember(&mut self, panel: Panel) {
        if panel.chassis() {
            // History is a detail of whichever fan page opened it.
            if panel != Panel::History {
                self.chassis = panel;
            }
        } else if panel.settings() {
            self.settings = panel;
        }
    }

    fn navigate(&self, current: Panel, id: usize) -> Option<Panel> {
        Some(match id {
            OPEN_VIEW => current.toggle(Panel::View),
            OPEN_CHASSIS if current.chassis() => Panel::Closed,
            OPEN_CHASSIS => self.chassis,
            EDIT_LAYOUT => Panel::Fans,
            CURVES_TAB | CURVE_BACK => Panel::FanControl,
            FAN_HISTORY => Panel::History,
            OPEN_GENERAL if current.settings() => Panel::Closed,
            OPEN_GENERAL => self.settings,
            GENERAL_TAB => Panel::General,
            OPEN_NAMES => Panel::Names,
            SOURCES_TAB => Panel::Sources,
            POINTS_TAB => Panel::Points,
            OPEN_BASE => Panel::Base,
            CLOSE_PANEL | DONE => Panel::Closed,
            _ => return None,
        })
    }
}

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
impl Button {
    fn visible(self, panel: Panel) -> bool {
        match self.id {
            OPEN_VIEW | OPEN_CHASSIS | OPEN_GENERAL => true,
            TOP_VIEW
            | LEFT_VIEW
            | LABELS
            | EXPLODE
            | RESET
            | HOME_AIRFLOW
            | QUALITY_ECO..=QUALITY_HIGH => panel == Panel::View,
            OPEN_BASE => !panel.sheet(),
            OPEN_DETAIL => matches!(panel, Panel::Fans | Panel::Sources | Panel::Points),
            CLOSE_PANEL => panel.sheet(),
            DONE => panel.sheet() && !panel.full_width(),
            POWER..=CLOCK_OR_POWER => panel == Panel::Base,
            AUTO..=SETUP => panel == Panel::General,
            NAME_COMPONENTS..=RESET_NAMES => panel == Panel::Names,
            GENERAL_TAB..=POINTS_TAB | OPEN_NAMES => panel.settings(),
            GROUP_FIRST..=ROUTE_LAST => panel == Panel::Sources,
            FILTER_FIRST..=CLEAR_BINDINGS => panel == Panel::Points,
            EDIT_LAYOUT | CURVES_TAB => panel.chassis(),
            FAN_FIRST..=FAN_HISTORY | RESPONSE_FIRST..=DUTY_PLUS | FAN_LOGIN..=RESPONSE_END => {
                panel == Panel::FanControl
            }
            CURVE_BACK..=CURVE_NEXT => panel == Panel::History,
            RENAME_FAN
            | ALL_FLOWS
            | SPIN
            | THERMAL
            | HEADER_FIRST..=HEADER_LAST
            | SIDE_120..=MOUNT_FLIPPED => panel == Panel::Fans,
            _ => false,
        }
    }
}

const BUTTONS: &[Button] = &[
    button(OPEN_VIEW, "视图", 596, 15, 108, 38),
    button(TOP_VIEW, "俯视", 606, 96, 91, 36),
    button(LEFT_VIEW, "左视", 705, 96, 91, 36),
    button(RESET, "重置视角", 804, 96, 116, 36),
    button(LABELS, "硬件标注", 606, 153, 148, 38),
    button(EXPLODE, "拆解视图", 772, 153, 148, 38),
    button(QUALITY_ECO, "低功耗", 670, 212, 78, 36),
    button(QUALITY_BALANCED, "均衡", 756, 212, 78, 36),
    button(QUALITY_HIGH, "精细", 842, 212, 78, 36),
    button(HOME_AIRFLOW, "主界面气流", 606, 291, 314, 38),
    button(OPEN_CHASSIS, "机箱", 712, 15, 106, 38),
    button(OPEN_GENERAL, "设置", 826, 15, 106, 38),
    button(OPEN_BASE, "底座显示", 762, HEIGHT - 44, 170, 36),
    button(OPEN_DETAIL, "查看所选详情", 268, HEIGHT - 44, 170, 36),
    button(CLOSE_PANEL, "关闭面板", 876, 96, 32, 32),
    button(POWER, "数显开关", 803, 95, 52, 34),
    button(CPU, "CPU", 500, 325, 130, 40),
    button(GPU, "GPU", 639, 325, 130, 40),
    button(PSU, "PSU", 778, 325, 130, 40),
    button(C, "摄氏度  °C", 500, 411, 200, 40),
    button(F, "华氏度  °F", 708, 411, 200, 40),
    button(RPM, "转速  RPM", 500, 497, 200, 40),
    button(CLOCK_OR_POWER, "频率  MHz", 708, 497, 200, 40),
    button(FAN, "选择风扇接口", 500, 583, 408, 40),
    button(GENERAL_TAB, "常规", 500, 92, 60, 44),
    button(SOURCES_TAB, "硬件来源", 564, 92, 96, 44),
    button(POINTS_TAB, "测点管理", 664, 92, 96, 44),
    button(OPEN_NAMES, "硬件名称", 764, 92, 96, 44),
    button(GROUP_FIRST, "CPU 来源", 500, 182, 408, 42),
    button(161, "GPU 来源", 500, 230, 408, 42),
    button(162, "主板来源", 500, 278, 408, 42),
    button(163, "内存来源", 500, 326, 408, 42),
    button(164, "硬盘来源", 500, 374, 408, 42),
    button(GROUP_LAST, "风扇来源", 500, 422, 408, 42),
    button(ROUTE_FIRST, "跟随全局", 500, 511, 130, 36),
    button(167, "自动", 639, 511, 130, 36),
    button(168, "PawnIO", 778, 511, 130, 36),
    button(169, "HWiNFO", 500, 555, 130, 36),
    button(170, "DeepCool", 639, 555, 130, 36),
    button(ROUTE_LAST, "NVML", 778, 555, 130, 36),
    button(FILTER_FIRST, "CPU", 500, 154, 63, 34),
    button(173, "GPU", 569, 154, 63, 34),
    button(174, "主板", 638, 154, 63, 34),
    button(175, "内存", 707, 154, 63, 34),
    button(176, "硬盘", 776, 154, 63, 34),
    button(FILTER_LAST, "风扇", 845, 154, 63, 34),
    button(POINT_FIRST, "测点 1", 500, 230, 408, 38),
    button(179, "测点 2", 500, 272, 408, 38),
    button(180, "测点 3", 500, 314, 408, 38),
    button(181, "测点 4", 500, 356, 408, 38),
    button(182, "测点 5", 500, 398, 408, 38),
    button(183, "测点 6", 500, 440, 408, 38),
    button(POINT_LAST, "测点 7", 500, 482, 408, 38),
    button(PREV_POINTS, "上一页", 500, 530, 82, 32),
    button(NEXT_POINTS, "下一页", 826, 530, 82, 32),
    button(RENAME, "设置别名", 500, 624, 123, 36),
    button(BIND, "绑定到…", 632, 624, 123, 36),
    button(CLEAR_BINDINGS, "解除绑定…", 764, 624, 144, 36),
    button(SOURCE_AUTO, "自动", 500, 191, 76, 36),
    button(SOURCE_PAWN, "PawnIO", 584, 191, 98, 36),
    button(SOURCE_HWINFO, "HWiNFO", 690, 191, 102, 36),
    button(SOURCE_DEEPCOOL, "DeepCool", 800, 191, 108, 36),
    button(SETUP, "安装选项", 500, 351, 116, 36),
    button(ADMIN, "以管理员身份重启", 738, 351, 170, 36),
    button(AUTO, "登录时自动启动", 500, 447, 179, 36),
    button(QUIT, "退出程序", 500, 683, 100, 38),
    button(NAME_COMPONENTS, "核心硬件", 500, 150, 130, 36),
    button(NAME_FANS, "风扇", 639, 150, 130, 36),
    button(NAME_DISKS, "硬盘", 778, 150, 130, 36),
    button(NAME_FIRST, "硬件 1", 500, 202, 408, 49),
    button(196, "硬件 2", 500, 256, 408, 49),
    button(197, "硬件 3", 500, 310, 408, 49),
    button(198, "硬件 4", 500, 364, 408, 49),
    button(199, "硬件 5", 500, 418, 408, 49),
    button(200, "硬件 6", 500, 472, 408, 49),
    button(NAME_LAST, "硬件 7", 500, 526, 408, 49),
    button(NAME_PREV, "上一页", 500, 585, 82, 32),
    button(NAME_NEXT, "下一页", 826, 585, 82, 32),
    button(RESET_NAMES, "恢复全部默认", 500, 683, 130, 38),
    button(EDIT_LAYOUT, "风扇与温度", 500, 92, 132, 44),
    button(CURVES_TAB, "风扇调控", 636, 92, 126, 44),
    button(FAN_FIRST, "CPU_FAN", 32, 156, 215, 68),
    button(215, "SYS_FAN1", 259, 156, 215, 68),
    button(216, "SYS_FAN2", 486, 156, 215, 68),
    button(FAN_LAST, "SYS_FAN4", 713, 156, 215, 68),
    button(TEMP_MINUS, "−", 131, 612, 32, 32),
    button(TEMP_PLUS, "+", 236, 612, 32, 32),
    button(DUTY_MINUS, "−", 370, 612, 32, 32),
    button(DUTY_PLUS, "+", 475, 612, 32, 32),
    button(CURVE_DELETE, "删除节点", 536, 612, 104, 32),
    button(CURVE_CPU, "CPU", 702, 280, 100, 35),
    button(CURVE_GPU, "GPU", 810, 280, 100, 35),
    button(CURVE_MIX, "两者取高", 702, 323, 100, 35),
    button(CURVE_FIXED, "固定输出", 810, 323, 100, 35),
    button(MIN_MINUS, "−", 782, 378, 32, 32),
    button(MIN_PLUS, "+", 878, 378, 32, 32),
    button(RESPONSE_FIRST, "即时", 702, 469, 100, 35),
    button(232, "灵敏", 810, 469, 100, 35),
    button(233, "均衡", 702, 512, 100, 35),
    button(RESPONSE_LAST, "静音", 810, 512, 100, 35),
    button(RESPONSE_MINUS, "−", 782, 287, 32, 32),
    button(243, "+", 878, 287, 32, 32),
    button(244, "−", 782, 332, 32, 32),
    button(245, "+", 878, 332, 32, 32),
    button(246, "−", 782, 377, 32, 32),
    button(247, "+", 878, 377, 32, 32),
    button(248, "−", 782, 422, 32, 32),
    button(249, "+", 878, 422, 32, 32),
    button(250, "−", 782, 467, 32, 32),
    button(251, "+", 878, 467, 32, 32),
    button(252, "−", 782, 512, 32, 32),
    button(RESPONSE_END, "+", 878, 512, 32, 32),
    button(RESPONSE_CUSTOM, "自定义", 702, 600, 208, 38),
    button(FAN_DIRECT, "开始调速", 32, 695, 144, 39),
    button(FAN_LOGIN, "登录接管", 188, 695, 152, 39),
    button(FAN_HISTORY, "温度趋势", 352, 695, 112, 39),
    button(CURVE_RESET, "撤销", 672, 695, 100, 39),
    button(CURVE_SAVE, "保存曲线", 784, 695, 144, 39),
    button(CURVE_BACK, "返回调控", 32, 695, 144, 39),
    button(CURVE_PREV, "上页", 716, 695, 100, 39),
    button(CURVE_NEXT, "下页", 828, 695, 100, 39),
    button(THERMAL, "温度着色", 500, 143, 196, 38),
    button(SPIN, "风扇动画", 712, 143, 196, 38),
    button(SIDE_120, "3 × 120 mm", 600, 307, 150, 35),
    button(SIDE_140, "2 × 140 mm", 758, 307, 150, 35),
    button(SLOT_FIRST, "顶部左", 500, 371, 148, 32),
    button(HEADER_FIRST, "顶部左侧风扇接口", 652, 371, 256, 32),
    button(142, "顶部右", 500, 406, 148, 32),
    button(131, "顶部右侧风扇接口", 652, 406, 256, 32),
    button(143, "侧面上", 500, 441, 148, 32),
    button(132, "侧面上方风扇接口", 652, 441, 256, 32),
    button(144, "侧面中", 500, 476, 148, 32),
    button(133, "侧面中间风扇接口", 652, 476, 256, 32),
    button(145, "侧面下", 500, 511, 148, 32),
    button(134, "侧面下方风扇接口", 652, 511, 256, 32),
    button(SLOT_LAST, "底部", 500, 546, 148, 32),
    button(HEADER_LAST, "底部风扇接口", 652, 546, 256, 32),
    button(RENAME_FAN, "改名", 724, 592, 64, 35),
    button(INSTALL, "添加风扇", 796, 592, 112, 35),
    button(BLADE_NORMAL, "正叶", 500, 634, 72, 35),
    button(BLADE_REVERSE, "反叶", 576, 634, 72, 35),
    button(MOUNT_NORMAL, "正装 · 正面朝内", 664, 634, 120, 35),
    button(MOUNT_FLIPPED, "反装 · 正面朝外", 788, 634, 120, 35),
    button(ALL_FLOWS, "全部风向", 500, 683, 130, 38),
    button(DONE, "完成", 830, 683, 78, 38),
];

struct App {
    view: twin::View,
    surface: RefCell<Option<paint::Surface>>,
    disk_index: usize,
    last_disk: Option<DiskKey>,
    panel: Panel,
    tabs: SectionTabs,
    points: Selection,
    names: NameList,
    curve: Editor,
    fan_slot: FanSlot,
    all_flows: bool,
    flow_motion: paint::FlowMotion,
    settings: Settings,
    status: Arc<Status>,
    worker: Worker,
    background: bool,
    startup: startup::State,
    preview: bool,
    admin: bool,
    taskbar: u32,
    tray_ok: bool,
    last_tip: String,
}

impl App {
    fn overlay_target(&self, x: i32, y: i32) -> Option<twin::Target> {
        if self.panel == Panel::Closed || self.panel.contains(x, y + twin::TOP) || !on_model(x, y) {
            return None;
        }
        let menu = (self.panel == Panel::View).then_some(VIEW_MENU.bottom);
        self.view.overlay_target(x, y, menu)
    }

    fn select_fan(&mut self, slot: FanSlot) {
        self.fan_slot = slot;
        if self.all_flows {
            self.view.keep_editor_angle();
        } else {
            self.view.reset_editor_angle();
        }
    }

    fn layout_pick(&self, x: i32, y: i32) -> Option<FanSlot> {
        self.view
            .editor_flow_at(x, y, self.all_flows)
            .or_else(|| self.view.editor_slot_at(x, y))
    }

    // The overview still accepts direct hardware clicks. A fan or its
    // airflow marker always takes precedence, and a drag only orbits.
    fn layout_part(&self, x: i32, y: i32) -> Option<twin::Part> {
        use twin::Part;
        if self.view.animating() {
            return None;
        }
        match self.view.pick(x, y) {
            p @ (Part::Memory
            | Part::Board
            | Part::Storage
            | Part::Cpu
            | Part::Gpu
            | Part::Psu
            | Part::Display) => Some(p),
            _ => None,
        }
    }

    fn enabled(&self, id: usize) -> bool {
        let d = &self.settings.dynamics;
        match id {
            HEADER_FIRST..=HEADER_LAST => {
                let slot = FanSlot::ORDER[id - HEADER_FIRST];
                d.fans.installed(slot)
                    && (!self.status.snapshot.fans.is_empty() || d.header(slot).is_some())
            }
            SLOT_FIRST..=SLOT_LAST => d.fans.fits(FanSlot::ORDER[id - SLOT_FIRST]),
            INSTALL => d.fans.fits(self.fan_slot),
            BLADE_NORMAL..=MOUNT_FLIPPED => d.fans.installed(self.fan_slot),
            FAN => self.settings.page() == Page::CpuFan && !self.status.snapshot.fans.is_empty(),
            RPM | CLOCK_OR_POWER => self.settings.mode != Mode::Gpu,
            GROUP_FIRST..=CLEAR_BINDINGS => self.sensor_enabled(id),
            NAME_FIRST..=RESET_NAMES => self.names.enabled(id, &self.settings),
            RENAME_FAN => d.fans.installed(self.fan_slot),
            OPEN_DETAIL => self.panel != Panel::Fans || d.fans.installed(self.fan_slot),
            FAN_FIRST..=RESPONSE_END => self.curve.enabled(id, self),
            AUTO => !self.preview,
            ADMIN => !self.preview && !self.admin,
            _ => true,
        }
    }
    fn selected(&self, id: usize) -> bool {
        let s = &self.settings;
        let layout = &s.dynamics.fans;
        let spec = layout.positions[self.fan_slot as usize];
        let installed = layout.installed(self.fan_slot);
        match id {
            OPEN_VIEW => self.panel == Panel::View,
            OPEN_CHASSIS => self.panel.chassis(),
            OPEN_GENERAL => self.panel.settings(),
            GENERAL_TAB => self.panel == Panel::General,
            SOURCES_TAB => self.panel == Panel::Sources,
            POINTS_TAB => self.panel == Panel::Points,
            OPEN_NAMES => self.panel == Panel::Names,
            GROUP_FIRST..=CLEAR_BINDINGS => self.sensor_selected(id),
            NAME_COMPONENTS..=NAME_DISKS => self.names.selected(id),
            EDIT_LAYOUT => self.panel == Panel::Fans,
            CURVES_TAB => matches!(self.panel, Panel::FanControl | Panel::History),
            FAN_FIRST..=RESPONSE_END => self.curve.selected(id),
            ALL_FLOWS => self.all_flows,
            HOME_AIRFLOW => s.dynamics.airflow,
            SIDE_120 => layout.side == SideSize::Mm120,
            SIDE_140 => layout.side == SideSize::Mm140,
            SLOT_FIRST..=SLOT_LAST => FanSlot::ORDER[id - SLOT_FIRST] == self.fan_slot,
            HEADER_FIRST..=HEADER_LAST => FanSlot::ORDER[id - HEADER_FIRST] == self.fan_slot,
            BLADE_NORMAL => installed && !spec.reverse_blade,
            BLADE_REVERSE => installed && spec.reverse_blade,
            MOUNT_NORMAL => installed && !spec.flipped,
            MOUNT_FLIPPED => installed && spec.flipped,
            TOP_VIEW => self.view.angle() == twin::Angle::Top,
            LEFT_VIEW => self.view.angle() == twin::Angle::Left,
            LABELS => self.view.labels_visible(),
            EXPLODE => self.view.exploded(),
            QUALITY_ECO..=QUALITY_HIGH => s.quality == QUALITIES[id - QUALITY_ECO],
            POWER => s.enabled,
            SPIN => s.dynamics.spin,
            THERMAL => s.dynamics.thermal,
            AUTO => self.startup.enabled(),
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
        let spec = &mut s.dynamics.fans.positions[self.fan_slot as usize];
        match id {
            SLOT_FIRST..=SLOT_LAST => {
                self.select_fan(FanSlot::ORDER[id - SLOT_FIRST]);
                return Ok(());
            }
            SIDE_120 => s.dynamics.fans.side = SideSize::Mm120,
            SIDE_140 => s.dynamics.fans.side = SideSize::Mm140,
            INSTALL => spec.installed = !spec.installed,
            BLADE_NORMAL | BLADE_REVERSE => spec.reverse_blade = id == BLADE_REVERSE,
            MOUNT_NORMAL | MOUNT_FLIPPED => spec.flipped = id == MOUNT_FLIPPED,
            SPIN => s.dynamics.spin = !s.dynamics.spin,
            THERMAL => s.dynamics.thermal = !s.dynamics.thermal,
            HOME_AIRFLOW => s.dynamics.airflow = !s.dynamics.airflow,
            QUALITY_ECO..=QUALITY_HIGH => s.quality = QUALITIES[id - QUALITY_ECO],
            HEADER_FIRST..=HEADER_LAST => {
                if let Some(name) = fan {
                    let slot = FanSlot::ORDER[id - HEADER_FIRST];
                    s.dynamics
                        .set_header(slot, (!name.is_empty()).then_some(name));
                }
            }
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
            _ => return Ok(()),
        }
        self.apply_settings(s)?;
        if !self.settings.dynamics.fans.fits(self.fan_slot) {
            self.fan_slot = FanSlot::SideUpper;
        }
        Ok(())
    }

    fn follow_disk(&mut self) {
        if self.view.selected == twin::Part::Storage
            && let Some(key) = self.status.snapshot.disk_key(self.disk_index)
            && let Some(slot) = self.settings.dynamics.slot_for(key)
            && self.view.board_rear() != (slot == 3)
        {
            self.view.flip_board();
        }
    }

    fn apply_settings(&mut self, s: Settings) -> io::Result<()> {
        if s != self.settings {
            if !self.preview {
                s.save()?;
            }
            // A scene-only preference must not trigger an extra device write.
            if self.settings.quality == s.quality
                && self.settings.dynamics == s.dynamics
                && self.settings.sensors.aliases == s.sensors.aliases
                && self.settings.names == s.names
                && self.settings.curves == s.curves
            {
                if self.settings.source != s.source || self.settings.sensors != s.sensors {
                    self.status = Arc::default();
                } else {
                    let page = Page::select(&s, &self.status.snapshot);
                    if page != self.status.page {
                        Arc::make_mut(&mut self.status).page = page;
                    }
                }
                self.worker.update(&s);
            }
            self.settings = s;
        }
        Ok(())
    }

    fn display_hint(&self) -> (&'static str, String) {
        let (level, parts) = self.display_hint_parts();
        (level, parts.concat())
    }

    // The tray can compare borrowed pieces with its last tip without building
    // a new string twice a second. Painting uses the very same message.
    fn display_hint_parts(&self) -> (&'static str, [&str; 3]) {
        match &self.status.output {
            Output::Starting => ("wait", ["正在连接底座和传感器…", "", ""]),
            Output::Unavailable(e) => ("warn", [e, "，正在重试", ""]),
            _ if self.status.sensor_issue.is_some()
                && self.settings.enabled
                && self.settings.mode != Mode::Psu =>
            {
                let issue = self.status.sensor_issue.as_deref().unwrap();
                if issue.contains("管理员") && self.enabled(ADMIN) {
                    ("warn", [issue, "，请在“设置”中以管理员身份重启", ""])
                } else if issue.contains("管理员") {
                    ("warn", [issue, "", ""])
                } else {
                    ("warn", [issue, "，正在重试", ""])
                }
            }
            Output::Preview => ("wait", ["底座未启用", "", ""]),
            Output::Vendor => (
                "wait",
                ["原厂 DeepCool 正在使用底座，退出后将自动连接", "", ""],
            ),
            Output::Active if !self.settings.enabled => ("ok", ["已连接 · 底座已熄屏", "", ""]),
            Output::Active if self.settings.mode == Mode::Psu => (
                "warn",
                ["当前无电源传感器数据，底座的 PSU 栏位显示 0", "", ""],
            ),
            Output::Active if self.status.page == Page::Off => (
                "warn",
                ["缺少 ", self.settings.mode.label(), " 读数，已暂停显示"],
            ),
            Output::Active
                if self.settings.page() == Page::CpuFan
                    && !self.status.snapshot.fans.contains_key(&self.settings.fan) =>
            {
                (
                    "warn",
                    [
                        "未检测到 ",
                        &self.settings.fan,
                        " 转速，底座转速栏暂显 0。可选择其他接口",
                    ],
                )
            }
            Output::Active => (
                "ok",
                match &self.status.note {
                    Some(note) => ["底座已连接 · ", note, ""],
                    None => ["底座已连接 · 正在同步实时读数", "", ""],
                },
            ),
        }
    }
}

// Keep window state on the message thread. Never hold a mutable borrow over
// a modal UI call, which can dispatch further messages synchronously.
thread_local! {
    static APP:RefCell<Option<App>>=const {RefCell::new(None)};
    static NAME_TIPS:RefCell<name_tips::NameTips>=RefCell::default();
}

// Native tooltip setup may dispatch messages into the owner window.
fn tips(f: impl FnOnce(&mut name_tips::NameTips)) {
    NAME_TIPS.with(|cell| {
        if let Ok(mut value) = cell.try_borrow_mut() {
            f(&mut value);
        }
    });
}

fn with_app<T>(f: impl FnOnce(&App) -> T) -> T {
    APP.with_borrow(|cell| f(cell.as_ref().unwrap()))
}
fn change_app<T>(f: impl FnOnce(&mut App) -> T) -> T {
    APP.with_borrow_mut(|cell| f(cell.as_mut().unwrap()))
}

pub fn error(hwnd: HWND, text: &str) {
    unsafe {
        MessageBoxW(
            hwnd,
            wide(text).as_ptr(),
            wide(TITLE).as_ptr(),
            MB_OK | MB_ICONERROR,
        );
    }
}

fn px(dpi: u32, x: i32) -> i32 {
    (x * dpi as i32 + 48) / 96
}
// Keep the whole settings panel reachable on high-DPI laptops and smaller monitors.
fn dimensions(dpi: u32, area: RECT) -> (i32, i32) {
    let mut r = RECT::default();
    unsafe {
        AdjustWindowRectExForDpi(&mut r, STYLE, 0, 0, dpi);
    }
    let (dx, dy) = (r.right - r.left, r.bottom - r.top);
    let available_x = area.right - area.left - dx - 12;
    let available_y = area.bottom - area.top - dy - 12;
    let scale = (dpi as i32)
        .min(available_x * 96 / WIDTH)
        .min(available_y * 96 / HEIGHT)
        .clamp(48, 192) as u32;
    (px(scale, WIDTH) + dx, px(scale, HEIGHT) + dy)
}
fn scale(hwnd: HWND) -> u32 {
    let mut r = RECT::default();
    unsafe {
        GetClientRect(hwnd, &mut r);
    }
    ((r.right * 96 + WIDTH / 2) / WIDTH).clamp(48, 192) as u32
}
fn pointer(hwnd: HWND, lp: LPARAM, screen: bool) -> (i32, i32) {
    let mut p = POINT {
        x: lp as i16 as i32,
        y: (lp >> 16) as i16 as i32,
    };
    if screen {
        unsafe {
            ScreenToClient(hwnd, &mut p);
        }
    }
    model_position(p, scale(hwnd))
}
// Match the actual DIB boundaries (two independently rounded endpoints).
// div_euclid keeps a pointer just outside the model outside at high DPI.
fn model_position(p: POINT, dpi: u32) -> (i32, i32) {
    let top = px(dpi, twin::TOP);
    let h = px(dpi, twin::TOP + twin::HEIGHT) - top;
    (
        (p.x * twin::WIDTH).div_euclid(px(dpi, twin::WIDTH)),
        ((p.y - top) * twin::HEIGHT).div_euclid(h),
    )
}
fn on_model(x: i32, y: i32) -> bool {
    (0..twin::WIDTH).contains(&x) && (0..twin::HEIGHT).contains(&y)
}

fn on_layout_model(x: i32, y: i32) -> bool {
    x < PANEL.left && on_model(x, y)
}

#[cfg(test)]
#[test]
fn pointer_and_bitmap_share_the_same_edges_at_fractional_scales() {
    for dpi in 48..=192 {
        let width = px(dpi, WIDTH);
        let top = px(dpi, twin::TOP);
        let bottom = px(dpi, twin::TOP + twin::HEIGHT);
        let inside = |x, y| {
            let (a, b) = model_position(POINT { x, y }, dpi);
            on_model(a, b)
        };
        assert!(inside(0, top));
        assert!(inside(width - 1, bottom - 1));
        assert!(!inside(-1, top));
        assert!(!inside(0, top - 1));
        assert!(!inside(width, bottom - 1));
        assert!(!inside(width - 1, bottom));
    }
}
fn layout(hwnd: HWND, create: bool) -> io::Result<()> {
    unsafe {
        let dpi = scale(hwnd);
        for b in BUTTONS {
            let (x, y) = (px(dpi, b.x), px(dpi, b.y));
            let (w, h) = (px(dpi, b.x + b.w) - x, px(dpi, b.y + b.h) - y);
            if create {
                let btn = CreateWindowExW(
                    0,
                    w!("BUTTON"),
                    wide(b.text).as_ptr(),
                    WS_CHILD
                        | WS_TABSTOP
                        | BS_OWNERDRAW as u32
                        | if b.visible(Panel::Closed) {
                            WS_VISIBLE
                        } else {
                            0
                        },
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
            if (NAME_FIRST..=NAME_NEXT).contains(&b.id) {
                names::update_button(hwnd, *b);
                continue;
            }
            if (GROUP_FIRST..=CLEAR_BINDINGS).contains(&b.id) {
                sensor_ui::update_button(hwnd, *b);
                continue;
            }
            let enabled = with_app(|a| a.enabled(b.id));
            if curve_ui::conditional(b.id) {
                let shown = with_app(|a| a.panel == Panel::FanControl && a.curve.visible(b.id));
                ShowWindow(btn, if shown { SW_SHOWNA } else { SW_HIDE });
            }
            if b.id == CURVES_TAB {
                let title = with_app(|a| format!("风扇调控 · {}", a.curve.status()));
                SetWindowTextW(btn, wide(&title).as_ptr());
            }
            if matches!(b.id, CURVE_SAVE | FAN_DIRECT | FAN_LOGIN | RESPONSE_CUSTOM) {
                SetWindowTextW(btn, wide(with_app(|a| a.fan_session_label(b.id))).as_ptr());
            }
            if b.id == INSTALL {
                let installed = with_app(|a| a.settings.dynamics.fans.installed(a.fan_slot));
                SetWindowTextW(
                    btn,
                    wide(if installed {
                        "移除风扇"
                    } else {
                        "添加风扇"
                    })
                    .as_ptr(),
                );
            }
            if matches!(b.id, ALL_FLOWS | HOME_AIRFLOW | SPIN | THERMAL)
                && with_app(|a| b.visible(a.panel))
            {
                let state = if with_app(|a| a.selected(b.id)) {
                    "已开启"
                } else {
                    "已关闭"
                };
                SetWindowTextW(btn, wide(&format!("{}，{state}", b.text)).as_ptr());
            }
            if (HEADER_FIRST..=HEADER_LAST).contains(&b.id) && with_app(|a| a.panel == Panel::Fans)
            {
                let label = with_app(|a| {
                    let d = &a.settings.dynamics;
                    let slot = FanSlot::ORDER[b.id - HEADER_FIRST];
                    if d.fans.installed(slot) {
                        let name = d.header(slot).map_or("未绑定", String::as_str);
                        let shared = if d.header_shared(slot, &a.settings.fan) {
                            "，共用读数"
                        } else {
                            ""
                        };
                        format!(
                            "{}，{}，转速接口 {name}{shared}",
                            slot.name(),
                            d.fans.positions[slot as usize].flow()
                        )
                    } else {
                        format!("{}，未安装风扇", slot.name())
                    }
                });
                SetWindowTextW(btn, wide(&label).as_ptr());
            }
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
// The three navigation buttons remain available above each panel. Hide the
// inactive controls so neither mouse clicks nor Tab can reach them.
fn show_panel(hwnd: HWND, next: Panel) {
    navigate(hwnd, next, None)
}

// Change the visible controls and the camera in one pass. Switching directly
// from the sheet to a device must not repaint the previous page in between.
fn navigate(hwnd: HWND, next: Panel, target: Option<twin::Target>) {
    debug_assert!(target.is_none() || next == Panel::Closed);
    if with_app(|a| a.panel == next) && target.is_none() {
        return;
    }
    if let Some(target) = target
        && with_app(|a| a.panel == Panel::Closed)
    {
        change_app(|a| {
            a.view.focus_target(target);
            a.follow_disk();
        });
        sync_scene(hwnd);
        schedule_motion(hwnd);
        refresh(hwnd);
        return;
    }
    tips(name_tips::NameTips::clear);
    unsafe {
        if GetCapture() == hwnd {
            ReleaseCapture();
        }
        change_app(|a| {
            a.view.cancel();
            a.view.clear_fan_hover();
            let context = match a.panel {
                Panel::Closed | Panel::View => inspector::group_for(a.view.selected),
                Panel::Fans | Panel::FanControl | Panel::History => Some(Hardware::Fans),
                Panel::Sources | Panel::Points => Some(a.points.hardware),
                Panel::Names if a.names.selected(NAME_FANS) => Some(Hardware::Fans),
                Panel::Names if a.names.selected(NAME_DISKS) => Some(Hardware::Storage),
                _ => None,
            };
            if let Some(group) = context {
                match next {
                    Panel::Points => a.points.focus(group),
                    Panel::Names => a.names.focus(group),
                    _ => {}
                }
            }
            a.all_flows = false;
            if a.panel.sheet() != next.sheet() {
                if a.panel == Panel::Fans {
                    a.view.fan_editor(None);
                }
                a.view.panel(next.sheet(), PANEL.left / 2);
            }
            if next.full_width() && !a.panel.full_width() {
                KillTimer(hwnd, FAN_HOVER);
                KillTimer(hwnd, ANIMATION);
                a.view.suspend();
                SetTimer(hwnd, RELEASE_DEVICE, DEVICE_GRACE_MS, None);
                a.flow_motion.pause();
                a.worker.watch_storage(false);
            } else if a.panel.full_width() && !next.full_width() {
                a.view.finish_motion();
            }
            if next == Panel::History {
                a.curve.page = 0;
                (a.status, a.curve.history) = a.worker.shared_status_with_history();
            } else if a.panel == Panel::History {
                a.curve.history = Default::default();
            }
            if a.panel == Panel::FanControl {
                a.curve.end_drag();
            }
            a.panel = next;
            a.tabs.remember(next);
            if let Some(target) = target {
                a.view.focus_target(target);
                a.follow_disk();
            }
            if next == Panel::Names {
                a.rebuild_names();
            }
            if next == Panel::Points {
                a.track_point();
            }
        });
        for b in BUTTONS {
            let mode = if b.visible(next)
                && with_app(|a| a.names.visible(b.id) && a.curve.visible(b.id))
            {
                SW_SHOWNA
            } else {
                SW_HIDE
            };
            ShowWindow(GetDlgItem(hwnd, b.id as i32), mode);
        }
        if IsWindowVisible(hwnd) != 0 && GetActiveWindow() == hwnd {
            let focus = match next {
                Panel::Closed => hwnd,
                Panel::View => GetDlgItem(hwnd, TOP_VIEW as i32),
                Panel::Fans => GetDlgItem(hwnd, EDIT_LAYOUT as i32),
                Panel::FanControl | Panel::History => GetDlgItem(hwnd, CURVES_TAB as i32),
                Panel::General => GetDlgItem(hwnd, GENERAL_TAB as i32),
                Panel::Sources => GetDlgItem(hwnd, SOURCES_TAB as i32),
                Panel::Points => GetDlgItem(hwnd, POINTS_TAB as i32),
                Panel::Names => GetDlgItem(hwnd, OPEN_NAMES as i32),
                _ => GetDlgItem(hwnd, CLOSE_PANEL as i32),
            };
            SetFocus(focus);
        }
        sync_scene(hwnd);
        schedule_motion(hwnd);
        refresh(hwnd);
        UpdateWindow(hwnd);
    }
}

fn refresh_startup() {
    let state = startup::state();
    change_app(|a| a.startup = state);
    curve_ui::refresh_login();
}

fn show(hwnd: HWND) {
    refresh_startup();
    unsafe {
        ShowWindow(hwnd, SW_RESTORE);
        SetForegroundWindow(hwnd);
    }
    refresh(hwnd);
}

fn configure_startup(hwnd: HWND, toggle: bool) -> io::Result<()> {
    let (preview, source, login) =
        with_app(|a| (a.preview, a.settings.login_source(), a.startup.login));
    if preview || (!toggle && login == Login::Off) {
        return Ok(());
    }
    let next = if toggle && login != Login::Off {
        Login::Off
    } else {
        startup::preferred(source, ch270::sensors::pawnio_installed())
    };
    if login == next {
        return Ok(());
    }
    if next == Login::PawnIo {
        let ok = unsafe {
            MessageBoxW(
                hwnd,
                w!(
                    "启用后，程序会把当前版本和采集模块复制到 Program Files，并为当前用户创建登录任务。\n\n以后登录时，CH270 会以管理员权限在托盘运行。可随时取消勾选来删除任务。是否继续？"
                ),
                w!("CH270 DIGITAL · PawnIO 登录启动"),
                MB_YESNO | MB_ICONQUESTION,
            )
        };
        if ok != IDYES {
            return Ok(());
        }
    }
    if !elevated() && startup::needs_admin(next)? {
        let action = match next {
            Login::PawnIo => "pawnio",
            Login::Standard => "standard",
            Login::Off => "off",
        };
        instance::restart_as_admin(
            hwnd,
            &format!("--configure-login {action} {}", startup::user_sid()?),
        )?;
        // The elevated copy takes over only after a successful registration.
        unsafe {
            SetTimer(hwnd, 2, 1800, None);
        }
        return Ok(());
    }
    startup::set(next)
}

fn apply_startup(hwnd: HWND, toggle: bool) {
    if let Err(e) = configure_startup(hwnd, toggle) {
        error(hwnd, &format!("未能更新登录启动设置。\n{e}"));
    }
    refresh_startup();
    refresh(hwnd);
}

// A normal close still goes to the tray. Explicit exit must never
// orphan an attended hardware session, including during its recovery.
fn request_exit(hwnd: HWND) {
    if curve_ui::exit_when_restored(hwnd) {
        return;
    }
    unsafe {
        DestroyWindow(hwnd);
    }
}

fn command(hwnd: HWND, id: usize) {
    if let Some(next) = with_app(|a| a.tabs.navigate(a.panel, id)) {
        show_panel(hwnd, next);
        return;
    }
    match id {
        FAN_FIRST..=RESPONSE_END => curve_ui::curve_command(hwnd, id),
        ALL_FLOWS => {
            change_app(|a| {
                if a.panel == Panel::Fans {
                    a.all_flows = !a.all_flows;
                    if a.all_flows {
                        a.view.overview_editor_angle();
                    } else {
                        a.view.reset_editor_angle();
                    }
                }
            });
            sync_scene(hwnd);
            schedule_motion(hwnd);
            refresh(hwnd);
        }
        HEADER_FIRST..=HEADER_LAST => {
            // Select the row before opening the native menu. Its message loop
            // can change the page or the selection while the menu is open.
            let slot = FanSlot::ORDER[id - HEADER_FIRST];
            if !with_app(|a| a.panel == Panel::Fans && a.enabled(id)) {
                return;
            }
            change_app(|a| a.select_fan(slot));
            sync_scene(hwnd);
            refresh(hwnd);
            let Some(header) = tray::choose_fan(hwnd, id) else {
                return;
            };
            if let Err(e) = change_app(|a| {
                if a.panel == Panel::Fans && a.fan_slot == slot {
                    a.change(id, Some(header))?;
                }
                Ok::<_, io::Error>(())
            }) {
                error(hwnd, &format!("接口未能保存。\n{e}"));
            }
            sync_scene(hwnd);
            refresh(hwnd);
        }
        OPEN_DETAIL => {
            let target = with_app(|a| {
                if a.panel == Panel::Fans {
                    a.view.editor_target()
                } else {
                    Some(a.panel.hardware_target(a.points.hardware, &a.view))
                }
            });
            if let Some(target) = target {
                navigate(hwnd, Panel::Closed, Some(target));
            }
        }
        LABELS | EXPLODE | RESET | TOP_VIEW | LEFT_VIEW => {
            show_panel(hwnd, Panel::Closed);
            change_app(|a| match id {
                TOP_VIEW => a.view.align(twin::Angle::Top),
                LEFT_VIEW => a.view.align(twin::Angle::Left),
                LABELS if !a.view.can_show_labels() => {
                    a.view.close_inspector();
                    a.view.hide_labels = false;
                }
                LABELS => a.view.hide_labels = !a.view.hide_labels,
                EXPLODE => a.view.toggle_explode(),
                _ => a.view.reset(),
            });
            sync_scene(hwnd);
            schedule_motion(hwnd);
            refresh(hwnd);
        }
        SHOW => {
            show_panel(hwnd, Panel::Closed);
            show(hwnd);
        }
        GROUP_FIRST..=CLEAR_BINDINGS => sensor_ui::handle(hwnd, id),
        NAME_COMPONENTS..=RENAME_FAN => names::handle(hwnd, id),
        AUTO => apply_startup(hwnd, true),
        SETUP if with_app(|a| a.enabled(SETUP)) => setup::choose(hwnd),
        ADMIN if with_app(|a| a.enabled(ADMIN)) => {
            if with_app(|a| a.curve.open()) {
                return;
            }
            let arg = if env::args().any(|arg| arg == "--software") {
                "--software"
            } else {
                ""
            };
            if let Err(e) = instance::restart_as_admin(hwnd, arg) {
                error(hwnd, &e.to_string());
            }
        }
        QUIT => request_exit(hwnd),
        _ => {
            let fan = if id == FAN {
                tray::choose_fan(hwnd, id)
            } else {
                None
            };
            if let Err(e) = change_app(|a| a.change(id, fan)) {
                error(hwnd, &format!("设置未能保存。\n{e}"));
            } else if (SOURCE_AUTO..=SOURCE_DEEPCOOL).contains(&id) {
                apply_startup(hwnd, false);
            }
            sync_scene(hwnd);
            refresh(hwnd);
        }
    }
}

fn window_visible(hwnd: HWND) -> bool {
    unsafe { IsWindowVisible(hwnd) != 0 && IsIconic(hwnd) == 0 }
}

fn sync_scene(hwnd: HWND) {
    let visible = window_visible(hwnd);
    let changed = change_app(|a| {
        // These pages own the whole client area. No model, hit testing or
        // storage observation is needed until a 3D page is visible again.
        if a.background || a.panel.full_width() {
            return false;
        }
        let was_moving = (a.view.spinning(), a.view.pulsing(), a.flow_motion.moving());
        a.view
            .fan_editor((a.panel == Panel::Fans).then_some(a.fan_slot));
        // Isolated boards and the CPU package have no visible rotors.
        let board_view = twin::is_board_view(a.view.selected);
        let fans_visible =
            a.panel.sheet() || !(board_view || a.view.selected == twin::Part::Cpu || a.view.pcb());
        a.view
            .synchronize(&a.settings, &a.status.snapshot, visible && fans_visible);
        a.worker.watch_storage(
            visible
                && (a.panel == Panel::Sources
                    || (a.panel == Panel::Names && a.names.selected(NAME_DISKS))
                    || (a.panel == Panel::Points && a.points.hardware == Hardware::Storage)
                    || (!a.panel.sheet()
                        && board_view
                        && (a.view.selected == twin::Part::Storage
                            || a.settings.dynamics.slots.iter().any(Option::is_some)))),
        );
        paint::FlowMotion::sync(a, visible);
        was_moving != (a.view.spinning(), a.view.pulsing(), a.flow_motion.moving())
    });
    if changed {
        schedule_motion(hwnd);
    }
}

impl App {
    fn set_background(&mut self, hidden: bool) {
        if self.background != hidden {
            self.background = hidden;
            self.worker.set_background(hidden);
            // No drive list is requested while hidden. Keep the selection
            // across the first lightweight status and across a restore.
            if hidden && !self.status.snapshot.disks.is_empty() {
                self.last_disk = self.status.snapshot.disk_key(self.disk_index).cloned();
            }
        }
    }

    fn observe(&mut self, visible: bool, session_changed: bool) -> Option<(bool, bool, bool)> {
        let restoring = self.background && visible;
        self.set_background(!visible);
        if !visible {
            // Sign-in, recovery and the tray still consume the latest frame.
            // Skip deep equality, disk tracking and all presentation work.
            self.status = self.worker.shared_status();
            return None;
        }
        let show_history = self.panel == Panel::History;
        let current = if show_history {
            let (current, history) = self.worker.shared_status_with_history();
            self.curve.history = history;
            self.curve.clamp_page(current.snapshot.controls.len());
            current
        } else {
            self.worker.shared_status()
        };
        if !restoring && Arc::ptr_eq(&current, &self.status) {
            return Some((show_history || session_changed, false, false));
        }
        let fan_changed = restoring || current.snapshot.fans != self.status.snapshot.fans;
        let redraw = restoring || current != self.status || show_history || session_changed;
        // Storage is polled on demand. Keep the last selection across empty
        // frames and tab changes without ever using its index as a slot.
        if !restoring && !self.status.snapshot.disks.is_empty() {
            self.last_disk = self.status.snapshot.disk_key(self.disk_index).cloned();
        }
        let retained = self
            .last_disk
            .as_ref()
            .and_then(|k| current.snapshot.disk_index(k));
        let first = !current.snapshot.disks.is_empty()
            && (self.status.snapshot.disks.is_empty()
                || (retained.is_none() && self.last_disk.is_some()));
        if let Some(i) = retained {
            self.disk_index = i;
        } else if self.disk_index >= current.snapshot.disks.len() {
            self.disk_index = 0;
        }
        self.status = current;
        if redraw && self.panel == Panel::Names {
            self.rebuild_names();
        }
        if redraw && self.panel == Panel::Points {
            self.track_point();
        }
        if first && !self.panel.sheet() && !self.view.dragging() {
            self.follow_disk();
        }
        Some((redraw, fan_changed, first && self.view.animating()))
    }
}

fn poll(hwnd: HWND) {
    let session_changed = curve_ui::poll_session(hwnd);
    update_view(hwnd, session_changed);
    tray::update(hwnd, false);
}

fn restore_if_needed(hwnd: HWND) {
    // Windows may paint synchronously during ShowWindow, before the queued
    // timer. Refresh once even if the tray already holds this exact snapshot.
    if with_app(|a| a.background) && window_visible(hwnd) {
        update_view(hwnd, false);
    }
}

fn update_view(hwnd: HWND, session_changed: bool) {
    let visible = window_visible(hwnd);
    let Some((redraw, fan_changed, moving)) = change_app(|a| a.observe(visible, session_changed))
    else {
        return;
    };
    sync_scene(hwnd);
    if moving {
        // The first drive sample may arrive after the initial flight ended.
        schedule_motion(hwnd);
    }
    unsafe {
        if fan_changed {
            for id in std::iter::once(FAN).chain(HEADER_FIRST..=HEADER_LAST) {
                let btn = GetDlgItem(hwnd, id as i32);
                let enabled = with_app(|a| a.enabled(id));
                if (IsWindowEnabled(btn) != 0) != enabled {
                    EnableWindow(btn, enabled as i32);
                }
                if IsWindowVisible(btn) != 0 {
                    InvalidateRect(btn, null(), 0);
                }
            }
        }
        if redraw && IsWindowVisible(hwnd) != 0 && IsIconic(hwnd) == 0 {
            curve_ui::refresh_live(hwnd);
            if with_app(|a| a.panel == Panel::Names) {
                for b in BUTTONS
                    .iter()
                    .filter(|b| (NAME_FIRST..=NAME_NEXT).contains(&b.id))
                {
                    names::update_button(hwnd, *b);
                }
            }
            if with_app(|a| matches!(a.panel, Panel::Sources | Panel::Points)) {
                for b in BUTTONS
                    .iter()
                    .filter(|b| (GROUP_FIRST..=CLEAR_BINDINGS).contains(&b.id))
                {
                    sensor_ui::update_button(hwnd, *b);
                }
            }
            InvalidateRect(hwnd, null(), 0);
        }
    }
}

fn motion_enabled() -> bool {
    let mut enabled = 1i32;
    unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            (&mut enabled as *mut i32).cast(),
            0,
        );
    }
    enabled != 0
}

// Telemetry keeps its existing timer. Throttle idle blade motion separately
// from interactive camera moves, and stop drawing entirely in the tray.
fn schedule_motion(hwnd: HWND) {
    unsafe {
        if with_app(|a| a.panel.full_width()) {
            KillTimer(hwnd, ANIMATION);
            return;
        }
        let (camera, fans, pulse, airflow, gpu) = with_app(|a| {
            (
                a.view.animating(),
                a.view.spinning(),
                a.view.pulsing(),
                a.flow_motion.moving(),
                a.view.using_gpu(),
            )
        });
        if !camera && !fans && !pulse && !airflow {
            KillTimer(hwnd, ANIMATION);
            return;
        }
        let interval = match (camera, gpu) {
            // Airflow-only frames reuse the scene even in software mode.
            (false, _) if !fans && airflow => 32,
            (false, _) if !fans => 64,
            (true, true) => 16,
            (true, false) | (false, true) => 32,
            (false, false) => 84,
        };
        if IsWindowVisible(hwnd) == 0
            || IsIconic(hwnd) != 0
            || SetTimer(hwnd, ANIMATION, interval, None) == 0
        {
            KillTimer(hwnd, ANIMATION);
            change_app(|a| a.view.finish_motion());
        }
    }
}

fn suspend_view(hwnd: HWND) {
    tips(name_tips::NameTips::clear);
    unsafe {
        KillTimer(hwnd, ANIMATION);
        KillTimer(hwnd, FAN_HOVER);
        SetTimer(hwnd, RELEASE_DEVICE, DEVICE_GRACE_MS, None);
    }
    change_app(|a| {
        a.worker.watch_storage(false);
        a.view.suspend();
        a.flow_motion.pause();
        *a.surface.get_mut() = None;
    });
}

fn assign_disk(hwnd: HWND, slot: Option<usize>) -> io::Result<()> {
    let Some((key, occupied)) = with_app(|a| {
        let key = a.status.snapshot.disk_key(a.disk_index)?.clone();
        let occupied = slot.and_then(|i| a.settings.dynamics.slots.get(i)?.clone());
        Some((key, occupied))
    }) else {
        return Ok(());
    };
    // A modal dialog pumps messages, so do not borrow the UI state across it.
    if let (Some(i), Some(other)) = (slot, occupied.as_ref())
        && *other != key
    {
        let text = format!(
            "M2_{} 已绑定「{}」。\n将其改为「{}」，并解除原来的绑定吗？",
            i + 1,
            other.label(),
            key.label()
        );
        if unsafe {
            MessageBoxW(
                hwnd,
                wide(&text).as_ptr(),
                wide(TITLE).as_ptr(),
                MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2,
            )
        } != IDYES
        {
            return Ok(());
        }
    }
    change_app(|a| {
        if a.status.snapshot.disk_key(a.disk_index) != Some(&key)
            || slot.and_then(|i| a.settings.dynamics.slots.get(i)?.as_ref()) != occupied.as_ref()
        {
            return Ok(());
        }
        let mut settings = a.settings.clone();
        settings.dynamics.place_disk(key, slot);
        a.apply_settings(settings)?;
        a.follow_disk();
        Ok(())
    })
}

// A fan inspector edits the same channel as the existing layout controls.
// The CPU channel is shared with the base, regardless of the visible page.
// Never change the selected base mode when choosing a tachometer.
fn bind_fan(hwnd: HWND, drive: ch270::chassis::Drive) -> io::Result<()> {
    use ch270::chassis::Drive;
    let id = match drive {
        Drive::Cpu => FAN,
        Drive::Header(i) => {
            let Some(index) = FanSlot::ORDER.iter().position(|&s| s as usize == i) else {
                return Ok(());
            };
            HEADER_FIRST + index
        }
        _ => return Ok(()),
    };
    let mut pt = POINT::default();
    unsafe {
        GetCursorPos(&mut pt);
    }
    let Some(name) = tray::choose_header(hwnd, id, pt.x, pt.y) else {
        return Ok(());
    };
    change_app(|a| {
        if a.view.active_fan != Some(drive) {
            return Ok(());
        }
        if id == FAN {
            let mut s = a.settings.clone();
            s.fan = name;
            a.apply_settings(s)
        } else {
            a.change(id, Some(name))
        }
    })
}

fn inspect_action(hwnd: HWND, action: Action) {
    if let Action::Sources(hardware) = action {
        change_app(|a| a.points.focus(hardware));
        show_panel(hwnd, Panel::Sources);
        return;
    }
    if action == Action::Body {
        return;
    }
    if let Some(drive) = with_app(|a| a.view.active_fan) {
        match action {
            Action::SelectFan => {
                let Some(selected) = tray::choose_rotor(hwnd) else {
                    return;
                };
                change_app(|a| {
                    if a.view.active_fan == Some(drive) {
                        a.view.focus_target(twin::Target::Fan(selected));
                    }
                });
            }
            Action::FanCurves => {
                change_app(|a| {
                    let key = if drive == ch270::chassis::Drive::Cpu {
                        Some(a.settings.fan.clone())
                    } else {
                        drive
                            .slot()
                            .and_then(|s| a.settings.dynamics.header(s))
                            .cloned()
                    };
                    if let Some(lane) = HEADERS
                        .iter()
                        .position(|(_, name)| Some(*name) == key.as_deref())
                    {
                        a.curve.select(lane);
                    } else {
                        a.curve.message = "这把风扇尚未绑定到可调接口，请选择对应通道。";
                    }
                });
                show_panel(hwnd, Panel::FanControl);
                return;
            }
            Action::FanConfigure => {
                if let Some(slot) = drive.slot() {
                    change_app(|a| a.fan_slot = slot);
                    show_panel(hwnd, Panel::Fans);
                }
                return;
            }
            Action::FanRename => {
                if let Some(slot) = drive.slot() {
                    names::edit(hwnd, NameKey::Fan(slot));
                } else if drive == ch270::chassis::Drive::Cpu {
                    names::edit(hwnd, NameKey::CpuFan);
                }
                return;
            }
            Action::FanBinding => {
                if let Err(e) = bind_fan(hwnd, drive) {
                    error(hwnd, &format!("保存转速接口失败，已保留原绑定。\n{e}"));
                }
            }
            _ => {}
        }
    }
    if action == Action::Rename {
        if let Some(key) = with_app(App::inspector_key) {
            names::edit(hwnd, key);
        }
        return;
    }
    if let Action::Assign(slot) = action
        && let Err(e) = assign_disk(hwnd, slot)
    {
        error(hwnd, &format!("保存硬盘位置失败，已保留原绑定。\n{e}"));
    }
    change_app(|a| match action {
        Action::Tab(part) if part != a.view.selected || part == twin::Part::Memory => {
            a.view.focus_target(twin::Target::Part(part));
            a.follow_disk();
        }
        Action::FanPrevious => a.view.cycle_fan(-1),
        Action::FanNext => a.view.cycle_fan(1),
        Action::FanFlip => a.view.flip_fan(),
        Action::ToggleGpu => a.view.toggle_gpu(),
        Action::ToggleLid => a.view.toggle_lid(),
        Action::Locate(index) => {
            a.disk_index = index;
            if a.view.selected != twin::Part::Storage {
                a.view.inspect(twin::Part::Storage, 0, 0);
            }
            a.follow_disk();
        }
        Action::FlipBoard => a.view.flip_board(),
        Action::Disk(delta) if !a.status.snapshot.disks.is_empty() => {
            let n = a.status.snapshot.disks.len() as i32;
            a.disk_index = (a.disk_index as i32 + delta).rem_euclid(n) as usize;
            a.follow_disk();
        }
        Action::Close => a.view.close_inspector(),
        Action::Back => {
            a.view.dismiss();
        }
        _ => (),
    });
    sync_scene(hwnd);
    schedule_motion(hwnd);
    refresh(hwnd);
}

unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_ERASEBKGND => return 1,
            upgrade::MESSAGE => return upgrade::receive(hwnd, wp, lp),
            WM_LBUTTONDOWN | WM_RBUTTONDOWN => {
                let (x, y) = pointer(hwnd, lp, false);
                let panel = with_app(|a| a.panel);
                if panel.full_width() {
                    if panel == Panel::FanControl {
                        curve_ui::down(hwnd, x, y + twin::TOP, msg);
                    }
                    return 0;
                }
                if on_layout_model(x, y) && with_app(|a| a.panel == Panel::Fans) {
                    if !with_app(|a| a.view.dragging()) {
                        SetCapture(hwnd);
                        change_app(|a| a.view.down(x, y, msg == WM_RBUTTONDOWN));
                    }
                    return 0;
                }
                if with_app(|a| a.panel != Panel::Closed) {
                    let inside = with_app(|a| a.panel.contains(x, y + twin::TOP));
                    if msg == WM_LBUTTONDOWN && !inside {
                        match with_app(|a| a.overlay_target(x, y)) {
                            Some(twin::Target::Part(twin::Part::Display)) => {
                                // Clicking the base again closes its panel, just like F2.
                                show_panel(hwnd, with_app(|a| a.panel.toggle(Panel::Base)));
                            }
                            target => navigate(hwnd, Panel::Closed, target),
                        }
                    }
                    return 0;
                }
                if let Some(action) = with_app(|a| inspector::hit(a, x, y)) {
                    if msg == WM_LBUTTONDOWN {
                        inspect_action(hwnd, action);
                    }
                    return 0;
                }
                if on_model(x, y) && !with_app(|a| a.view.dragging()) {
                    SetCapture(hwnd);
                    change_app(|a| a.view.down(x, y, msg == WM_RBUTTONDOWN));
                }
            }
            WM_MOUSEMOVE | WM_LBUTTONUP if with_app(|a| a.curve.dragging()) => {
                let (x, y) = pointer(hwnd, lp, false);
                curve_ui::drag(hwnd, x, y + twin::TOP, msg == WM_LBUTTONUP);
                return 0;
            }
            WM_MOUSEMOVE if with_app(|a| a.view.dragging()) => {
                let (x, y) = pointer(hwnd, lp, false);
                if change_app(|a| a.view.motion(x, y)) {
                    InvalidateRect(hwnd, null(), 0);
                }
                return 0;
            }
            WM_MOUSEMOVE if with_app(|a| a.panel == Panel::Closed) => {
                let (x, y) = pointer(hwnd, lp, false);
                let Some(over) = change_app(|a| {
                    a.view
                        .hover(inspector::hit(a, x, y).is_none().then_some((x, y)))
                }) else {
                    return 0;
                };
                if with_app(|a| a.view.hover_fan.is_some()) {
                    SetTimer(hwnd, FAN_HOVER, 24, None);
                }
                if over {
                    TrackMouseEvent(&mut TRACKMOUSEEVENT {
                        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    });
                }
                InvalidateRect(hwnd, null(), 0);
            }
            WM_MOUSELEAVE => {
                if change_app(|a| a.view.hover(None)).is_some() {
                    if with_app(|a| a.view.hover_fan.is_some()) {
                        SetTimer(hwnd, FAN_HOVER, 24, None);
                    }
                    InvalidateRect(hwnd, null(), 0);
                }
            }
            WM_LBUTTONUP | WM_RBUTTONUP if with_app(|a| a.view.dragging()) => {
                let (x, y) = pointer(hwnd, lp, false);
                if with_app(|a| a.panel == Panel::Fans) {
                    let action = change_app(|a| {
                        if !a.view.editor_up(x, y) || msg != WM_LBUTTONUP || !on_layout_model(x, y)
                        {
                            return None;
                        }
                        if let Some(slot) = a.layout_pick(x, y) {
                            a.view.keep_editor_angle();
                            a.fan_slot = slot;
                            return None;
                        }
                        if a.view.editor_background(x, y) {
                            return Some((Panel::Closed, None));
                        }
                        a.layout_part(x, y).map(|part| match part {
                            twin::Part::Display => (Panel::Base, None),
                            _ => (Panel::Closed, Some(twin::Target::Part(part))),
                        })
                    });
                    ReleaseCapture();
                    if let Some((panel, target)) = action {
                        navigate(hwnd, panel, target);
                    } else {
                        sync_scene(hwnd);
                        schedule_motion(hwnd);
                        refresh(hwnd);
                    }
                    return 0;
                }
                let base = change_app(|a| {
                    let before = a.view.selected;
                    let base = a.view.up(x, y);
                    if before != a.view.selected {
                        a.follow_disk();
                    }
                    base
                });
                ReleaseCapture();
                if base && msg == WM_LBUTTONUP {
                    show_panel(hwnd, Panel::Base);
                } else {
                    sync_scene(hwnd);
                    schedule_motion(hwnd);
                    InvalidateRect(hwnd, null(), 0);
                }
            }
            WM_CAPTURECHANGED => {
                let lost_drag = change_app(|a| {
                    let lost_drag = a.curve.dragging();
                    a.view.cancel();
                    a.curve.end_drag();
                    lost_drag
                });
                if lost_drag {
                    curve_ui::refresh_edit(hwnd);
                } else if !with_app(|a| a.panel.full_width()) {
                    InvalidateRect(hwnd, null(), 0);
                }
            }
            WM_MOUSEWHEEL => {
                let (x, y) = pointer(hwnd, lp, true);
                if with_app(|a| a.panel == Panel::Names && (PANEL.left..PANEL.right).contains(&x)) {
                    let delta = (wp >> 16) as i16;
                    if delta != 0 {
                        names::handle(hwnd, if delta > 0 { NAME_PREV } else { NAME_NEXT });
                    }
                } else if with_app(|a| {
                    a.panel == Panel::Points && (PANEL.left..PANEL.right).contains(&x)
                }) {
                    let delta = (wp >> 16) as i16;
                    if delta != 0 {
                        sensor_ui::handle(hwnd, if delta > 0 { PREV_POINTS } else { NEXT_POINTS });
                    }
                } else if on_model(x, y)
                    && with_app(|a| match a.panel {
                        Panel::Closed => inspector::hit(a, x, y).is_none(),
                        Panel::Fans => on_layout_model(x, y),
                        _ => false,
                    })
                {
                    change_app(|a| a.view.zoom((wp >> 16) as i16 as i32, x, y));
                    schedule_motion(hwnd);
                    InvalidateRect(hwnd, null(), 0);
                }
            }
            WM_SETCURSOR if lp as u16 == HTCLIENT as u16 && wp == hwnd as usize => {
                let mut p = POINT::default();
                GetCursorPos(&mut p);
                ScreenToClient(hwnd, &mut p);
                let (x, y) = model_position(p, scale(hwnd));
                let cursor = with_app(|a| {
                    if a.panel == Panel::FanControl && curve_ui::in_plot(x, y + twin::TOP) {
                        if a.curve.fixed().is_some() {
                            IDC_SIZENS
                        } else if a.curve.near_node(x, y + twin::TOP).is_some() {
                            IDC_SIZEALL
                        } else {
                            IDC_CROSS
                        }
                    } else if a.panel == Panel::Fans && on_layout_model(x, y) {
                        if a.layout_pick(x, y).is_some() || a.layout_part(x, y).is_some() {
                            IDC_HAND
                        } else if a.view.editor_background(x, y) {
                            IDC_ARROW
                        } else {
                            IDC_SIZEALL
                        }
                    } else if a.overlay_target(x, y).is_some() {
                        IDC_HAND
                    } else if a.panel != Panel::Closed || !on_model(x, y) {
                        IDC_ARROW
                    } else if let Some(action) = inspector::hit(a, x, y) {
                        if matches!(action, Action::Body) {
                            IDC_ARROW
                        } else {
                            IDC_HAND
                        }
                    } else if a.view.pick(x, y) == twin::Part::Empty || a.view.on_card_rotor(x, y) {
                        IDC_SIZEALL
                    } else {
                        IDC_HAND
                    }
                });
                SetCursor(LoadCursorW(null_mut(), cursor));
                return 1;
            }
            WM_PAINT => {
                restore_if_needed(hwnd);
                let mut ps = PAINTSTRUCT::default();
                let dc = BeginPaint(hwnd, &mut ps);
                if IsWindowVisible(hwnd) != 0 && IsIconic(hwnd) == 0 && !dc.is_null() {
                    let (renderer_changed, hints) = with_app(|app| {
                        let accelerated = app.view.using_gpu();
                        let hints = paint::window(hwnd, dc, app);
                        (
                            app.view.spinning() && accelerated != app.view.using_gpu(),
                            hints,
                        )
                    });
                    tips(|list| list.sync(hwnd, &hints));
                    if renderer_changed {
                        schedule_motion(hwnd);
                    }
                }
                EndPaint(hwnd, &ps);
                return 0;
            }
            WM_PRINTCLIENT if IsWindowVisible(hwnd) != 0 && IsIconic(hwnd) == 0 && wp != 0 => {
                restore_if_needed(hwnd);
                with_app(|app| paint::window(hwnd, wp as HDC, app));
            }
            WM_SHOWWINDOW | WM_SIZE
                if (msg == WM_SHOWWINDOW && wp == 0)
                    || (msg == WM_SIZE && wp as u32 == SIZE_MINIMIZED) =>
            {
                change_app(|a| a.set_background(true));
                suspend_view(hwnd);
            }
            WM_SHOWWINDOW | WM_SIZE if with_app(|a| !a.view.spinning()) => {
                PostMessageW(hwnd, WM_TIMER, 1, 0);
            }
            WM_DISPLAYCHANGE => {
                suspend_view(hwnd);
                InvalidateRect(hwnd, null(), 0);
            }
            WM_SETTINGCHANGE if wp as u32 == SPI_SETCLIENTAREAANIMATION => {
                let enabled = motion_enabled();
                change_app(|a| a.view.enable_motion(enabled));
                sync_scene(hwnd);
                schedule_motion(hwnd);
                InvalidateRect(hwnd, null(), 0);
            }
            WM_DRAWITEM if lp != 0 && wp != 0 => {
                let di = &*(lp as *const DRAWITEMSTRUCT);
                if di.CtlType == ODT_BUTTON {
                    let hints = with_app(|a| paint::button_face(hwnd, di, a));
                    tips(|list| list.sync_child(hwnd, di.hwndItem, &hints));
                    return 1;
                }
            }
            WM_COMMAND if wp >> 16 == BN_CLICKED as usize => {
                if lp == 0 || IsWindowVisible(lp as HWND) != 0 {
                    command(hwnd, wp & 0xffff);
                }
            }
            WM_TIMER
                if matches!(wp, ANIMATION | FAN_HOVER)
                    && with_app(|a| a.background || a.panel.full_width()) =>
            {
                return 0;
            }
            WM_TIMER if wp == RELEASE_DEVICE => {
                KillTimer(hwnd, RELEASE_DEVICE);
                if IsWindowVisible(hwnd) == 0
                    || IsIconic(hwnd) != 0
                    || with_app(|a| a.panel.full_width())
                {
                    change_app(|a| a.view.release_idle_device());
                }
                return 0;
            }
            WM_TIMER if wp == FAN_HOVER => {
                if !change_app(|a| a.view.hover_tick(std::time::Instant::now())) {
                    KillTimer(hwnd, FAN_HOVER);
                }
                InvalidateRect(hwnd, null(), 0);
                return 0;
            }
            WM_TIMER if wp == ANIMATION => {
                let reschedule = change_app(|a| {
                    let camera = a.view.animating();
                    let now = std::time::Instant::now();
                    a.view.advance(now);
                    a.flow_motion.advance(now);
                    camera != a.view.animating()
                        || (!a.view.animating()
                            && !a.view.spinning()
                            && !a.view.pulsing()
                            && !a.flow_motion.moving())
                });
                if reschedule {
                    schedule_motion(hwnd);
                }
                InvalidateRect(hwnd, null(), 0);
            }
            WM_TIMER if wp == 2 => {
                KillTimer(hwnd, 2);
                refresh_startup();
                refresh(hwnd);
            }
            WM_TIMER => poll(hwnd),
            WM_POWERBROADCAST
                if matches!(wp as u32, PBT_APMRESUMEAUTOMATIC | PBT_APMRESUMECRITICAL)
                    || (wp as u32 == PBT_APMRESUMESUSPEND
                        && with_app(|a| a.worker.suspended())) =>
            {
                suspend_view(hwnd);
                with_app(|a| a.worker.resume());
                curve_ui::resume(hwnd, Pause::Sleep);
                poll(hwnd);
                InvalidateRect(hwnd, null(), 0);
                return 1;
            }
            WM_DPICHANGED => {
                let r = &*(lp as *const RECT);
                let mut mon = MONITORINFO {
                    cbSize: size_of::<MONITORINFO>() as u32,
                    ..Default::default()
                };
                GetMonitorInfoW(MonitorFromRect(r, MONITOR_DEFAULTTONEAREST), &mut mon);
                let (w, h) = dimensions((wp & 0xffff) as u32, mon.rcWork);
                SetWindowPos(
                    hwnd,
                    null_mut(),
                    r.left.min(mon.rcWork.right - w).max(mon.rcWork.left),
                    r.top.min(mon.rcWork.bottom - h).max(mon.rcWork.top),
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
                        // Tray commands always open their page, even if the window
                        // was minimized with the same page already selected.
                        if id == CHECK_UPDATE {
                            update_download::check(hwnd);
                        } else if let Some(panel) =
                            SectionTabs::default().navigate(Panel::Closed, id)
                        {
                            show(hwnd);
                            show_panel(hwnd, panel);
                        } else {
                            command(hwnd, id);
                        }
                    }
                }
                _ => {}
            },
            OPEN => show(hwnd),
            WM_CLOSE => {
                if with_app(|a| !a.preview && a.tray_ok) {
                    ShowWindow(hwnd, SW_HIDE);
                    show_panel(hwnd, Panel::Closed);
                } else {
                    request_exit(hwnd);
                }
            }
            WM_WTSSESSION_CHANGE => match wp as u32 {
                WTS_SESSION_LOCK => curve_ui::interrupt(hwnd, Pause::Lock),
                WTS_SESSION_UNLOCK => curve_ui::resume(hwnd, Pause::Lock),
                WTS_SESSION_LOGOFF | WTS_CONSOLE_DISCONNECT | WTS_REMOTE_DISCONNECT => {
                    curve_ui::cancel();
                    refresh(hwnd);
                }
                _ => {}
            },
            WM_DEVICECHANGE if matches!(wp as u32, DBT_DEVNODES_CHANGED | DBT_DEVICEARRIVAL) => {
                with_app(|a| a.worker.devices_changed());
                return 1;
            }
            WM_POWERBROADCAST if wp as u32 == PBT_APMSUSPEND => {
                with_app(|a| a.worker.suspend());
                curve_ui::interrupt(hwnd, Pause::Sleep);
                return 1;
            }
            WM_ENDSESSION if wp != 0 => {
                curve_ui::cancel();
                DestroyWindow(hwnd);
            }
            WM_DESTROY => {
                if with_app(|a| !a.preview && a.admin) {
                    WTSUnRegisterSessionNotification(hwnd);
                }
                curve_ui::cancel();
                tips(name_tips::NameTips::clear);
                KillTimer(hwnd, 1);
                KillTimer(hwnd, RELEASE_DEVICE);
                KillTimer(hwnd, ANIMATION);
                KillTimer(hwnd, FAN_HOVER);
                tray::remove(hwnd);
                PostQuitMessage(0);
            }
            _ if msg >= 0xc000 && with_app(|a| a.taskbar == msg) => tray::update(hwnd, true),
            _ => return DefWindowProcW(hwnd, msg, wp, lp),
        }
        0
    }
}

pub fn check_renderer() -> io::Result<()> {
    twin::check_renderer()
}

pub fn run() -> io::Result<()> {
    let mut hidden = false;
    #[cfg(debug_assertions)]
    let mut preview = false;
    #[cfg(not(debug_assertions))]
    let preview = false;
    let mut prefer_gpu = true;
    let args: Vec<_> = env::args().skip(1).collect();
    if let [flag, sid] = args.as_slice()
        && flag == "--upgrade-elevated"
    {
        return upgrade::run(sid);
    }
    if args.as_slice() == ["--upgrade"] || (args.is_empty() && upgrade::detected()) {
        return upgrade::offer();
    }
    if let [flag, action, sid] = args.as_slice()
        && flag == "--configure-login"
    {
        if !elevated() || *sid != startup::user_sid()? {
            return Err(io::Error::other(
                "请用当前登录的管理员账户授权，未修改启动项",
            ));
        }
        let next = match action.as_str() {
            "pawnio" if ch270::sensors::pawnio_installed() => Login::PawnIo,
            "standard" => Login::Standard,
            "off" => Login::Off,
            _ => return Err(io::Error::other("请先安装 PawnIO 标准驱动")),
        };
        startup::set(next)?;
        if next != Login::PawnIo || instance::hand_over_to_task()? {
            return Ok(());
        }
    } else {
        for arg in args {
            match arg.as_str() {
                "--tray" => hidden = true,
                #[cfg(debug_assertions)]
                "--ui-test" => preview = true,
                "--software" => prefer_gpu = false,
                _ => {
                    return Err(io::Error::other(
                        "支持的启动参数为 --tray、--software 和 --upgrade",
                    ));
                }
            }
        }
    }
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let (class_name, title) = if preview {
            (PREVIEW_CLASS, PREVIEW_TITLE)
        } else {
            (CLASS, TITLE)
        };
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
        let mut view = twin::View::new(prefer_gpu);
        view.enable_motion(motion_enabled());
        let mut app = App {
            view,
            surface: RefCell::default(),
            disk_index: 0,
            last_disk: None,
            panel: Panel::Closed,
            tabs: SectionTabs::default(),
            points: Selection::default(),
            names: NameList::default(),
            curve: Editor::new(preview),
            fan_slot: FanSlot::SideUpper,
            all_flows: false,
            flow_motion: Default::default(),
            worker: Worker::for_app(settings.clone(), preview),
            background: false,
            settings,
            status: Arc::default(),
            startup: startup::state(),
            preview,
            admin: elevated(),
            taskbar: RegisterWindowMessageW(w!("TaskbarCreated")),
            tray_ok: false,
            last_tip: String::new(),
        };
        app.set_background(hidden);
        APP.set(Some(app));
        let mut area = RECT::default();
        SystemParametersInfoW(SPI_GETWORKAREA, 0, (&mut area as *mut RECT).cast(), 0);
        let (w, h) = dimensions(GetDpiForSystem(), area);
        let x = area.left + ((area.right - area.left - w) / 2).max(0);
        let y = area.top + ((area.bottom - area.top - h) / 2).max(0);
        let hwnd = CreateWindowExW(
            0,
            class_name,
            wide(title).as_ptr(),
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
        use windows_sys::Win32::Graphics::Dwm::*;
        let dark = 0i32;
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
            (&dark as *const i32).cast(),
            4,
        );
        layout(hwnd, true)?;
        // Apply the saved quality and fan layout before allocating the first frame.
        sync_scene(hwnd);
        if !preview && with_app(|a| a.admin) {
            // If registration fails, the helper still releases independently.
            // Do not infer an unlock or create a new control session.
            WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION);
        }
        curve_ui::schedule_login(hidden);
        tray::update(hwnd, true);
        refresh(hwnd);
        if !hidden || !with_app(|a| a.tray_ok) {
            ShowWindow(hwnd, SW_SHOWNORMAL);
        }
        SetTimer(hwnd, 1, 500, None);
        if !preview && !hidden && setup::needs_setup() {
            PostMessageW(hwnd, WM_COMMAND, SETUP, 0);
        }
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            if msg.message == WM_KEYDOWN
                && let Some(panel) = with_app(|a| {
                    a.panel
                        .shortcut(msg.wParam as u16, GetKeyState(VK_CONTROL as i32) < 0)
                })
            {
                if msg.lParam & (1 << 30) == 0 {
                    show_panel(hwnd, panel);
                }
            } else if msg.message == WM_KEYDOWN
                && with_app(|a| a.panel == Panel::FanControl)
                && curve_ui::key(hwnd, msg.wParam as u16)
            {
                continue;
            } else if msg.message == WM_KEYDOWN && msg.wParam == VK_F4 as usize {
                if msg.lParam & (1 << 30) == 0 {
                    command(hwnd, OPEN_DETAIL);
                }
            } else if msg.message == WM_KEYDOWN
                && matches!(msg.wParam as u16, VK_LEFT | VK_RIGHT)
                && with_app(|a| {
                    a.panel == Panel::Closed
                        && (a.view.active_fan.is_some() || a.view.selected == twin::Part::Storage)
                })
            {
                let left = msg.wParam as u16 == VK_LEFT;
                let action = if with_app(|a| a.view.active_fan.is_some()) {
                    if left {
                        Action::FanPrevious
                    } else {
                        Action::FanNext
                    }
                } else {
                    Action::Disk(if left { -1 } else { 1 })
                };
                inspect_action(hwnd, action);
            } else if msg.message == WM_KEYDOWN && msg.wParam == VK_ESCAPE as usize {
                if msg.lParam & (1 << 30) != 0 {
                    continue;
                }
                if with_app(|a| a.panel == Panel::FanControl && a.curve.response_open) {
                    curve_ui::curve_command(hwnd, RESPONSE_CUSTOM);
                } else if with_app(|a| a.panel == Panel::History) {
                    show_panel(hwnd, Panel::FanControl);
                } else if with_app(|a| a.panel != Panel::Closed) {
                    show_panel(hwnd, Panel::Closed);
                } else if change_app(|a| a.view.dismiss()) {
                    sync_scene(hwnd);
                    schedule_motion(hwnd);
                    refresh(hwnd);
                } else {
                    PostMessageW(hwnd, WM_CLOSE, 0, 0);
                }
            } else if IsDialogMessageW(hwnd, &msg) == 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        APP.set(None);
    }
    Ok(())
}
