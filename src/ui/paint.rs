//! A small, DPI-scaled, double-buffered GDI view. Shared colours use RGB hex.
use super::*;
use windows_sys::Win32::UI::Controls::{ODS_DISABLED, ODS_FOCUS, ODS_NOFOCUSRECT, ODS_SELECTED};

const BACK: u32 = 0xf3f6f7;
const WHITE: u32 = 0xffffff;
const INK: u32 = 0x18272f;
const SOFT: u32 = 0x566772;
const GREEN: u32 = 0x007c70;
const MINT: u32 = 0x55e8c1;
const LIGHT: u32 = 0xeff4f5;
const PANEL: u32 = 0x11242a;
const DIM: u32 = 0x21383f;

fn color(c: u32) -> u32 {
    c.swap_bytes() >> 8
}

struct Canvas {
    dc: HDC,
    dpi: u32,
}

fn buffered(hwnd: HWND, target: HDC, w: i32, h: i32, render: impl FnOnce(&Canvas)) {
    unsafe {
        let dc = CreateCompatibleDC(target);
        let image = CreateCompatibleBitmap(target, w, h);
        if !dc.is_null() && !image.is_null() {
            let previous = SelectObject(dc, image);
            SetBkMode(dc, TRANSPARENT as i32);
            render(&Canvas {
                dc,
                dpi: GetDpiForWindow(hwnd),
            });
            BitBlt(target, 0, 0, w, h, dc, 0, 0, SRCCOPY);
            SelectObject(dc, previous);
        }
        DeleteObject(image);
        DeleteDC(dc);
    }
}

impl Canvas {
    fn s(&self, n: i32) -> i32 {
        px(self.dpi, n)
    }
    fn rect(&self, x: i32, y: i32, w: i32, h: i32) -> RECT {
        RECT {
            left: self.s(x),
            top: self.s(y),
            right: self.s(x + w),
            bottom: self.s(y + h),
        }
    }
    fn block(&self, x: i32, y: i32, w: i32, h: i32, r: i32, c: u32) {
        let b = self.rect(x, y, w, h);
        unsafe {
            let brush = GetStockObject(DC_BRUSH);
            SetDCBrushColor(self.dc, color(c));
            if r == 0 {
                FillRect(self.dc, &b, brush);
            } else {
                let d = self.s(2 * r);
                let region = CreateRoundRectRgn(b.left, b.top, b.right + 1, b.bottom + 1, d, d);
                FillRgn(self.dc, region, brush);
                DeleteObject(region);
            }
        }
    }
    fn text(
        &self,
        area: (i32, i32, i32, i32),
        text: &str,
        sz: i32,
        bold: bool,
        tint: u32,
        align: u32,
    ) {
        let mut rect = self.rect(area.0, area.1, area.2, area.3);
        let utf = wide(text);
        unsafe {
            let font = CreateFontW(
                -self.s(sz),
                0,
                0,
                0,
                if bold { 600 } else { 400 },
                0,
                0,
                0,
                DEFAULT_CHARSET as u32,
                0,
                0,
                CLEARTYPE_QUALITY as u32,
                0,
                if text.is_ascii() {
                    w!("Segoe UI")
                } else {
                    w!("Microsoft YaHei UI")
                },
            );
            let prev = SelectObject(self.dc, font);
            SetTextColor(self.dc, color(tint));
            DrawTextW(
                self.dc,
                utf.as_ptr(),
                -1,
                &mut rect,
                DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX | align,
            );
            SelectObject(self.dc, prev);
            DeleteObject(font);
        }
    }
    fn poly(&self, points: &[(i32, i32)], tint: u32) {
        let pts: Vec<_> = points
            .iter()
            .map(|&(x, y)| POINT {
                x: self.s(x),
                y: self.s(y),
            })
            .collect();
        unsafe {
            let pen = SelectObject(self.dc, GetStockObject(NULL_PEN));
            let old = SelectObject(self.dc, GetStockObject(DC_BRUSH));
            SetDCBrushColor(self.dc, color(tint));
            Polygon(self.dc, pts.as_ptr(), pts.len() as i32);
            SelectObject(self.dc, old);
            SelectObject(self.dc, pen);
        }
    }

