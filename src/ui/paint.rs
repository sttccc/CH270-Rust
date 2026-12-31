//! A small, DPI-scaled, double-buffered GDI view. Shared colours use RGB hex.
use super::*;
use windows_sys::Win32::UI::Controls::{ODS_DISABLED, ODS_FOCUS, ODS_NOFOCUSRECT, ODS_SELECTED};

use ch270::chassis::Drive;
use twin::Part;
pub(super) mod curve_monitor;
mod curve_plot;
mod fan_control;
mod fan_info;
pub(super) use fan_info::MENU_ORIGIN as FAN_MENU_ORIGIN;
mod airflow;
pub(super) use airflow::FlowMotion;
mod fans;
mod general;
pub(super) mod inspector;
mod names;
mod navigation;
mod sensors;
const BACK: u32 = 0xffffff;
const INK: u32 = 0x12292d;
const SOFT: u32 = 0x50676c;
const DIM: u32 = 0x76898c;
const TEAL: u32 = 0x007768;
const TINT: u32 = 0xe0faf4;
const EXHAUST: u32 = 0xb95718;
const EXHAUST_TINT: u32 = 0xffefe3;
const FILL: u32 = 0xf1f5f5;
const RULE: u32 = 0xdfe9e8;
const WARN: u32 = 0xa85b0e;

fn color(c: u32) -> u32 {
    c.swap_bytes() >> 8
}

// Reuse the window surface and typefaces while it is visible. Child
// buttons only repaint on interaction and use a temporary small surface.
pub(super) struct Surface {
    size: (i32, i32),
    canvas: Canvas,
    bitmap: HBITMAP,
    old: HGDIOBJ,
}

fn bitmap_info(w: i32, h: i32) -> BITMAPINFO {
    BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..Default::default()
        },
        ..Default::default()
    }
}

impl Surface {
    fn new(dc: HDC, w: i32, h: i32, dpi: u32, window: bool) -> Option<Self> {
        if w <= 0 || h <= 0 {
            return None;
        }
        unsafe {
            let mem = CreateCompatibleDC(dc);
            if mem.is_null() {
                return None;
            }
            // The model is already BGRX. Copy it directly into the reusable
            // window bitmap instead of converting it on every camera move.
            // Keep compatible bitmaps for controls and as a fallback.
            let mut bits = null_mut();
            let mut bitmap = null_mut();
            if window {
                bitmap = CreateDIBSection(
                    dc,
                    &bitmap_info(w, h),
                    DIB_RGB_COLORS,
                    &mut bits,
                    null_mut(),
                    0,
                );
            }
            let dib = if bitmap.is_null() {
                bitmap = CreateCompatibleBitmap(dc, w, h);
                None
            } else {
                (!bits.is_null()).then_some((bits.cast::<u32>(), w, h))
            };
            if bitmap.is_null() {
                DeleteDC(mem);
                return None;
            }
            let old = SelectObject(mem, bitmap);
            if old.is_null() {
                DeleteObject(bitmap);
                DeleteDC(mem);
                return None;
            }
            SetBkMode(mem, TRANSPARENT as i32);
            Some(Self {
                size: (w, h),
                canvas: Canvas {
                    dc: mem,
                    dpi,
                    dib,
                    fonts: Default::default(),
                    plot: Default::default(),
                    hints: Default::default(),
                },
                bitmap,
                old,
            })
        }
    }
    fn present(&self, target: HDC) {
        unsafe {
            BitBlt(
                target,
                0,
                0,
                self.size.0,
                self.size.1,
                self.canvas.dc,
                0,
                0,
                SRCCOPY,
            );
        }
    }
}
impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.canvas.dc, self.old);
            DeleteObject(self.bitmap);
            DeleteDC(self.canvas.dc);
            for (_, font) in self.canvas.fonts.get_mut().drain() {
                DeleteObject(font);
            }
        }
    }
}

struct Canvas {
    dc: HDC,
    dib: Option<(*mut u32, i32, i32)>,
    plot: RefCell<Option<curve_plot::PlotCache>>,
    dpi: u32,
    hints: RefCell<Vec<(RECT, String)>>,
    fonts: RefCell<std::collections::HashMap<(i32, bool, bool), HFONT>>,
}

impl Canvas {
    fn font(&self, sz: i32, bold: bool, latin: bool) -> HFONT {
        *self
            .fonts
            .borrow_mut()
            .entry((sz, bold, latin))
            .or_insert_with(|| unsafe {
                CreateFontW(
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
                    if latin {
                        w!("Segoe UI")
                    } else {
                        w!("Microsoft YaHei UI")
                    },
                )
            })
    }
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
            let font = self.font(sz, bold, text.is_ascii());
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

    fn line(&self, a: (i32, i32), b: (i32, i32), c: u32) {
        unsafe {
            let pen = SelectObject(self.dc, GetStockObject(DC_PEN));
            SetDCPenColor(self.dc, color(c));
            MoveToEx(self.dc, self.s(a.0), self.s(a.1), null_mut());
            LineTo(self.dc, self.s(b.0), self.s(b.1));
            SelectObject(self.dc, pen);
        }
    }

    // Keep motion legible at angles where the tower hides the real CPU rotor.
    fn fan_icon(&self, x: i32, y: i32, r: i32, angle: f32, tint: u32) {
        for i in 0..5 {
            let (sin, cos) = (angle + i as f32 * std::f32::consts::TAU / 5.).sin_cos();
            let points = [
                (0.11, 0.),
                (0.45, -0.21),
                (0.88, -0.06),
                (0.98, 0.18),
                (0.92, 0.42),
                (0.66, 0.49),
                (0.31, 0.18),
            ]
            .map(|(u, v)| {
                (
                    x + ((u * cos - v * sin) * r as f32).round() as i32,
                    y + ((u * sin + v * cos) * r as f32).round() as i32,
                )
            });
            self.poly(&points, tint);
        }
        self.block(x - 3, y - 3, 6, 6, 3, tint);
        self.block(x - 1, y - 1, 2, 2, 1, BACK);
    }

