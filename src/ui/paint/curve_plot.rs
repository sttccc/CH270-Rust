use super::*;
use ch270::curves::{Input, Mode as Profile, Point as Node};

const VIOLET: u32 = 0x7051bf;
fn pct(d: Option<u8>) -> String {
    d.map_or_else(|| "--".into(), |n| format!("{n}%"))
}

// Only this small plot is supersampled. Retain the downsampled result while
// the animated case redraws, and drop it when leaving the editor or hiding.
pub(super) struct PlotCache {
    draft: ch270::curves::Curves,
    focus: (Input, usize),
    temperatures: (Option<f32>, Option<f32>),
    image: Box<Surface>,
}
impl Canvas {
    fn draw_graph(&self, c: &Editor, cpu: Option<f32>, gpu: Option<f32>, d: ch270::curves::Demand) {
        let rect = self.rect(X0 - 7, Y0 - 7, X1 - X0 + 14, Y1 - Y0 + 14);
        let (w, h) = (rect.right - rect.left, rect.bottom - rect.top);
        let mut slot = self.plot.borrow_mut();
        if slot.as_ref().is_none_or(|cache| {
            cache.draft != c.draft
                || cache.focus != (c.input, c.index)
                || cache.temperatures != (cpu, gpu)
        }) {
            let Some(large) = Surface::new(self.dc, w * 2, h * 2, self.dpi * 2, false) else {
                self.graph_lines(c, cpu, gpu, d);
                return;
            };
            let Some(image) = Surface::new(self.dc, w, h, self.dpi, false) else {
                self.graph_lines(c, cpu, gpu, d);
                return;
            };
            unsafe {
                PatBlt(large.canvas.dc, 0, 0, 2 * w, 2 * h, WHITENESS);
                SetViewportOrgEx(large.canvas.dc, -2 * rect.left, -2 * rect.top, null_mut());
                large.canvas.graph_lines(c, cpu, gpu, d);
                SetViewportOrgEx(large.canvas.dc, 0, 0, null_mut());
                SetStretchBltMode(image.canvas.dc, HALFTONE);
                SetBrushOrgEx(image.canvas.dc, 0, 0, null_mut());
                if StretchBlt(
                    image.canvas.dc,
                    0,
                    0,
                    w,
                    h,
                    large.canvas.dc,
                    0,
                    0,
                    w * 2,
                    h * 2,
                    SRCCOPY,
                ) == 0
                {
                    self.graph_lines(c, cpu, gpu, d);
                    return;
                }
            }
            *slot = Some(PlotCache {
                draft: c.draft.clone(),
                focus: (c.input, c.index),
                temperatures: (cpu, gpu),
                image: Box::new(image),
            });
        }
        if let Some(cache) = slot.as_ref() {
            unsafe {
                BitBlt(
                    self.dc,
                    rect.left,
                    rect.top,
                    w,
                    h,
                    cache.image.canvas.dc,
                    0,
                    0,
                    SRCCOPY,
                );
            }
        }
    }
    fn graph_lines(
        &self,
        c: &Editor,
        cpu: Option<f32>,
        gpu: Option<f32>,
        d: ch270::curves::Demand,
    ) {
        let fixed = c.draft.mode == Profile::Fixed;
        let mixed = c.draft.mode == Profile::Mix;
        for duty in [0, 25, 50, 75, 100] {
            let (_, y) = position(Node { temp: 20, duty });
            self.block(X0, y, X1 - X0, 1, 0, RULE);
        }
        if fixed {
            let (_, y) = position(Node {
                temp: 20,
                duty: c.draft.fixed,
            });
            self.block(X0, y - 1, X1 - X0, 3, 1, TEAL);
            self.block((X0 + X1) / 2 - 6, y - 6, 12, 12, 6, TEAL);
        } else {
            for active in [false, true] {
                let line = if active {
                    c.input
                } else if c.input == Input::Cpu {
                    Input::Gpu
                } else {
                    Input::Cpu
                };
                if !mixed && !active {
                    continue;
                }
                let (ink, muted, t, v) = match line {
                    Input::Cpu => (TEAL, 0x73b8af, cpu, d.cpu),
                    Input::Gpu => (VIOLET, 0xb09bda, gpu, d.gpu),
                };
                let points = c.draft.points(line);
                let mut path = Vec::with_capacity(points.len() + 2);
                let first = position(points[0]);
                path.push((X0, first.1));
                path.extend(points.iter().copied().map(position));
                path.push((X1, path.last().unwrap().1));
                self.curve_path(&path, if active { ink } else { muted });
                if active {
                    for (i, &p) in points.iter().enumerate() {
                        let (x, y) = position(p);
                        let r = if c.index == i { 6 } else { 4 };
                        self.block(x - r, y - r, r * 2, r * 2, r, ink);
                        self.block(x - r + 2, y - r + 2, r * 2 - 4, r * 2 - 4, r - 2, BACK);
                    }
                }
                if let (Some(temp), Some(duty)) = (t, v) {
                    let (x, y) = position(Node {
                        temp: temp.round().clamp(20., 100.) as u8,
                        duty,
                    });
                    for yy in (y + 6..Y1).step_by(6) {
                        self.block(x, yy, 1, 3, 0, muted);
                    }
                    self.block(x - 5, y - 5, 10, 10, 5, BACK);
                    self.block(x - 4, y - 4, 8, 8, 4, ink);
                }
            }
        }
    }
    pub(super) fn curve_plot(&self, a: &App) {
        let c = &a.curve;
        self.chassis_tabs("只读预演");
        let (cpu, gpu) = c.temperatures(&a.status.snapshot);
        let d = c.draft.evaluate(cpu, gpu);

        let fixed = c.draft.mode == Profile::Fixed;
        let source = match c.draft.mode {
            Profile::Cpu => "CPU 单源",
            Profile::Gpu => "GPU 单源",
            Profile::Fixed => "固定占空比",
            Profile::Mix => match (d.cpu, d.gpu) {
                (Some(l), Some(r)) if l == r => "两路相同",
                (Some(l), Some(r)) if l > r => "CPU 需求较高",
                (Some(_), Some(_)) => "GPU 需求较高",
                _ => "等待两路温度",
            },
        };
        self.block(500, 196, 408, 74, 10, 0x112e33);
        self.text(
            (514, 202, 106, 25),
            if c.sample == CURVE_LIVE {
                "实时预演"
            } else {
                "模拟预演"
            },
            13,
            true,
            0x89e4d2,
            DT_LEFT,
        );
        self.text((514, 220, 111, 44), &pct(d.target), 28, true, BACK, DT_LEFT);
        self.block(626, 208, 1, 49, 0, 0x356065);
        for (row, tag, t, p, ink) in [
            (205, "CPU", cpu, d.cpu, 0x72e1cd),
            (233, "GPU", gpu, d.gpu, 0xc6b8fc),
        ] {
            self.block(645, row + 9, 8, 8, 4, ink);
            self.text((661, row, 44, 26), tag, 14, true, ink, DT_LEFT);
            let temp = t.map_or_else(|| "--".into(), |v| format!("{v:.1} °C"));
            self.text((706, row, 75, 26), &temp, 14, true, BACK, DT_RIGHT);
            self.text(
                (790, row, 102, 26),
                &format!("需求  {}", pct(p)),
                14,
                false,
                ink,
                DT_RIGHT,
            );
        }
        self.text((704, 326, 204, 29), source, 13, true, SOFT, DT_RIGHT);
        for tick in [0, 25, 50, 75, 100] {
            let (_, y) = position(Node {
                temp: 20,
                duty: tick,
            });

            self.text(
                (493, y - 10, 40, 20),
                &format!("{tick}%"),
                12,
                false,
                SOFT,
                DT_RIGHT,
            );
        }
        for tick in [20, 40, 60, 80, 100] {
            let (x, _) = position(Node {
                temp: tick,
                duty: 0,
            });
            self.text(
                (x - 23, Y1 + 4, 46, 23),
                &format!("{tick}°C"),
                12,
                false,
                SOFT,
                DT_CENTER,
            );
        }
        self.draw_graph(c, cpu, gpu, d);
        let label = if fixed {
            format!("固定输出    {}%", c.draft.fixed)
        } else {
            let p = c.point();
            format!(
                "节点 {}/{}    {} °C   ·   {}%",
                c.index + 1,
                c.line().len(),
                p.temp,
                p.duty
            )
        };
        self.text(
            (500, 554, 210, 32),
            &label,
            14,
            true,
            if !fixed && c.input == Input::Gpu {
                VIOLET
            } else {
                TEAL
            },
            DT_LEFT,
        );
        let dirty = c.draft != a.settings.curves;
        let help = if !c.message.is_empty() {
            c.message
        } else if fixed {
            "上下拖动调整百分比，预演不会改变风扇转速"
        } else {
            "点击加点，拖动调整，右键删点，双击精调"
        };
        self.text((500, 642, 330, 27), help, 12, false, SOFT, DT_LEFT);
        if dirty {
            self.text(
                (820, 642, 88, 27),
                if a.preview { "未暂存" } else { "未保存" },
                12,
                true,
                WARN,
                DT_RIGHT,
            );
        }
        self.block(500, 671, 408, 1, 0, RULE);
    }
    fn curve_path(&self, path: &[(i32, i32)], ink: u32) {
        let points: Vec<_> = path
            .iter()
            .map(|&(x, y)| POINT {
                x: self.s(x),
                y: self.s(y),
            })
            .collect();
        unsafe {
            let pen = CreatePen(PS_SOLID, self.s(2), color(ink));
            if !pen.is_null() {
                let old = SelectObject(self.dc, pen);
                Polyline(self.dc, points.as_ptr(), points.len() as i32);
                SelectObject(self.dc, old);
                DeleteObject(pen);
            }
        }
    }
    pub(super) fn curve_line_button(&self, b: Button, selected: bool, dim: bool, pressed: bool) {
        let (ink, bg) = if b.id == CURVE_LINE_CPU {
            (TEAL, TINT)
        } else {
            (VIOLET, 0xefeafe)
        };
        self.block(
            0,
            0,
            b.w,
            b.h,
            6,
            if selected || pressed { bg } else { FILL },
        );
        self.block(10, 11, 8, 8, 4, if dim && !selected { DIM } else { ink });
        self.text(
            (21, 0, b.w - 24, b.h),
            b.text,
            13,
            selected,
            if selected {
                ink
            } else if dim {
                DIM
            } else {
                SOFT
            },
            DT_CENTER,
        );
    }
    pub(super) fn curve_rpm(&self, a: &App, pressed: bool) {
        let header = a.curve.rpm.as_deref();
        let speed = header.and_then(|n| a.status.snapshot.fans.get(n));
        let rpm = speed.map_or_else(|| "-- RPM".into(), |n| format!("{n} RPM"));
        self.block(0, 0, 408, 39, 7, if pressed { TINT } else { FILL });
        self.text((12, 0, 110, 39), "实测转速对照", 13, true, SOFT, DT_LEFT);
        self.text(
            (120, 0, 149, 39),
            header.unwrap_or("选择接口"),
            14,
            true,
            INK,
            DT_LEFT,
        );
        self.text((270, 0, 104, 39), &rpm, 14, true, TEAL, DT_RIGHT);
        self.poly(&[(383, 17), (389, 23), (395, 17)], SOFT);
    }
}