    // Each numeral is 24 x 44 logical pixels. Segments are ordered a..g.
    fn digit(&self, x: i32, y: i32, glyph: u8) {
        let mask = match glyph {
            b'0'..=b'9' => [0x3f, 0x06, 0x5b, 0x4f, 0x66, 0x6d, 0x7d, 0x07, 0x7f, 0x6f]
                [(glyph - b'0') as usize],
            b'-' => 0x40,
            _ => 0,
        };
        let lit = |bit: u8| {
            if mask & (1 << bit) != 0 {
                0xf2fffd
            } else {
                DIM
            }
        };
        for (bit, dy) in [(0, 0), (6, 20), (3, 40)] {
            let h = y + dy;
            self.poly(
                &[
                    (x + 2, h + 2),
                    (x + 4, h),
                    (x + 20, h),
                    (x + 22, h + 2),
                    (x + 20, h + 4),
                    (x + 4, h + 4),
                ],
                lit(bit),
            );
        }
        for (bit, dx, dy) in [(1, 20, 0), (2, 20, 20), (4, 0, 20), (5, 0, 0)] {
            let (a, b) = (x + dx, y + dy);
            self.poly(
                &[
                    (a + 2, b + 3),
                    (a + 4, b + 5),
                    (a + 4, b + 19),
                    (a + 2, b + 21),
                    (a, b + 19),
                    (a, b + 5),
                ],
                lit(bit),
            );
        }
    }
    fn metric(&self, center: i32, label: &str, value: Option<u16>, unit: &str, off: bool) {
        let digits = match value {
            _ if off => "  ".to_string(),
            Some(n) => n.min(9999).to_string(),
            None => "--".to_string(),
        };
        let unit_width = if unit.len() >= 3 && unit.is_ascii() {
            34
        } else {
            20
        };
        let length = digits.len() as i32 * 29 - 5;
        let start = center - (length + 6 + unit_width) / 2;
        for (i, digit) in digits.bytes().enumerate() {
            self.digit(start + i as i32 * 29, 119, digit);
        }
        self.text(
            (start + length + 6, 139, unit_width + 4, 26),
            unit,
            14,
            true,
            if off { 0x567078 } else { MINT },
            DT_LEFT,
        );
        self.text(
            (center - 72, 173, 144, 28),
            label,
            14,
            false,
            0xb1c5ca,
            DT_CENTER,
        );
    }

    fn panel(&self, a: &App) {
        let s = &a.settings;
        let snap = &a.status.snapshot;
        let page = s.page();
        let fan = page == Page::CpuFan;
        let reading = match s.mode {
            Mode::Cpu => snap.cpu,
            Mode::Gpu => snap.gpu,
            Mode::Psu => None,
        };
        let title = match s.mode {
            Mode::Cpu => "CPU  /  处理器",
            Mode::Gpu => "GPU  /  显卡",
            Mode::Psu => "PSU  /  电源",
        };
        let right = match s.mode {
            _ if !s.enabled => "已关闭显示".to_owned(),
            Mode::Cpu if fan => format!("固定显示转速  ·  {}", s.fan),
            Mode::Cpu | Mode::Gpu => "固定显示频率".into(),
            Mode::Psu => "暂无电源传感器读数".into(),
        };
        self.block(24, 68, 660, 154, 15, PANEL);
        self.text((46, 78, 210, 26), title, 14, true, MINT, DT_LEFT);
        self.text((256, 78, 406, 26), &right, 13, false, 0xb1c5ca, DT_RIGHT);
        // Give the four-digit field room for its MHz or RPM suffix.
        for x in [181, 338, 495] {
            self.block(x, 119, 1, 77, 0, 0x30474d);
        }
        self.metric(
            103,
            "温度",
            reading.map(|m| s.unit.convert(m.temp_c).max(0.) as u16),
            s.unit.label(),
            !s.enabled,
        );
        self.metric(260, "功耗", reading.map(|m| m.watts), "W", !s.enabled);
        self.metric(
            417,
            "占用率",
            reading.map(|m| m.usage as u16),
            "%",
            !s.enabled,
        );
        let last = if fan {
            snap.fans.get(&s.fan).copied()
        } else {
            reading.map(|m| m.mhz)
        };
        let label = match page {
            Page::CpuFan | Page::PsuFan => "转速",
            Page::PsuPower => "输出功率",
            _ => "频率",
        };
        self.metric(590, label, last, page.last_unit(), !s.enabled);
    }