    fn window(&self, a: &App) {
        if a.panel != Panel::Curves {
            self.plot.borrow_mut().take();
        }
        // The model fills the entire centre of the client area.
        self.block(0, 0, WIDTH + 2, twin::TOP, 0, BACK);
        self.block(0, HEIGHT - 52, WIDTH + 2, 54, 0, BACK);
        self.block(0, twin::TOP - 1, WIDTH, 1, 0, RULE);
        for (x, h) in [(29, 12), (38, 23), (47, 17)] {
            self.block(x, 41 - h, 5, h, 1, ACCENT);
        }
        self.block(28, 45, 25, 3, 1, INK);
        self.text(
            (67, 0, 178, twin::TOP),
            "CH270 DIGITAL",
            22,
            true,
            INK,
            DT_LEFT,
        );

        let w = self.s(twin::WIDTH) as usize;
        let h = (self.s(twin::TOP + twin::HEIGHT) - self.s(twin::TOP)) as usize;
        a.view.draw(
            w,
            h,
            a.panel.sheet().then_some(PANEL.left / 2),
            twin::display(&a.settings, &a.status.snapshot),
            |image| {
                let flows = airflow::Flows::new(a, image);
                self.model(image, flows.as_ref());
                if !a.panel.sheet() && a.view.labels_visible() {
                    self.labels(a, image);
                }
                if !a.panel.sheet() && !a.view.animating() {
                    match a.view.selected {
                        Part::Cpu => self.cpu_labels(a, image),
                        Part::Board | Part::Storage => self.board_labels(a, image),
                        Part::Gpu if a.view.pcb() => self.pcb_labels(a, image),
                        Part::Gpu => self.gpu_labels(a, image),
                        _ => {}
                    }
                    if a.panel == Panel::Closed && a.view.active_fan.is_none() {
                        self.fan_hover(a, image);
                    }
                }
            },
        );
        self.block(0, HEIGHT - 52, WIDTH, 1, 0, RULE);
        if a.panel.sheet() {
            let (width, hint) = match a.panel {
                Panel::Fans => (278, "点风扇选中  ·  拖动旋转  ·  滚轮缩放"),
                Panel::Sources | Panel::Points => (268, "点击空白处或按 Esc 返回"),
                _ => (PANEL.left, "点部件查看详情    ·    点击空白处或按 Esc 返回"),
            };
            self.text(
                (0, HEIGHT - 51, width, 51),
                hint,
                13,
                false,
                SOFT,
                DT_CENTER,
            );
            self.sheet(PANEL);
            match a.panel {
                Panel::General => self.general(a),
                Panel::Names => self.name_sheet(a),
                Panel::Sources | Panel::Points => self.sensor_sheet(a),
                Panel::Base => self.base(a),
                Panel::Fans => self.fan_layout(a),
                Panel::Dynamics => self.dynamics(a),
                Panel::FanControl => self.fan_control(a),
                Panel::Curves => self.curve_plot(a),
                Panel::History => {
                    self.chassis_tabs("只读监测");
                    self.curve_monitor(a);
                    self.block(500, 671, 408, 1, 0, RULE);
                }
                Panel::Closed | Panel::View => unreachable!(),
            }
        } else {
            self.detail(a);
            if let Some(drive) = a.view.active_fan {
                self.fan_detail(a, drive);
            } else if let Some((part, shift)) = a.view.inspector_pose() {
                unsafe {
                    let saved = SaveDC(self.dc);
                    if saved != 0 {
                        SetViewportOrgEx(self.dc, self.s(shift), 0, null_mut());
                        self.inspector(a, part);
                        RestoreDC(self.dc, saved);
                    }
                }
            }
            if a.panel == Panel::View {
                self.view_menu(a);
            }
        }
    }

