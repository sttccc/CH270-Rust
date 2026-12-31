//! Fan cards select a channel without leaving the graph. Observed RPM and
//! requested duty are deliberately sourced separately.
use super::*;
use ch270::curves::Point as Node;

fn temp_text(t: Option<f32>) -> String {
    t.map_or_else(|| "—".into(), |v| format!("{v:.0} °C"))
}
fn source_label(source: FanInput) -> &'static str {
    match source {
        FanInput::Cpu => "CPU",
        FanInput::Gpu => "GPU",
        FanInput::Max => "两者取高",
    }
}
impl Canvas {
    pub(super) fn control_card(&self, b: Button, a: &App, selected: bool, pressed: bool) {
        let c = &a.curve;
        let i = b.id - FAN_FIRST;
        let (name, header) = HEADERS[i];
        let lane = c.live.and_then(|frame| frame.lanes[i]);
        let rpm = a
            .status
            .snapshot
            .fans
            .get(header)
            .map_or_else(|| "— RPM".into(), |n| format!("{n} RPM"));
        let duty = lane.map_or_else(|| "—".to_owned(), |v| format!("{}%", v.command));
        let source = if let Some(v) = lane {
            v.source.map_or("固定", source_label)
        } else {
            source_label(c.draft.curves.source[i])
        };
        self.block(0, 0, b.w + 2, b.h + 2, 0, FILL);
        let (bg, ink, dim) = if selected {
            (if pressed { TEAL } else { 0x103d3b }, BACK, 0xabeade)
        } else {
            (if pressed { TINT } else { BACK }, INK, SOFT)
        };
        self.block(0, 0, b.w, b.h, 12, bg);
        self.fan_icon(22, 20, 10, 0.15, if selected { ACCENT } else { TEAL });
        self.text((40, 6, 100, 26), name, 14, true, ink, DT_LEFT);
        self.text((139, 6, 61, 26), source, 12, false, dim, DT_RIGHT);
        self.text((15, 30, 128, 31), &rpm, 19, true, ink, DT_LEFT);
        self.text(
            (143, 30, 57, 31),
            &duty,
            17,
            true,
            if selected { ACCENT } else { TEAL },
            DT_RIGHT,
        );
    }

    pub(super) fn fan_page(&self, a: &App) {
        let c = &a.curve;
        let snap = &a.status.snapshot;
        self.block(0, twin::TOP, WIDTH + 2, HEIGHT - twin::TOP + 2, 0, FILL);
        self.block(0, twin::TOP, WIDTH + 2, 72, 0, BACK);
        self.block(0, 140, WIDTH, 1, 0, RULE);
        self.block(0, 684, WIDTH + 2, HEIGHT - 682, 0, BACK);
        let (mut cpu, mut gpu) = snap.curve_temperatures();
        if let Some(frame) = c.live {
            cpu = Some(f32::from(frame.cpu) / 10.);
            gpu = frame.gpu.map(|v| f32::from(v) / 10.).or(gpu);
        }
        let pump = snap
            .fans
            .iter()
            .find(|(s, _)| s.to_ascii_lowercase().contains("pump"))
            .map_or_else(|| "—".into(), |(_, rpm)| format!("{rpm} RPM"));
        for (x, label, w, value) in [
            (32, "CPU", 41, temp_text(cpu)),
            (160, "GPU", 42, temp_text(gpu)),
            (292, "PUMP_SYS", 87, pump),
        ] {
            self.text((x, 90, w, 37), label, 13, false, SOFT, DT_LEFT);
            self.text((x + w, 90, 104, 37), &value, 15, true, INK, DT_LEFT);
        }
        self.chassis_tabs(c.status());
        if a.panel == Panel::History {
            self.curve_monitor(a);
            return;
        }
        self.block(32, 238, 636, 418, 14, BACK);
        self.block(684, 238, 244, 418, 14, BACK);
        self.control_plot(c);
        self.response_controls(c);
        self.text(
            (34, 656, 892, 28),
            c.hint(a.admin),
            13,
            false,
            if c.dirty() { TEAL } else { SOFT },
            DT_LEFT,
        );
    }

