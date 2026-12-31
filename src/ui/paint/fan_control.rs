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
        self.block(0, 0, b.w, b.h, 9, if selected { TEAL } else { RULE });
        self.block(
            1,
            1,
            b.w - 2,
            b.h - 2,
            8,
            if pressed {
                0xc1f2e9
            } else if selected {
                TINT
            } else {
                0xf8fafb
            },
        );
        let ink = if selected { TEAL } else { INK };
        self.text((12, 4, 101, 23), name, 14, true, ink, DT_LEFT);
        self.text((110, 4, 78, 23), source, 12, false, SOFT, DT_RIGHT);
        self.text((12, 25, 115, 25), &rpm, 15, true, INK, DT_LEFT);
        self.text((127, 25, 61, 25), &duty, 15, true, TEAL, DT_RIGHT);
    }
    pub(super) fn fan_control(&self, a: &App) {
        let c = &a.curve;
        let snap = &a.status.snapshot;
        self.chassis_tabs(c.status());
        let (mut cpu, mut gpu) = snap.curve_temperatures();
        if let Some(frame) = c.live {
            cpu = Some(f32::from(frame.cpu) / 10.);
            gpu = frame.gpu.map(|v| f32::from(v) / 10.).or(gpu);
        }
        self.text(
            (500, 271, 116, 27),
            &format!("CPU   {}", temp_text(cpu)),
            13,
            true,
            INK,
            DT_LEFT,
        );
        self.text(
            (622, 271, 118, 27),
            &format!("GPU   {}", temp_text(gpu)),
            13,
            true,
            INK,
            DT_LEFT,
        );
        let pump = snap
            .fans
            .iter()
            .find(|(s, _)| s.to_ascii_lowercase().contains("pump"))
            .map_or_else(|| "—".into(), |(_, rpm)| format!("{rpm} RPM"));
        self.text(
            (740, 271, 168, 27),
            &format!("PUMP_SYS   {pump}"),
            12,
            false,
            SOFT,
            DT_RIGHT,
        );
        let lane = c.live.and_then(|v| v.lanes[c.lane]);
        if c.response_open {
            self.response_controls(c);
        } else {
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
            if let Some(g) = cursor {
                self.text(
                    (500, 336, 105, 22),
                    &format!("实测 {:.1} °C", f32::from(g.raw_temp) / 10.),
                    12,
                    true,
                    0xb55a21,
                    DT_LEFT,
                );
                self.text(
                    (605, 336, 105, 22),
                    &format!("调速 {:.1} °C", f32::from(g.filtered_temp) / 10.),
                    12,
                    true,
                    TEAL,
                    DT_LEFT,
                );
            } else {
                self.text(
                    (500, 336, 210, 22),
                    &format!("{}  ·  占空比", HEADERS[c.lane].0),
                    12,
                    true,
                    SOFT,
                    DT_LEFT,
                );
            }
            if let Some(v) = lane {
                let detail = format!("目标 {}%    当前指令 {}%", v.target, v.command);
                self.text((710, 336, 198, 22), &detail, 12, true, INK, DT_RIGHT);
            }
            self.draw_graph(c, cursor);
            self.graph_labels(c);
        }
        self.text(
            (500, 537, 64, 31),
            "灵敏度",
            14,
            true,
            if c.fixed().is_some() { SOFT } else { INK },
            DT_LEFT,
        );
        self.text(
            (500, 570, 408, 28),
            c.hint(a.admin),
            13,
            false,
            if c.dirty() { TEAL } else { SOFT },
            DT_LEFT,
        );
        self.block(500, 669, 408, 1, 0, RULE);
    }
    fn response_controls(&self, c: &Editor) {
        self.text(
            (500, 336, 408, 22),
            &format!("{}  ·  自定义响应", HEADERS[c.lane].0),
            12,
            true,
            TEAL,
            DT_LEFT,
        );
        let r = c.response();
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
            let x = 500 + 208 * (i as i32 % 2);
            let y = 366 + 45 * (i as i32 / 2);
            self.text((x + 40, y, 65, 33), label, 13, false, INK, DT_LEFT);
            self.text(
                (x + 105, y, 55, 33),
                &format!("{value} {unit}"),
                13,
                true,
                TEAL,
                DT_RIGHT,
            );
        }
        self.text(
            (500, 499, 408, 27),
            "升降幅度按占空比百分点计算，温差范围内保持调速温度。",
            12,
            false,
            SOFT,
            DT_LEFT,
        );
    }
    fn graph_labels(&self, c: &Editor) {
        let chosen = c.line()[c.index];
        let selection = match c.fixed() {
            Some(duty) => format!("固定输出   {duty}%"),
            None => format!("{} °C    /    {}%", chosen.temp, chosen.duty),
        };
        for duty in [0, 25, 50, 75, 100] {
            let (_, y) = position(Node { temp: 20, duty });
            self.text(
                (494, y - 9, 36, 18),
                &format!("{duty}%"),
                11,
                false,
                SOFT,
                DT_RIGHT,
            );
        }
        for temp in [20, 40, 60, 80, 100] {
            let (x, _) = position(Node { temp, duty: 0 });
            self.text(
                (x - 27, Y1 + 8, 54, 20),
                &format!("{temp} °C"),
                11,
                false,
                SOFT,
                DT_CENTER,
            );
        }
        self.text((500, 501, 40, 30), "下限", 14, true, INK, DT_LEFT);
        self.text(
            (574, 501, 53, 30),
            &format!("{}%", c.minimum()),
            14,
            true,
            TEAL,
            DT_CENTER,
        );
        self.block(672, 506, 1, 20, 0, RULE);
        self.text((679, 501, 163, 30), &selection, 14, true, TEAL, DT_CENTER);
    }
}