    fn model(&self, image: &twin::Image, flows: Option<&airflow::Flows>) {
        let (w, h) = (image.width as i32, image.height as i32);
        let y = self.s(twin::TOP);
        if let Some((pixels, width, height)) = self.dib
            && w == width
            && y >= 0
            && y + h <= height
            && image.pixels.len() == image.width * image.height
        {
            // The 32-bit top-down DIB has exactly width * 4 bytes per row.
            // Finish any queued GDI work before touching the selected bitmap.
            // This canvas and the allocation are owned by the UI thread until
            // Surface::drop restores the old bitmap.
            let frame = unsafe {
                GdiFlush();
                std::slice::from_raw_parts_mut(
                    pixels.add(y as usize * image.width),
                    image.pixels.len(),
                )
            };
            frame.copy_from_slice(&image.pixels);
            if let Some(flows) = flows {
                flows.draw(image, frame);
            }
            return;
        }
        let mut frame = std::borrow::Cow::Borrowed(image.pixels.as_slice());
        if let Some(flows) = flows {
            flows.draw(image, frame.to_mut());
        }
        let bitmap = bitmap_info(w, h);
        unsafe {
            SetDIBitsToDevice(
                self.dc,
                0,
                self.s(twin::TOP),
                w as u32,
                h as u32,
                0,
                0,
                0,
                h as u32,
                frame.as_ptr().cast(),
                &bitmap,
                DIB_RGB_COLORS,
            );
        }
    }
    fn board_labels(&self, a: &App, image: &twin::Image) {
        self.block(36, 80, 518, 28, 6, BACK);
        self.name_text(
            (46, 80, 306, 28),
            "参考模型  ·  MPG B850M EDGE TI MAX WIFI",
            14,
            true,
            TEAL,
            DT_LEFT,
        );
        let snap = &a.status.snapshot;
        let board = a.view.selected == Part::Board;
        let title = if board {
            format!(
                "系统温度   {}",
                inspector::temp(&a.settings, snap.board.system_c)
            )
        } else {
            "mATX   /   243.84 × 243.84 mm".into()
        };
        self.text((350, 80, 194, 28), &title, 13, false, SOFT, DT_RIGHT);
        for &(text, x, y) in &image.board_tags {
            if board && text == "B850" && image.board_pins[2].is_some() {
                continue;
            }
            let y = y + twin::TOP;
            if y < 120 {
                continue;
            }
            let slot = twin::slot_index(text);
            let key = slot.and_then(|i| a.settings.dynamics.slots[i].as_ref());
            let index = key.and_then(|k| a.status.snapshot.disk_index(k));
            let selected = a.view.selected == Part::Storage && index == Some(a.disk_index);
            let fill = if selected {
                TEAL
            } else if key.is_some() {
                0x195c62
            } else if slot.is_some() {
                SOFT
            } else {
                INK
            };
            if selected {
                self.block(x - 25, y - 16, 50, 32, 8, ACCENT);
                self.block(x - 23, y - 14, 46, 28, 6, BACK);
            }
            self.block(x - 20, y - 11, 40, 22, 5, fill);
            self.text((x - 20, y - 11, 40, 22), text, 12, true, BACK, DT_CENTER);
            if let Some(disk) = key {
                let caption = if let Some(i) = index {
                    let temp = a.status.snapshot.disks[i].temp_c;
                    temp.map_or_else(
                        || format!("硬盘 {}", i + 1),
                        |c| format!("{} {}", a.settings.unit.display(c), a.settings.unit.label()),
                    )
                } else {
                    "未检测".to_owned()
                };
                if let Some(name) = a.settings.names.get(&NameKey::Disk(disk.clone())) {
                    // Three adjacent M.2 pins have only 53 logical pixels each.
                    self.block(x - 25, y + 17, 50, 40, 5, TINT);
                    self.name_text((x - 23, y + 17, 46, 20), name, 13, true, INK, DT_CENTER);
                    self.text(
                        (x - 25, y + 37, 50, 18),
                        &caption,
                        12,
                        true,
                        TEAL,
                        DT_CENTER,
                    );
                    continue;
                }
                self.block(x - 25, y + 17, 50, 20, 4, TINT);
                self.text(
                    (x - 25, y + 17, 50, 20),
                    &caption,
                    12,
                    true,
                    TEAL,
                    DT_CENTER,
                );
            }
        }
        if board {
            self.board_temperatures(a, image);
        }
    }
    fn board_temperatures(&self, a: &App, image: &twin::Image) {
        let snap = &a.status.snapshot;
        let s = &a.settings;
        let b = &snap.board;
        let cpu = match b.cpu_c {
            Some(value) => ("CPU · 主板", Some(value)),
            None => ("CPU · 封装", snap.cpu.map(|m| m.temp_c)),
        };
        let channels = [
            cpu,
            ("供电 MOS", b.vrm_c),
            ("B850", b.chipset_c),
            (
                "内存最高",
                snap.memory.temps_c.iter().copied().reduce(f32::max),
            ),
        ];
        for ((title, value), pin) in channels.into_iter().zip(image.board_pins) {
            let Some((x, v)) = pin else { continue };
            let y = v + twin::TOP;
            let tint = value
                .filter(|_| s.dynamics.thermal)
                .map_or(0x9eb4b7, twin::thermal_color);
            self.block(x - 49, y - 24, 98, 48, 9, BACK);
            self.block(x - 48, y - 23, 96, 46, 8, INK);
            self.block(x - 39, y - 14, 7, 7, 4, tint);
            self.text((x - 28, y - 21, 73, 21), title, 12, true, 0xc5dbdd, DT_LEFT);
            self.text(
                (x - 45, y - 3, 90, 25),
                &inspector::temp(s, value),
                17,
                true,
                if value.is_some() { BACK } else { 0x9eb4b7 },
                DT_CENTER,
            );
        }
    }
    fn labels(&self, a: &App, image: &twin::Image) {
        let snap = &a.status.snapshot;
        let s = &a.settings;
        let angle = image.angle;
        let menu = (a.panel == Panel::View).then_some(VIEW_MENU.bottom);
        for (i, tag) in image.placed_labels(menu).enumerate() {
            let (x, top) = tag.pos;
            let part = tag.part;
            let custom = match part {
                Part::Cpu => s.names.get(&NameKey::Cpu),
                Part::Gpu => s.names.get(&NameKey::Gpu),
                Part::Fan => s.names.get(&NameKey::CpuFan),
                Part::Top | Part::Side => {
                    tag.slot.and_then(|slot| s.names.get(&NameKey::Fan(slot)))
                }
                _ => None,
            };
            let name = match part {
                Part::Cpu => "CPU   处理器",
                Part::Gpu => "GPU   显卡",
                Part::Side | Part::Top => tag.slot.unwrap().name(),
                Part::Psu => "PSU   电源",
                _ => "FAN   风扇",
            };
            let focus = a.view.selected == part;
            let right = x > twin::WIDTH / 2;
            let y = top + twin::TOP;
            let start = if right { x - 4 } else { x + 136 };
            let mid = y + 14;
            if let Some((px, py)) = image.anchors[i] {
                let py = py + twin::TOP;
                let sign = if right { -1 } else { 1 };
                if (px - start) * sign > 16
                    && (twin::TOP + 6..twin::TOP + twin::HEIGHT - 6).contains(&py)
                {
                    let elbow = px - sign * (py - mid).abs().min((px - start).abs() / 2);
                    let line = if focus { TEAL } else { 0x6ca8a1 };
                    self.line((start, mid), (elbow, mid), line);
                    self.line((elbow, mid), (px, py), line);
                    self.block(px - 5, py - 5, 10, 10, 5, TEAL);
                    self.block(px - 4, py - 4, 8, 8, 4, BACK);
                    self.block(px - 2, py - 2, 4, 4, 2, TEAL);
                }
            }
            if focus || a.view.exploded() || !a.view.centered() {
                self.block(
                    x - 9,
                    y - 6,
                    146,
                    if part == Part::Psu && angle == twin::Angle::Orbit {
                        68
                    } else if matches!(part, Part::Cpu | Part::Gpu) && s.dynamics.thermal {
                        103
                    } else {
                        92
                    },
                    7,
                    if focus { TINT } else { BACK },
                );
            }
            // Keep the entire four-line label within the same hit box.
            let header = if custom.is_some() { 20 } else { 27 };
            self.block(x, y + (header - 13) / 2, 3, 14, 1, ACCENT);
            let icon = part == Part::Fan || (part == Part::Psu && angle == twin::Angle::Orbit);
            self.name_text(
                (x + 12, y, if icon { 86 } else { 120 }, header),
                name,
                14,
                true,
                TEAL,
                DT_LEFT,
            );
            let (value_top, value_height, caption_top) = if let Some(alias) = custom {
                self.name_text((x, y + 20, 132, 19), alias, 15, true, INK, DT_LEFT);
                (37, 30, 64)
            } else {
                (23, 37, 59)
            };
            let label = |v: String, unit: &str, caption: String| {
                let ww = if unit == "RPM" {
                    81
                } else if v.len() > 2 {
                    58
                } else {
                    39
                };
                self.text(
                    (x, y + value_top, ww + 2, value_height),
                    &v,
                    28,
                    true,
                    INK,
                    DT_LEFT,
                );
                self.text(
                    (x + ww, y + value_top + 6, 50, value_height - 7),
                    unit,
                    14,
                    true,
                    TEAL,
                    DT_LEFT,
                );
                self.text(
                    (x, y + caption_top, 132, 80 - caption_top),
                    &caption,
                    13,
                    false,
                    SOFT,
                    DT_LEFT,
                );
            };
            match part {
                Part::Psu if angle != twin::Angle::Orbit => {
                    let ch270::chassis::V(w, h, d) = ch270::chassis::PSU_SIZE;
                    let dims = if angle == twin::Angle::Top {
                        format!("{w} × {d} mm")
                    } else {
                        format!("{d} × {h} mm")
                    };
                    self.name_text(
                        (x, y + 23, 132, 37),
                        s.names.get(&NameKey::Psu).unwrap_or("ATX"),
                        23,
                        true,
                        INK,
                        DT_LEFT,
                    );
                    self.text((x, y + 59, 132, 21), &dims, 14, false, SOFT, DT_LEFT);
                }
                Part::Side | Part::Top => {
                    let slot = tag.slot.unwrap();
                    let spec = s.dynamics.fans.positions[slot as usize];
                    let size = s.dynamics.fans.diameter(slot);
                    if let Some(header) = s.dynamics.header(slot) {
                        label(
                            snap.fans
                                .get(header)
                                .map_or_else(|| "--".into(), u16::to_string),
                            "RPM",
                            format!("{size} mm  ·  {}", spec.flow()),
                        );
                    } else {
                        label(
                            size.to_string(),
                            "mm",
                            format!("{}  {}  ·  {}", spec.blade(), spec.mount(), spec.flow()),
                        );
                    }
                }
                Part::Psu => {
                    self.fan_icon(x + 112, y + 13, 11, a.view.fan_phase(Drive::Psu), TEAL);
                    if let Some(psu) = s.names.get(&NameKey::Psu) {
                        self.name_text((x, y + 25, 132, 21), psu, 15, true, INK, DT_LEFT);
                        self.text((x, y + 44, 132, 18), "风扇示意", 12, false, SOFT, DT_LEFT);
                    } else {
                        self.text(
                            (x, y + 29, 132, 26),
                            "ATX  ·  风扇示意",
                            13,
                            false,
                            SOFT,
                            DT_LEFT,
                        );
                    }
                }
                Part::Fan => {
                    let rpm = snap.fans.get(&s.fan);
                    self.fan_icon(
                        x + 112,
                        y + header / 2,
                        11,
                        a.view.fan_phase(Drive::Cpu),
                        if rpm.is_some_and(|n| *n > 0) {
                            TEAL
                        } else {
                            DIM
                        },
                    );
                    label(
                        rpm.map_or("--".into(), u16::to_string),
                        "RPM",
                        format!("接口  {}", s.fan),
                    );
                }
                _ => {
                    let m = if part == Part::Cpu {
                        snap.cpu
                    } else {
                        snap.gpu
                    };
                    let temp = m
                        .map(|v| s.unit.display(v.temp_c).to_string())
                        .unwrap_or("--".into());
                    let caption = m
                        .map(|v| format!("{} W   /   {}%", v.watts, v.usage))
                        .unwrap_or("暂无读数".into());
                    label(temp, s.unit.label(), caption);
                    if s.dynamics.thermal
                        && let Some(v) = m
                    {
                        let tint = twin::thermal_color(v.temp_c);
                        let len = (((v.temp_c - 30.) / 60.).clamp(0., 1.) * 114.).round() as i32;
                        self.block(x, y + 85, 118, 3, 1, RULE);
                        self.block(x, y + 85, len + 4, 3, 1, tint);
                        self.block(x + len - 1, y + 83, 7, 7, 3, tint);
                    }
                }
            }
        }
    }
    fn detail(&self, a: &App) {
        if a.view.active_fan.is_some() {
            self.block(28, HEIGHT - 34, 3, 16, 1, ACCENT);
            self.text(
                (42, HEIGHT - 51, 100, 51),
                "风扇详情",
                14,
                true,
                TEAL,
                DT_LEFT,
            );
            self.text(
                (152, HEIGHT - 51, 432, 51),
                "拖动旋转    /    滚轮缩放    /    左右方向键切换风扇",
                13,
                false,
                SOFT,
                DT_LEFT,
            );
            self.text(
                (602, HEIGHT - 51, 130, 51),
                "空白处 / Esc 返回",
                12,
                false,
                SOFT,
                DT_RIGHT,
            );
            return;
        }
        if let Some((previous, t)) = a.view.detail_slide() {
            // Keep both live rows clipped to the status strip while one
            // slides out and its successor slides in from below.
            let shift = (51. * t).round() as i32;
            for (part, dy) in [(previous, -shift), (a.view.selected, 51 - shift)] {
                unsafe {
                    let saved = SaveDC(self.dc);
                    if saved == 0 {
                        continue;
                    }
                    IntersectClipRect(self.dc, 0, self.s(HEIGHT - 51), self.s(752), self.s(HEIGHT));
                    SetViewportOrgEx(self.dc, 0, self.s(dy.abs()) * dy.signum(), null_mut());
                    self.detail_row(a, part);
                    RestoreDC(self.dc, saved);
                }
            }
        } else {
            self.detail_row(a, a.view.selected);
        }
    }
    fn detail_row(&self, a: &App, p: Part) {
        let snap = &a.status.snapshot;
        let s = &a.settings;
        let line = match p {
            Part::Empty | Part::Display => {
                let (status, tint) = Self::connection(a);
                self.block(29, HEIGHT - 30, 8, 8, 4, tint);
                self.text((47, HEIGHT - 51, 220, 51), &status, 13, true, SOFT, DT_LEFT);
                self.text(
                    (260, HEIGHT - 51, 440, 51),
                    "拖动旋转    ·    右键平移    ·    滚轮缩放    ·    单击部件或 F4 查看详情",
                    13,
                    false,
                    SOFT,
                    DT_CENTER,
                );
                return;
            }
            Part::Case => "296 × 225 × 486 mm     /     玻璃侧板".to_string(),
            Part::Gpu if a.view.pcb() => {
                "拖动旋转 PCB    /    滚轮缩放    /    横线表示暂无读数".into()
            }
            Part::Cpu if a.view.delidded() => {
                "拖动旋转裸片    /    滚轮缩放    /    横线表示暂无读数".into()
            }
            Part::Gpu => "拖动旋转整卡    /    滚轮缩放    /    横线表示暂无读数".into(),
            Part::Cpu | Part::CpuLid | Part::CpuPackage | Part::GpuPcb => {
                let m = if p.selection() == Part::Cpu {
                    snap.cpu
                } else {
                    snap.gpu
                };
                m.map(|v| {
                    let mhz = if v.mhz == 0 {
                        "--".into()
                    } else {
                        v.mhz.to_string()
                    };
                    format!(
                        "{} {}     /     {} W     /     {}%     /     {} MHz",
                        s.unit.display(v.temp_c),
                        s.unit.label(),
                        v.watts,
                        v.usage,
                        mhz
                    )
                })
                .unwrap_or("当前采集来源没有完整读数".into())
            }
            Part::Fan => match snap.fans.get(&s.fan) {
                Some(f) => format!("所选接口  {}     /     {f} RPM", s.fan),
                None => format!("所选接口  {} 暂无转速读数", s.fan),
            },
            Part::Psu => "参考模型 PQ650P    /    150 × 140 × 86 mm    /    风扇示意".into(),
            Part::Top | Part::Side | Part::Bottom => {
                let slots: &[FanSlot] = match p {
                    Part::Top => &FanSlot::TOP,
                    Part::Side => &FanSlot::SIDE,
                    _ => &[FanSlot::Bottom],
                };
                let mut values = vec![];
                let d = &s.dynamics;
                for &slot in slots {
                    if !d.fans.installed(slot) {
                        continue;
                    }
                    let spec = d.fans.positions[slot as usize];
                    let rpm = match d.header(slot) {
                        Some(name) => snap
                            .fans
                            .get(name)
                            .map_or("暂无读数".into(), |n| format!("{n} RPM")),
                        None => "未绑定".into(),
                    };
                    let pos = match slot {
                        FanSlot::Bottom => "120 mm".to_string(),
                        _ => slot.name().chars().last().unwrap().to_string(),
                    };
                    let pos = if slot == FanSlot::Bottom {
                        &pos
                    } else {
                        s.names.get(&NameKey::Fan(slot)).unwrap_or(&pos)
                    };
                    values.push(format!("{pos} {}  {rpm}", spec.flow()));
                }
                if values.len() < 3 {
                    values.push("F3 绑定接口".into())
                }
                values.join("   /   ")
            }
            Part::Memory => "系统物理内存    /    双条布局为模型示意".into(),
            Part::Storage => "M2_1、M2_2 直连 CPU    /    M2_3、M2_4 连接 B850 芯片组".into(),
            Part::Board => "后置 I/O 朝下    /    4 个 DDR5 插槽    /    4 个 M.2 插槽".into(),
        };
        self.block(28, HEIGHT - 34, 3, 16, 1, ACCENT);
        let name_key = match p {
            Part::Psu => Some(NameKey::Psu),
            Part::Fan => Some(NameKey::CpuFan),
            Part::Bottom => Some(NameKey::Fan(FanSlot::Bottom)),
            _ => a.detail_key(p),
        };
        let title = name_key
            .as_ref()
            .and_then(|k| s.names.get(k))
            .unwrap_or(p.label());
        self.name_text((42, HEIGHT - 51, 113, 51), title, 14, true, TEAL, DT_LEFT);
        if matches!(p, Part::Cpu | Part::Fan)
            && let Some(cooler) = s.names.get(&NameKey::Cooler)
        {
            self.name_text(
                (165, HEIGHT - 50, 452, 24),
                &format!("散热器   {cooler}"),
                14,
                true,
                INK,
                DT_LEFT,
            );
            self.name_text((165, HEIGHT - 27, 452, 24), &line, 13, false, SOFT, DT_LEFT);
        } else {
            self.name_text((165, HEIGHT - 51, 452, 51), &line, 14, false, INK, DT_LEFT);
        }
        self.text(
            (623, HEIGHT - 51, 109, 51),
            if p == Part::Gpu && a.view.pcb() {
                "Esc 返回整卡"
            } else {
                "空白处 / Esc 返回"
            },
            12,
            false,
            SOFT,
            DT_RIGHT,
        );
    }

