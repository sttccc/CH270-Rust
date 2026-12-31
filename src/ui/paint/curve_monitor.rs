use super::*;
use std::time::SystemTime;

pub(crate) const PER_PAGE: usize = 6;
const GPU_INK: u32 = 0x7051bf;

impl Canvas {
    pub(super) fn curve_monitor(&self, a: &App) {
        let snap = &a.status.snapshot;
        let (cpu, gpu) = snap.curve_temperatures();
        self.text((500, 150, 148, 32), "近 5 分钟温度", 16, true, INK, DT_LEFT);
        for (x, label, color, value) in [(663, "CPU", TEAL, cpu), (790, "GPU", GPU_INK, gpu)] {
            self.block(x, 162, 8, 8, 4, color);
            let temp = value.map_or_else(|| "--".into(), |m| format!("{m:.1} °C"));
            self.text(
                (x + 15, 150, 103, 32),
                &format!("{label}  {temp}"),
                14,
                true,
                color,
                DT_LEFT,
            );
        }
        self.temperature_history(&a.curve.history);
        self.block(500, 395, 408, 1, 0, RULE);
        self.text((500, 400, 160, 34), "主板控制通道", 16, true, INK, DT_LEFT);
        let fans = snap.group(Hardware::Fans);
        let controls = &snap.controls;
        if controls.is_empty() {
            let src = fans.source.map_or(
                if fans.issue.is_some() {
                    "未连接"
                } else {
                    "等待采样"
                },
                Source::label,
            );
            self.text(
                (660, 400, 248, 34),
                &format!("风扇来源  ·  {src}"),
                13,
                false,
                SOFT,
                DT_RIGHT,
            );
            self.block(500, 439, 408, 183, 10, FILL);
            self.text(
                (516, 472, 376, 40),
                "暂无可显示的控制通道",
                16,
                true,
                INK,
                DT_CENTER,
            );
            let help = match fans.source {
                Some(Source::PawnIo) => "PawnIO 尚未报告主板控制通道。风扇转速与控制通道分别采集。",
                Some(_) => {
                    "如需查看主板通道，请在「设置 → 硬件来源」中为风扇选择 PawnIO，并以管理员身份运行。"
                }
                None if fans.issue.is_some() => {
                    "请在「设置 → 硬件来源」检查风扇连接。读取主板控制通道需要 PawnIO 和管理员权限。"
                }
                None => "正在等待主板读数。读取控制通道需要 PawnIO 和管理员权限。",
            };
            self.wrap(530, 522, 348, 78, help, SOFT);
        } else {
            let pages = controls.len().div_ceil(PER_PAGE);
            let page = a.curve.page.min(pages - 1);
            self.text(
                (660, 400, 248, 34),
                &format!(
                    "PawnIO  ·  {} 路     {} / {} 页",
                    controls.len(),
                    page + 1,
                    pages
                ),
                13,
                false,
                SOFT,
                DT_RIGHT,
            );
            for (i, ch) in controls
                .iter()
                .skip(page * PER_PAGE)
                .take(PER_PAGE)
                .enumerate()
            {
                let y = 437 + i as i32 * 32;
                self.block(500, y, 408, 30, 6, FILL);
                self.name_text((510, y, 132, 30), &ch.name, 13, true, INK, DT_LEFT);
                self.name_text((648, y, 186, 30), &ch.id, 12, false, SOFT, DT_LEFT);
                let value = ch
                    .percent
                    .map_or_else(|| "--".into(), |p| format!("{p:.1}%"));
                self.text((836, y, 62, 30), &value, 14, true, TEAL, DT_RIGHT);
            }
        }
        self.text(
            (500, 629, 408, 19),
            if controls.is_empty() {
                "查看通道和编辑曲线不会改变风扇转速。"
            } else {
                "百分比为主板上报值，无法据此判断接线或调速能力。"
            },
            13,
            false,
            SOFT,
            DT_LEFT,
        );
        self.text(
            (500, 648, 408, 19),
            match fan_session(a.preview, a.admin) {
                ch270::sensors::FanSession::Demo => {
                    "实机验证请在管理员终端运行 .\\ch270.exe --fan-test"
                }
                ch270::sensors::FanSession::Supervised => {
                    "单路验证将在独立窗口打开，确认接线后再试转。"
                }
            },
            13,
            false,
            SOFT,
            DT_LEFT,
        );
    }