    fn window(&self, a: &App) {
        self.block(0, 0, WIDTH + 2, HEIGHT + 2, 0, BACK);
        unsafe {
            let icon = LoadIconW(GetModuleHandleW(null()), 1 as PCWSTR);
            DrawIconEx(
                self.dc,
                self.s(25),
                self.s(17),
                icon,
                self.s(34),
                self.s(34),
                0,
                null_mut(),
                DI_NORMAL,
            );
        }
        self.text((71, 13, 183, 40), "CH270 DIGITAL", 23, true, INK, DT_LEFT);
        self.text((252, 15, 85, 40), "数显底座", 16, false, SOFT, DT_LEFT);
        let (badge, bg, fg) = if a.admin {
            ("管理员", 0xd9f4eb, GREEN)
        } else {
            ("普通权限", 0xe4ebee, SOFT)
        };
        self.block(340, 22, 78, 26, 8, bg);
        self.text((340, 22, 78, 26), badge, 13, true, fg, DT_CENTER);
        self.text((500, 17, 116, 34), "底座显示", 15, true, INK, DT_RIGHT);
        self.panel(a);
        let (level, status) = a.hint();
        let tint = match level {
            "ok" => GREEN,
            "warn" => 0xac4312,
            _ => 0x956313,
        };
        self.block(30, 241, 8, 8, 4, tint);
        self.text((47, 225, 633, 40), &status, 14, false, tint, DT_LEFT);
        self.block(24, 268, 660, 238, 14, WHITE);
        self.text((44, 278, 280, 32), "显示模式", 14, true, INK, DT_LEFT);
        self.text((368, 278, 280, 32), "温度单位", 14, true, INK, DT_LEFT);
        self.text(
            (44, 356, 290, 32),
            "CPU 风扇接口",
            14,
            true,
            if a.enabled(FAN) { INK } else { SOFT },
            DT_LEFT,
        );
        self.text(
            (368, 356, 280, 32),
            "第四栏固定显示",
            14,
            true,
            if a.enabled(RPM) { INK } else { SOFT },
            DT_LEFT,
        );
        self.block(44, 439, 620, 1, 0, LIGHT);
        self.text((44, 451, 118, 37), "传感器来源", 14, true, INK, DT_LEFT);
        let footer = if a.preview {
            "预览模式下不修改登录启动项"
        } else if a.startup.other {
            "另一份 CH270 已设置登录启动，勾选后改用当前程序"
        } else if a.startup.enabled() && a.startup.vendor {
            "原厂也会自启，自动接管需在原厂关闭自启动"
        } else if a.startup.login == Login::PawnIo {
            "已启用管理员登录任务 · 登录后自动连接 PawnIO"
        } else if a.startup.enabled() {
            "普通权限启动 · 使用 PawnIO 时请重新选择采集来源"
        } else if a.tray_ok {
            "关闭窗口后，程序将在系统托盘继续运行"
        } else {
            "系统托盘暂不可用，关闭窗口将退出程序"
        };
        self.text((28, 552, 548, 24), footer, 13, false, SOFT, DT_LEFT);
    }