    fn digit(&self, x: i32, y: i32, ch: u8) {
        let mask = twin::segments(ch);
        for (i, dx, dy, h) in [
            (0, 0, 0, true),
            (1, 14, 1, false),
            (2, 14, 15, false),
            (3, 0, 28, true),
            (4, 0, 15, false),
            (5, 0, 1, false),
            (6, 0, 14, true),
        ] {
            let color = if mask & (1 << i) != 0 {
                0xf0fffc
            } else {
                0x213e40
            };
            let (l, t) = (x + dx, y + dy);
            if h {
                self.poly(
                    &[
                        (l + 1, t + 1),
                        (l + 3, t),
                        (l + 14, t),
                        (l + 16, t + 1),
                        (l + 14, t + 3),
                        (l + 3, t + 3),
                    ],
                    color,
                )
            } else {
                self.poly(
                    &[
                        (l + 1, t + 1),
                        (l + 3, t + 3),
                        (l + 3, t + 12),
                        (l + 1, t + 14),
                        (l, t + 12),
                        (l, t + 3),
                    ],
                    color,
                )
            }
        }
    }
    fn connection(a: &App) -> (String, u32) {
        let source = a
            .status
            .active
            .unwrap_or_else(|| a.settings.source_for(a.settings.display_group()))
            .label();
        let warning = a.display_hint().0 == "warn";
        let output = match &a.status.output {
            _ if a.preview => "只读预览",
            Output::Active if warning => "请检查读数",
            Output::Active if a.settings.enabled => "底座已连接",
            Output::Active => "底座已熄屏",
            Output::Starting => "正在连接",
            Output::Unavailable(_) => "底座未连接",
            Output::Vendor => "原厂运行中",
            Output::Preview => "只读预览",
        };
        (
            format!("{source}   ·   {output}"),
            if warning { WARN } else { TEAL },
        )
    }