    fn control_plot(&self, c: &Editor) {
        let lane = c.live.and_then(|v| v.lanes[c.lane]);
        let cursor = lane
            .and_then(|v| {
                let frame = c.live?;
                let raw = match v.source? {
                    FanInput::Cpu => frame.cpu,
                    FanInput::Gpu => frame.gpu?,
                    FanInput::Max => frame.cpu.max(frame.gpu?),
                };
                let filtered = v.filtered?;
                let to_x =
                    |t: u16| X0 + ((t.clamp(200, 1000) as i32 - 200) * (X1 - X0) + 400) / 800;
                Some(curve_plot::Guide {
                    raw: to_x(raw),
                    filtered: to_x(filtered),
                    y: position(Node {
                        temp: 20,
                        duty: v.target,
                    })
                    .1,
                    raw_temp: raw,
                    filtered_temp: filtered,
                })
            })
            .filter(|_| c.fixed().is_none());
        self.text(
            (52, 246, 176, 38),
            &format!(
                "{}  ·  {}",
                HEADERS[c.lane].0,
                if c.fixed().is_some() {
                    "固定"
                } else {
                    "曲线"
                }
            ),
            17,
            true,
            INK,
            DT_LEFT,
        );
        if let Some(g) = cursor {
            self.text(
                (234, 246, 108, 38),
                &format!("实测 {:.1} °C", f32::from(g.raw_temp) / 10.),
                13,
                true,
                EXHAUST,
                DT_LEFT,
            );
            self.text(
                (348, 246, 109, 38),
                &format!("调速 {:.1} °C", f32::from(g.filtered_temp) / 10.),
                13,
                true,
                TEAL,
                DT_LEFT,
            );
        }
        if let Some(v) = lane {
            self.text(
                (461, 246, 183, 38),
                &format!("目标 {}%     指令 {}%", v.target, v.command),
                13,
                true,
                SOFT,
                DT_RIGHT,
            );
        }
        self.draw_graph(c, cursor);
        for duty in (0..=100).step_by(20) {
            let (_, y) = position(Node { temp: 20, duty });
            self.text(
                (36, y - 10, 42, 20),
                &format!("{duty}%"),
                12,
                false,
                SOFT,
                DT_RIGHT,
            );
        }
        for temp in (20..=100).step_by(10) {
            let (x, _) = position(Node { temp, duty: 0 });
            self.text(
                (x - 27, Y1 + 8, 54, 20),
                &format!("{temp} °C"),
                12,
                false,
                SOFT,
                DT_CENTER,
            );
        }
        let point = c.point();
        self.text((52, 612, 78, 32), "节点温度", 14, false, SOFT, DT_LEFT);
        let temp = if c.fixed().is_some() {
            "—".to_owned()
        } else {
            format!("{} °C", point.temp)
        };
        self.text((163, 612, 73, 32), &temp, 16, true, INK, DT_CENTER);
        self.text((296, 612, 69, 32), "占空比", 14, false, SOFT, DT_LEFT);
        self.text(
            (402, 612, 73, 32),
            &format!("{}%", point.duty),
            16,
            true,
            TEAL,
            DT_CENTER,
        );
    }

    fn response_controls(&self, c: &Editor) {
        let r = c.response();
        if c.response_open {
            self.text((702, 245, 208, 35), "自定义响应", 16, true, INK, DT_LEFT);
            for (i, (label, value, unit)) in [
                ("中值窗口", r.window, "轮"),
                ("温差", r.band, "°C"),
                ("升速等待", r.rise, "轮"),
                ("降速确认", r.fall, "轮"),
                ("每轮升幅", r.up, "%"),
                ("每轮降幅", r.down, "%"),
            ]
            .into_iter()
            .enumerate()
            {
                let y = 287 + 45 * i as i32;
                self.text((702, y, 79, 32), label, 14, false, SOFT, DT_LEFT);
                self.text(
                    (814, y, 64, 32),
                    &format!("{value} {unit}"),
                    14,
                    true,
                    TEAL,
                    DT_CENTER,
                );
            }
            self.text(
                (702, 550, 208, 42),
                "每轮约 1 秒，升降幅按百分点计",
                12,
                false,
                SOFT,
                DT_CENTER,
            );
            return;
        }
        self.text((702, 245, 208, 35), "控制方式", 16, true, INK, DT_LEFT);
        self.text((702, 378, 79, 32), "输出下限", 14, false, SOFT, DT_LEFT);
        self.text(
            (814, 378, 64, 32),
            &format!("{}%", c.minimum()),
            15,
            true,
            TEAL,
            DT_CENTER,
        );
        self.block(702, 424, 208, 1, 0, RULE);
        self.text((702, 428, 208, 36), "响应灵敏度", 16, true, INK, DT_LEFT);
        if c.fixed().is_some() {
            self.text(
                (702, 550, 208, 42),
                "固定输出时暂停曲线与平滑",
                13,
                false,
                SOFT,
                DT_CENTER,
            );
        } else {
            let summary = format!("升速等 {} 轮   ·   降速确认 {} 轮", r.rise, r.fall);
            self.text((702, 550, 208, 42), &summary, 13, false, SOFT, DT_CENTER);
        }
    }
}