    fn button(&self, b: Button, app: &App, state: u32) {
        let selected = app.selected(b.id);
        let dim = state & ODS_DISABLED != 0 || !app.enabled(b.id);
        let pressed = state & ODS_SELECTED != 0;
        let base = if matches!(b.id, POWER | AUTO | QUIT | ADMIN | SETUP) {
            BACK
        } else {
            WHITE
        };
        self.block(0, 0, b.w + 1, b.h + 1, 0, base);
        let fill = match (dim, pressed, selected) {
            (true, _, true) => 0xe0e8e9,
            (true, _, _) => 0xf3f6f6,
            (_, true, _) => 0x075b54,
            (_, _, true) => GREEN,
            _ => LIGHT,
        };
        let text = if dim {
            0x829197
        } else if selected || pressed {
            WHITE
        } else {
            INK
        };
        match b.id {
            ADMIN => {
                if !dim {
                    self.block(0, 0, b.w, b.h, 8, if pressed { 0x075b54 } else { GREEN });
                    self.text((0, 0, b.w, b.h), b.text, 14, true, WHITE, DT_CENTER);
                }
            }
            POWER => {
                self.block(4, 4, 50, 26, 13, if selected { GREEN } else { 0x8b999f });
                self.block(if selected { 31 } else { 7 }, 7, 20, 20, 10, WHITE);
            }
            AUTO => {
                self.block(
                    4,
                    9,
                    18,
                    18,
                    4,
                    if dim {
                        0xd4dddd
                    } else if selected {
                        GREEN
                    } else {
                        0x97a5ad
                    },
                );
                if selected {
                    self.poly(
                        &[(7, 17), (9, 15), (12, 19), (18, 12), (20, 14), (12, 23)],
                        WHITE,
                    );
                } else {
                    self.block(5, 10, 16, 16, 3, WHITE);
                }
                self.text(
                    (31, 0, 148, b.h),
                    b.text,
                    14,
                    true,
                    if dim { SOFT } else { INK },
                    DT_LEFT,
                );
            }
            QUIT | SETUP => {
                self.block(0, 0, b.w, b.h, 8, if pressed { GREEN } else { 0xd4dfe2 });
                self.block(
                    1,
                    1,
                    b.w - 2,
                    b.h - 2,
                    7,
                    if pressed { GREEN } else { WHITE },
                );
                self.text((0, 0, b.w, b.h), b.text, 14, false, text, DT_CENTER);
            }
            FAN => {
                self.block(0, 0, b.w, b.h, 8, fill);
                let s = &app.settings.fan;
                self.text((14, 0, 147, b.h), s, 14, true, text, DT_LEFT);
                if let Some(rpm) = app.status.snapshot.fans.get(s) {
                    self.text(
                        (167, 0, 89, b.h),
                        &format!("{rpm} RPM"),
                        13,
                        false,
                        if pressed {
                            WHITE
                        } else if dim {
                            text
                        } else {
                            SOFT
                        },
                        DT_RIGHT,
                    );
                }
                self.poly(
                    &[
                        (267, 16),
                        (269, 15),
                        (274, 20),
                        (279, 15),
                        (281, 16),
                        (274, 23),
                    ],
                    text,
                );
            }
            _ => {
                self.block(0, 0, b.w, b.h, 8, fill);
                let label = if b.id == CLOCK_OR_POWER && app.settings.mode == Mode::Psu {
                    "功率  W"
                } else {
                    b.text
                };
                self.text((0, 0, b.w, b.h), label, 15, true, text, DT_CENTER);
            }
        }
        if state & ODS_FOCUS != 0 && state & ODS_NOFOCUSRECT == 0 {
            unsafe {
                DrawFocusRect(self.dc, &self.rect(3, 3, b.w - 6, b.h - 6));
            }
        }
    }
}

pub(super) fn window(hwnd: HWND, dc: HDC, a: &App) {
    let mut r = RECT::default();
    unsafe {
        GetClientRect(hwnd, &mut r);
    }
    buffered(hwnd, dc, r.right, r.bottom, |cv| cv.window(a));
}
pub(super) fn button_face(hwnd: HWND, di: &DRAWITEMSTRUCT, app: &App) {
    if let Some(b) = BUTTONS.iter().find(|b| b.id == di.CtlID as usize) {
        buffered(hwnd, di.hDC, di.rcItem.right, di.rcItem.bottom, |cv| {
            cv.button(*b, app, di.itemState)
        });
    }
}