    fn readings(&self, a: &App) {
        let s = &a.settings;
        self.block(500, 158, 408, 110, 12, 0x122e31);
        let field = match s.page() {
            Page::CpuFan | Page::PsuFan => "转速",
            Page::PsuPower => "输出功率",
            _ => "频率",
        };
        let cells = [
            ("温度", s.unit.label()),
            ("功耗", "W"),
            ("占用率", "%"),
            (field, s.page().last_unit()),
        ];
        let values = twin::readings(s, &a.status.snapshot);
        // Leave room for a four-digit wattage and four digits plus RPM/MHz.
        let bounds = [500, 588, 696, 782, 908];
        for (i, (label, unit)) in cells.iter().enumerate() {
            let x = bounds[i];
            let w = bounds[i + 1] - x;
            if i > 0 {
                self.block(x, 181, 1, 64, 0, 0x305153);
            }
            self.text((x, 173, w, 23), label, 13, false, 0xbbd6d4, DT_CENTER);
            let digits = if s.enabled {
                values[i].map_or("--".into(), |v| v.min(9999).to_string())
            } else {
                "  ".into()
            };
            let num = 21 * digits.len() as i32;
            let unit_w = if matches!(*unit, "RPM" | "MHz") {
                34
            } else {
                17
            };
            let start = x + (w - num - unit_w) / 2;
            for (j, b) in digits.bytes().enumerate() {
                self.digit(start + 21 * j as i32, 211, b);
            }
            self.text(
                (start + num, 220, unit_w + 2, 25),
                unit,
                13,
                true,
                if s.enabled { 0x53e8c7 } else { DIM },
                DT_LEFT,
            );
        }
    }