    fn temperature_history(&self, history: &ch270::curves::History) {
        let now = SystemTime::now();
        let mut low = 0;
        let mut high = 100;
        let mut any = false;
        for t in history
            .recent(now)
            .flat_map(|(_, cpu, gpu)| [cpu, gpu])
            .flatten()
        {
            any = true;
            if t < 0.0 {
                low = -50;
            }
            if t > 100.0 {
                high = 150;
            }
        }
        if !any {
            self.block(500, 190, 408, 192, 10, FILL);
            self.text(
                (512, 268, 384, 36),
                "等待 CPU 或 GPU 温度读数",
                14,
                false,
                SOFT,
                DT_CENTER,
            );
            return;
        }

        let x = |age: u32| 890 - (age as i32 * 336 + 150) / 300;
        let y = |t: f32| 351 - ((t - low as f32) * 148. / (high - low) as f32).round() as i32;
        for tick in (low..=high).step_by(if high - low > 125 { 50 } else { 25 }) {
            let row = y(tick as f32);
            self.text(
                (500, row - 11, 45, 22),
                &format!("{tick} °C"),
                12,
                false,
                SOFT,
                DT_RIGHT,
            );
            self.block(x(300), row, x(0) - x(300), 1, 0, RULE);
        }
        for (age, label) in [
            (300, "5 分钟前"),
            (240, "4 分钟"),
            (180, "3 分钟"),
            (120, "2 分钟"),
            (60, "1 分钟"),
            (0, "现在"),
        ] {
            let width = if age == 0 { 36 } else { 54 };
            self.text(
                (x(age) - width / 2, 357, width, 24),
                label,
                12,
                false,
                SOFT,
                DT_CENTER,
            );
        }

        // At most one point per second. Batch contiguous stretches in GDI,
        // never connecting across an unavailable sensor or a missing second.
        let mut points = [POINT::default(); 300];
        for (channel, ink) in [TEAL, GPU_INK].into_iter().enumerate() {
            let mut len = 0;
            let mut previous = None;
            let pen = unsafe { CreatePen(PS_SOLID, self.s(2), color(ink)) };
            if pen.is_null() {
                continue;
            }
            let old = unsafe { SelectObject(self.dc, pen) };
            let mut latest = None;
            for (age, cpu, gpu) in history.recent(now) {
                let Some(temp) = [cpu, gpu][channel] else {
                    previous = None;
                    continue;
                };
                if (previous != Some(age + 1) && len > 0) || len == points.len() {
                    self.history_segment(&points[..len]);
                    len = 0;
                }
                let (px, py) = (x(age), y(temp));
                points[len] = POINT {
                    x: self.s(px),
                    y: self.s(py),
                };
                len += 1;
                previous = Some(age);
                latest = Some((px, py));
            }
            self.history_segment(&points[..len]);
            unsafe {
                SelectObject(self.dc, old);
                DeleteObject(pen);
            }
            if let Some((px, py)) = latest {
                self.block(px - 3, py - 3, 6, 6, 3, ink);
            }
        }
    }

    fn history_segment(&self, points: &[POINT]) {
        unsafe {
            match points {
                [] => (),
                [p] => {
                    MoveToEx(self.dc, p.x, p.y, null_mut());
                    LineTo(self.dc, p.x + 1, p.y);
                }
                _ => {
                    Polyline(self.dc, points.as_ptr(), points.len() as i32);
                }
            }
        }
    }
}