    fn sheet(&self, bounds: RECT) {
        let (x, y) = (bounds.left, bounds.top);
        let (w, h) = (bounds.right - x, bounds.bottom - y);
        // Soft edge on the floating white sheet.
        for (pad, tint) in [
            (14, 0xf8fbfb),
            (10, 0xf1f6f5),
            (7, 0xebf1f0),
            (4, 0xe3ecea),
            (1, 0xd8e5e3),
        ] {
            self.block(
                x - pad,
                y - pad / 2,
                w + 2 * pad,
                h + 2 * pad,
                18 + pad,
                tint,
            );
        }
        self.block(x, y, w, h, 18, BACK);
    }

    fn base(&self, a: &App) {
        self.text((500, 90, 106, 44), "底座显示", 20, true, INK, DT_LEFT);
        let mode = if a.settings.enabled {
            a.settings.mode.label()
        } else {
            "已熄屏"
        };
        self.block(598, 100, 62, 24, 6, TINT);
        self.text((598, 100, 62, 24), mode, 13, true, TEAL, DT_CENTER);
        self.text((692, 93, 100, 38), "数显开关", 14, false, SOFT, DT_RIGHT);
        self.block(866, 102, 1, 20, 0, RULE);
        self.block(500, 140, 408, 1, 0, RULE);
        self.readings(a);

        for (y, title, enabled) in [
            (286, "显示模式", true),
            (372, "温度单位", true),
            (458, "第四栏固定显示", a.enabled(RPM)),
            (544, "CPU 风扇接口", a.enabled(FAN)),
        ] {
            self.text(
                (500, y, 190, 37),
                title,
                15,
                true,
                if enabled { INK } else { DIM },
                DT_LEFT,
            );
        }
        if a.settings.mode == Mode::Gpu {
            self.text(
                (654, 458, 254, 37),
                "显卡页固定显示频率",
                13,
                false,
                SOFT,
                DT_RIGHT,
            );
        }
        let tip = match a.settings.page() {
            Page::CpuFan if a.status.snapshot.fans.is_empty() => "暂无可用的风扇接口",
            Page::CpuFan => "选择底座显示的转速来源",
            _ => "仅在 CPU 转速模式下可选",
        };
        let tip = if a.enabled(FAN) {
            a.settings.names.get(&NameKey::CpuFan).unwrap_or(tip)
        } else {
            tip
        };
        self.name_text((696, 544, 212, 37), tip, 13, false, SOFT, DT_RIGHT);
        self.block(500, 671, 408, 1, 0, RULE);
        let (level, detail) = a.display_hint();
        let (status, tint) = match &a.status.output {
            _ if a.preview => ("仅预览，不写入底座或保存设置", SOFT),
            Output::Vendor => ("退出原厂程序后将自动接管底座", SOFT),
            Output::Active if !a.settings.enabled => ("底座已熄屏，硬件监测继续运行", SOFT),
            _ if a.status.sensor_issue.is_some() => ("读数异常，请在“设置”中检查数据来源", WARN),
            Output::Active if level == "ok" => ("已连接，正在同步实时读数", TEAL),
            _ => (detail.as_str(), if level == "warn" { WARN } else { SOFT }),
        };
        if status.chars().count() > 21 {
            self.wrap(500, 682, 312, 46, status, tint);
        } else {
            self.text((500, 683, 312, 38), status, 13, false, tint, DT_LEFT);
        }
    }

    fn dynamics(&self, a: &App) {
        let s = &a.settings;
        let snap = &a.status.snapshot;
        let mut sources = a.status.snapshot.groups.iter().filter_map(|g| g.source);
        let source = match sources.next() {
            Some(first) if sources.any(|s| s != first) => "多来源",
            Some(first) => first.label(),
            None => "等待采样",
        };
        self.chassis_tabs(source);
        for y in [282, 671] {
            self.block(500, y, 408, 1, 0, RULE);
        }
        self.text((500, 147, 100, 34), "温度着色", 16, true, INK, DT_LEFT);
        self.text(
            (610, 147, 225, 34),
            "按各区域的实测温度着色",
            13,
            false,
            SOFT,
            DT_RIGHT,
        );
        let thermal = s.dynamics.thermal;
        let temp = |c| format!("{} {}", s.unit.display(c), s.unit.label());
        for (i, (name, c)) in [
            ("CPU", snap.cpu.map(|m| m.temp_c)),
            ("GPU", snap.gpu.map(|m| m.temp_c)),
            ("显存", snap.gpu_detail.vram_c),
            ("供电", snap.board.vrm_c),
            ("芯片组", snap.board.chipset_c),
            ("内存", snap.memory.temps_c.iter().copied().reduce(f32::max)),
        ]
        .into_iter()
        .enumerate()
        {
            let x = 500 + (i as i32 % 3) * 138;
            let y = 184 + (i as i32 / 3) * 30;
            let col = c.map(twin::thermal_color).filter(|_| thermal);
            self.block(x, y, 132, 27, 6, FILL);
            self.block(x + 9, y + 10, 8, 8, 4, col.unwrap_or(0xb9c7c8));
            self.text((x + 23, y, 46, 27), name, 13, true, SOFT, DT_LEFT);
            let t = c.map_or_else(|| "—".to_owned(), temp);
            self.text((x + 63, y, 61, 27), &t, 14, true, INK, DT_RIGHT);
        }
        for i in 0..102 {
            let col = if thermal {
                twin::thermal_color(30. + 60. * i as f32 / 101.)
            } else {
                RULE
            };
            self.block(500 + i * 4, 248, 4, 5, 0, col);
        }
        for (x, c, align) in [
            (500, 30., DT_LEFT),
            (596, 50., DT_CENTER),
            (732, 70., DT_CENTER),
            (828, 90., DT_RIGHT),
        ] {
            self.text((x, 254, 80, 25), &temp(c), 12, false, SOFT, align);
        }
        self.text((500, 288, 100, 34), "风扇动画", 16, true, INK, DT_LEFT);
        let note = if !a.view.motion_allowed() {
            "Windows 动画效果已关闭"
        } else if s.dynamics.spin {
            "实测转速慢放，电源风扇为示意"
        } else {
            "动画已暂停，读数继续更新"
        };
        self.text((610, 288, 225, 34), note, 13, false, SOFT, DT_RIGHT);
        for (i, (name, drive, rpm)) in [
            ("CPU", Drive::Cpu, snap.fans.get(&s.fan).copied()),
            ("GPU 1", Drive::Gpu(0), snap.gpu_detail.rpm[0]),
            ("GPU 2", Drive::Gpu(1), snap.gpu_detail.rpm[1]),
            ("GPU 3", Drive::Gpu(2), snap.gpu_detail.rpm[2]),
        ]
        .into_iter()
        .enumerate()
        {
            let x = 500 + i as i32 * 104;
            self.block(x, 329, 96, 57, 9, FILL);
            let name = if i == 0 {
                s.names.get(&NameKey::CpuFan).unwrap_or(name)
            } else {
                name
            };
            self.name_text((x + 4, 332, 65, 24), name, 13, true, SOFT, DT_LEFT);
            self.fan_icon(
                x + 81,
                345,
                11,
                a.view.fan_phase(drive),
                if rpm.is_some_and(|n| n > 0) {
                    TEAL
                } else {
                    0xb4c5c5
                },
            );
            let text = match rpm {
                Some(0) => "0 RPM".into(),
                Some(n) => format!("{n} RPM"),
                None => "暂无读数".into(),
            };
            self.text(
                (x + 5, 354, 86, 29),
                &text,
                14,
                true,
                if rpm.is_some() { INK } else { DIM },
                DT_CENTER,
            );
        }
        for (i, slot) in FanSlot::ORDER.into_iter().enumerate() {
            let y = 394 + 40 * i as i32;
            let active = s.dynamics.fans.installed(slot);
            let ink = if active { INK } else { DIM };
            if let Some(name) = s.names.get(&NameKey::Fan(slot)) {
                self.name_text((500, y - 1, 108, 19), name, 14, true, ink, DT_LEFT);
                self.text((500, y + 17, 60, 18), slot.name(), 12, false, SOFT, DT_LEFT);
            } else {
                self.text((500, y, 60, 35), slot.name(), 14, true, ink, DT_LEFT);
            }
            if active {
                let fan = s.dynamics.fans.positions[slot as usize];
                let (ty, h) = if s.names.get(&NameKey::Fan(slot)).is_some() {
                    (y + 17, 18)
                } else {
                    (y, 35)
                };
                self.text(
                    (562, ty, 50, h),
                    fan.flow(),
                    12,
                    true,
                    if fan.intake() { TEAL } else { EXHAUST },
                    DT_LEFT,
                );
            }
        }
        let help = if snap.fans.is_empty() {
            "未读到主板风扇。请在“设置”中检查数据来源和权限。"
        } else {
            "按实际接线选择接口。共用分线器的风扇可绑定同一接口。"
        };
        self.wrap(500, 635, 408, 36, help, SOFT);
        self.text(
            (500, 683, 315, 38),
            if a.preview {
                "仅在本次预览中生效"
            } else {
                "自动保存，不改变实际风扇转速"
            },
            13,
            false,
            SOFT,
            DT_LEFT,
        );
    }

    fn wrap(&self, x: i32, y: i32, w: i32, h: i32, text: &str, tint: u32) {
        let mut rect = self.rect(x, y, w, h);
        unsafe {
            let font = self.font(13, false, false);
            let prev = SelectObject(self.dc, font);
            SetTextColor(self.dc, color(tint));
            DrawTextW(
                self.dc,
                wide(text).as_ptr(),
                -1,
                &mut rect,
                DT_LEFT | DT_WORDBREAK | DT_END_ELLIPSIS | DT_NOPREFIX,
            );
            SelectObject(self.dc, prev);
        }
    }

    fn button(&self, b: Button, app: &App, state: u32) {
        let selected = app.selected(b.id);
        let dim = state & ODS_DISABLED != 0 || !app.enabled(b.id);
        let pressed = state & ODS_SELECTED != 0;
        let tool = matches!(b.id, TOP_VIEW | LEFT_VIEW | RESET);
        self.block(0, 0, b.w + 2, b.h + 2, 0, BACK);
        let (fill, text) = if dim {
            if selected {
                (0xe0eeeb, 0x52716d)
            } else {
                (0xf5f7f7, DIM)
            }
        } else if pressed {
            (0x9deedc, INK)
        } else if b.id == DONE {
            (ACCENT, 0x062f2a)
        } else if selected {
            (TINT, TEAL)
        } else {
            (FILL, INK)
        };
        match b.id {
            NAME_FIRST..=NAME_LAST => self.name_button(b, app, pressed),
            OPEN_VIEW | OPEN_CHASSIS | OPEN_GENERAL => self.nav_button(b, selected, pressed),
            MONITOR | EDIT_LAYOUT | CURVES_TAB | GENERAL_TAB..=POINTS_TAB | OPEN_NAMES => {
                self.tab_button(b, selected, pressed)
            }
            GROUP_FIRST..=GROUP_LAST | POINT_FIRST..=POINT_LAST => {
                self.sensor_row(b, app, fill, text, selected)
            }
            LABELS | EXPLODE | ALL_FLOWS => self.view_toggle(b, selected, pressed),
            HOME_AIRFLOW => {
                self.view_toggle(b, selected, pressed);
                let state = if !selected {
                    "已关闭"
                } else if app.settings.dynamics.spin && app.view.motion_allowed() {
                    "已开启"
                } else {
                    "已开启 · 静态"
                };
                self.text(
                    (100, 0, b.w - 160, b.h),
                    state,
                    13,
                    false,
                    if selected { TEAL } else { SOFT },
                    DT_RIGHT,
                );
            }
            LAYOUT_HEADER => self.layout_header(b, app, pressed, dim),
            CURVE_RPM => self.curve_rpm(app, pressed),
            CURVE_LINE_CPU | CURVE_LINE_GPU => self.curve_line_button(b, selected, dim, pressed),
            OPEN_BASE | OPEN_DETAIL => {
                let (label, key) = match b.id {
                    OPEN_BASE => (b.text, "F2"),
                    _ if app.panel == Panel::Fans => ("查看风扇详情", "F4"),
                    _ => ("查看硬件详情", "F4"),
                };
                self.text(
                    (0, 0, 125, b.h),
                    label,
                    13,
                    true,
                    if dim {
                        DIM
                    } else if pressed {
                        INK
                    } else {
                        TEAL
                    },
                    DT_RIGHT,
                );
                self.block(136, 6, 34, 24, 5, if pressed { TINT } else { RULE });
                self.block(137, 7, 32, 22, 4, if pressed { TINT } else { FILL });
                self.text(
                    (136, 6, 34, 24),
                    key,
                    13,
                    true,
                    if dim { DIM } else { SOFT },
                    DT_CENTER,
                );
            }
            CLOSE_PANEL => {
                if pressed {
                    self.block(0, 0, b.w, b.h, 7, FILL);
                }
                for x in [10, 11] {
                    self.line((x, 10), (x + 13, 23), SOFT);
                    self.line((x, 22), (x + 13, 9), SOFT);
                }
            }
            POWER | THERMAL | SPIN => {
                self.block(3, 5, 46, 24, 12, if selected { ACCENT } else { 0xa4b3b5 });
                self.block(if selected { 28 } else { 6 }, 8, 18, 18, 9, BACK);
            }
            AUTO => {
                let c = if dim {
                    0xb8c9c8
                } else if selected {
                    TEAL
                } else {
                    SOFT
                };
                self.block(0, 9, 18, 18, 4, c);
                if selected {
                    self.poly(
                        &[(3, 17), (5, 15), (8, 19), (14, 12), (16, 14), (8, 23)],
                        BACK,
                    );
                } else {
                    self.block(2, 11, 14, 14, 3, BACK);
                }
                self.text(
                    (28, 0, 148, b.h),
                    b.text,
                    14,
                    true,
                    if dim { DIM } else { INK },
                    DT_LEFT,
                );
            }
            SLOT_FIRST..=SLOT_LAST => self.fan_row(b, app, fill, text, selected),
            INSTALL => {
                let installed = app.settings.dynamics.fans.installed(app.fan_slot);
                self.block(
                    0,
                    0,
                    b.w,
                    b.h,
                    7,
                    if pressed {
                        fill
                    } else if installed {
                        0xfff2ed
                    } else {
                        TEAL
                    },
                );
                self.text(
                    (0, 0, b.w, b.h),
                    if installed {
                        "移除风扇"
                    } else {
                        "+ 添加风扇"
                    },
                    14,
                    true,
                    if pressed {
                        text
                    } else if installed {
                        0xb45134
                    } else {
                        BACK
                    },
                    DT_CENTER,
                );
            }
            FAN | HEADER_FIRST..=HEADER_LAST => {
                self.block(0, 0, b.w, b.h, 7, fill);
                if b.id != FAN {
                    let slot = FanSlot::ORDER[b.id - HEADER_FIRST];
                    let layout = &app.settings.dynamics.fans;
                    if !layout.installed(slot) {
                        self.text(
                            (14, 0, b.w - 28, b.h),
                            if layout.fits(slot) {
                                "未安装"
                            } else {
                                "140 mm 布局无中间位"
                            },
                            13,
                            false,
                            DIM,
                            DT_LEFT,
                        );
                        return;
                    }
                }
                let name = if b.id == FAN {
                    Some(&app.settings.fan)
                } else {
                    app.settings
                        .dynamics
                        .header(FanSlot::ORDER[b.id - HEADER_FIRST])
                };
                let shared = b.id != FAN
                    && app
                        .settings
                        .dynamics
                        .header_shared(FanSlot::ORDER[b.id - HEADER_FIRST], &app.settings.fan);
                let label = name.map_or("未绑定", String::as_str);
                self.text(
                    (14, 0, b.w - if shared { 187 } else { 156 }, b.h),
                    label,
                    14,
                    name.is_some(),
                    if name.is_some() { text } else { SOFT },
                    DT_LEFT,
                );
                if shared {
                    self.text((b.w - 166, 0, 44, b.h), "共用", 12, true, TEAL, DT_CENTER);
                }
                if let Some(header) = name {
                    let rpm = app.status.snapshot.fans.get(header);
                    let speed = rpm.map_or_else(|| "暂无读数".into(), |n| format!("{n} RPM"));
                    self.text(
                        (b.w - 142, 0, 100, b.h),
                        &speed,
                        13,
                        false,
                        if pressed || dim {
                            text
                        } else if rpm.is_some_and(|n| *n > 0) {
                            TEAL
                        } else {
                            SOFT
                        },
                        DT_RIGHT,
                    );
                }
                let x = b.w - 22;
                self.poly(
                    &[
                        (x - 7, 16),
                        (x - 5, 15),
                        (x, 20),
                        (x + 5, 15),
                        (x + 7, 16),
                        (x, 23),
                    ],
                    text,
                );
            }
            ADMIN if dim => {
                self.text(
                    (0, 0, b.w, b.h),
                    if app.admin {
                        "已使用管理员权限"
                    } else {
                        "预览模式"
                    },
                    13,
                    false,
                    SOFT,
                    DT_CENTER,
                );
            }
            _ => {
                let label = if b.id == CURVE_SAVE && app.preview {
                    "暂存曲线"
                } else if matches!(
                    b.id,
                    MANUAL_CONTROL | CURVE_SESSION | CURVE_CONTROL | FAN_LOGIN | FAN_DIRECT
                ) {
                    app.fan_session_label(b.id)
                } else if b.id == CLOCK_OR_POWER && app.settings.mode == Mode::Psu {
                    "功率  W"
                } else {
                    b.text
                };
                let size = if tool
                    || (SOURCE_AUTO..=SOURCE_DEEPCOOL).contains(&b.id)
                    || matches!(b.id, SETUP | ADMIN | QUIT)
                {
                    13
                } else {
                    14
                };
                if selected && !dim {
                    self.block(0, 0, b.w, b.h, 7, if tool { 0xa6eddd } else { ACCENT });
                    self.block(1, 1, b.w - 2, b.h - 2, 6, fill);
                } else {
                    self.block(0, 0, b.w, b.h, 7, fill);
                }
                self.text(
                    (0, 0, b.w, b.h),
                    label,
                    size,
                    selected || !tool,
                    text,
                    DT_CENTER,
                );
            }
        }
        if state & ODS_FOCUS != 0 && state & ODS_NOFOCUSRECT == 0 {
            unsafe {
                DrawFocusRect(self.dc, &self.rect(3, 3, b.w - 6, b.h - 6));
            }
        }
    }
}

pub(super) fn window(hwnd: HWND, dc: HDC, a: &App) -> Vec<(RECT, String)> {
    let mut r = RECT::default();
    unsafe {
        GetClientRect(hwnd, &mut r);
    }
    let dpi = scale(hwnd);
    let mut surface = a.surface.borrow_mut();
    if surface
        .as_ref()
        .is_none_or(|s| s.size != (r.right, r.bottom) || s.canvas.dpi != dpi)
    {
        *surface = Surface::new(dc, r.right, r.bottom, dpi, true);
    }
    if let Some(s) = surface.as_ref() {
        s.canvas.window(a);
        s.present(dc);
        return s.canvas.hints.take();
    }
    Vec::new()
}
pub(super) fn button_face(hwnd: HWND, di: &DRAWITEMSTRUCT, app: &App) -> Vec<(RECT, String)> {
    if let Some(b) = BUTTONS.iter().find(|b| b.id == di.CtlID as usize)
        && let Some(s) = Surface::new(
            di.hDC,
            di.rcItem.right,
            di.rcItem.bottom,
            scale(hwnd),
            false,
        )
    {
        s.canvas.button(*b, app, di.itemState);
        s.present(di.hDC);
        return s.canvas.hints.take();
    }
    Vec::new()
}
