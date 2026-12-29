//! On-model fan callouts and the single-fan inspector use the same sensor
//! snapshot as the rotors. No additional sampling or timers are needed.
use super::inspector::{Action, LEFT, RIGHT, W, X, rpm, source, temp, watts};
use super::*;
use ch270::model::Snapshot;

type Area = (i32, i32, i32, i32);
type Pins = [Option<(i32, i32)>; 4];

const RENAME: Area = (RIGHT - 54, 146, 54, 32);
const BIND: Area = (X, 486, W, 37);
const CONFIG: Area = (785, 547, 130, 39);
const FACES: [Area; 2] = [(164, 605, 130, 37), (294, 605, 130, 37)];
const STEPS: [(Area, &str, Action); 3] = [
    ((X, 625, 98, 38), "上一把", Action::FanPrevious),
    ((X + 106, 625, 98, 38), "下一把", Action::FanNext),
    ((X + 212, 625, 98, 38), "返回", Action::Close),
];
const POWER: Area = (196, 553, 198, 68);
const HOVER_WIDTH: i32 = 203;

fn inside((l, t, w, h): Area, x: i32, y: i32) -> bool {
    (l..l + w).contains(&x) && (t..t + h).contains(&y)
}

pub(super) fn hit(drive: Drive, outside: bool, x: i32, y: i32) -> Option<Action> {
    for (index, area) in FACES.into_iter().enumerate() {
        if inside(area, x, y) {
            return Some(if outside == (index == 1) {
                Action::Body
            } else {
                Action::FanFlip
            });
        }
    }
    if !inside((LEFT, 86, 352, 592), x, y) {
        return None;
    }
    for (area, _, action) in STEPS {
        if inside(area, x, y) {
            return Some(action);
        }
    }
    let adjustable = matches!(drive, Drive::Cpu | Drive::Header(_));
    Some(if inside((883, 96, 38, 38), x, y) {
        Action::Close
    } else if adjustable && inside(RENAME, x, y) {
        Action::FanRename
    } else if adjustable && inside(BIND, x, y) {
        Action::FanBinding
    } else if drive.slot().is_some() && inside(CONFIG, x, y) {
        Action::FanConfigure
    } else {
        Action::Body
    })
}

// Arrange visible labels left to right by projected position. The fan's
// channel number stays unchanged as the camera crosses to the other side.
fn gpu_cards(pins: Pins) -> [Option<Area>; 3] {
    let mut order = [0, 1, 2];
    order.sort_unstable_by_key(|&i| pins[i].map_or(i32::MAX, |(x, _)| x));
    let mut cards = [None; 3];
    let n = pins[..3].iter().flatten().count() as i32;
    for (col, &i) in order.iter().take(n as usize).enumerate() {
        cards[i] = Some((295 - (n - 1) * 85 + 170 * col as i32 - 76, 132, 152, 70));
    }
    cards
}

pub(super) fn gpu_hit(pins: Pins, x: i32, y: i32) -> Option<Action> {
    for (i, area) in gpu_cards(pins).into_iter().enumerate() {
        if area.is_some_and(|r| inside(r, x, y)) || inside((X + 106 * i as i32, 534, 98, 68), x, y)
        {
            return Some(Action::InspectFan(Drive::Gpu(i)));
        }
    }
    inside(POWER, x, y).then_some(Action::Body)
}

fn header(settings: &Settings, drive: Drive) -> Option<&str> {
    match drive {
        Drive::Cpu => Some(&settings.fan),
        _ => settings.dynamics.header(drive.slot()?).map(String::as_str),
    }
}

fn shared(settings: &Settings, drive: Drive) -> bool {
    let Some(key) = header(settings, drive) else {
        return false;
    };
    let d = &settings.dynamics;
    (drive != Drive::Cpu && key == settings.fan)
        || FanSlot::ORDER.into_iter().any(|slot| {
            Some(slot) != drive.slot()
                && d.fans.installed(slot)
                && d.header(slot).is_some_and(|h| h == key)
        })
}

fn reading(settings: &Settings, snap: &Snapshot, drive: Drive) -> Option<u16> {
    match drive {
        Drive::Gpu(i) => snap.gpu.and(snap.gpu_detail.rpm[i]),
        Drive::Psu => None,
        _ => snap.fans.get(header(settings, drive)?).copied(),
    }
}

fn state(settings: &Settings, drive: Drive, value: Option<u16>) -> &'static str {
    match (drive, value) {
        (Drive::Psu, _) => "示意动画",
        (_, Some(0)) => "已停转",
        (_, Some(_)) => "运行中",
        (Drive::Header(_), None) if header(settings, drive).is_none() => "未绑定",
        _ => "暂无读数",
    }
}

fn name(settings: &Settings, drive: Drive) -> String {
    match drive {
        Drive::Gpu(i) => format!("显卡风扇 {}", i + 1),
        Drive::Psu => "电源风扇".into(),
        Drive::Cpu => settings
            .names
            .get(&NameKey::CpuFan)
            .unwrap_or("CPU 散热风扇")
            .into(),
        Drive::Header(_) => {
            let slot = drive.slot().expect("model fan slot");
            settings
                .names
                .get(&NameKey::Fan(slot))
                .map_or_else(|| format!("{}风扇", slot.name()), str::to_owned)
        }
    }
}

impl Canvas {
    pub(super) fn gpu_labels(&self, a: &App, image: &twin::Image) {
        let snap = &a.status.snapshot;
        let pins = image.gpu_pins;
        let model = a
            .settings
            .names
            .get(&NameKey::Gpu)
            .unwrap_or_else(|| NameKey::Gpu.original(snap));
        self.block(36, 80, 518, 30, 6, BACK);
        self.name_text((46, 80, 360, 30), model, 15, true, TEAL, DT_LEFT);
        self.text(
            (409, 80, 135, 30),
            "整卡  /  三风扇",
            13,
            false,
            SOFT,
            DT_RIGHT,
        );
        let cards = gpu_cards(pins);
        for (i, area) in cards.into_iter().enumerate() {
            let (Some((x, y, w, h)), Some((u, v))) = (area, pins[i]) else {
                continue;
            };
            let value = reading(&a.settings, snap, Drive::Gpu(i));
            let tint = if value.is_some_and(|n| n > 0) {
                ACCENT
            } else {
                0x94a9ac
            };
            self.fan_leader((x + w / 2, y + h), (u, v + twin::TOP), tint);
            self.block(x - 1, y - 1, w + 2, h + 2, 10, 0xc9dfdd);
            self.block(x, y, w, h, 9, BACK);
            self.fan_icon(
                x + 23,
                y + 20,
                10,
                a.view.fan_phase(Drive::Gpu(i)),
                if value.is_some() { TEAL } else { DIM },
            );
            self.text(
                (x + 40, y + 6, 80, 28),
                &format!("风扇 {}", i + 1),
                14,
                true,
                SOFT,
                DT_LEFT,
            );
            self.text((x + w - 32, y + 6, 22, 26), "›", 19, false, TEAL, DT_CENTER);
            self.text(
                (x + 12, y + 30, w - 24, 34),
                &rpm(value),
                20,
                true,
                if value.is_some() { INK } else { DIM },
                DT_LEFT,
            );
        }
        if cards.iter().all(Option::is_none) {
            self.text(
                (40, 145, 510, 32),
                "转到风扇面查看转速",
                14,
                false,
                SOFT,
                DT_CENTER,
            );
        }
        let (x, y, w, h) = POWER;
        if let Some((u, v)) = pins[3] {
            self.fan_leader((x + w / 2, y), (u, v + twin::TOP), ACCENT);
        }
        self.block(x - 1, y - 1, w + 2, h + 2, 10, 0xc9dfdd);
        self.block(x, y, w, h, 9, BACK);
        self.text((x, y + 4, w, 26), "整卡功耗", 13, true, SOFT, DT_CENTER);
        self.text(
            (x, y + 25, w, 38),
            &watts(snap.gpu, snap.gpu_detail.package_w),
            23,
            true,
            INK,
            DT_CENTER,
        );
    }

    fn fan_leader(&self, (x, y): (i32, i32), (u, v): (i32, i32), tint: u32) {
        if (10..LEFT - 10).contains(&u) && (210..544).contains(&v) {
            let turn = y + (v - y).clamp(-20, 20);
            self.line((x, y), (x, turn), TEAL);
            self.line((x, turn), (u, v), TEAL);
            self.block(u - 6, v - 6, 12, 12, 6, BACK);
            self.block(u - 4, v - 4, 8, 8, 4, tint);
        }
    }

    pub(super) fn fan_hover(&self, a: &App, image: &twin::Image) {
        let Some(drive) = a.view.hover_fan else {
            return;
        };
        if a.panel != Panel::Closed
            || a.view.dragging()
            || a.view.animating()
            || a.view.active_fan.is_some()
        {
            return;
        }
        let opacity = a.view.hover_opacity().clamp(0., 1.);
        // The outline is segmented at occlusions. Blend each visible segment
        // with its local backdrop without reading back the GDI surface.
        for &[(x, y), (u, v)] in image.fan_outline(drive).as_chunks::<2>().0 {
            let sx = (((x + u) / 2).clamp(0, twin::WIDTH - 1) as usize * image.width)
                / twin::WIDTH as usize;
            let sy = (((y + v) / 2).clamp(0, twin::HEIGHT - 1) as usize * image.height)
                / twin::HEIGHT as usize;
            let base = image
                .pixels
                .get(sy * image.width + sx)
                .copied()
                .unwrap_or(BACK);
            self.line(
                (x, y + twin::TOP),
                (u, v + twin::TOP),
                mix_color(base, ACCENT, opacity),
            );
        }
        let Some((x, y)) = a.view.fan_hint() else {
            return;
        };
        let s = &a.settings;
        let n = reading(s, &a.status.snapshot, drive);
        let caption = match drive.slot() {
            Some(slot) => {
                let spec = s.dynamics.fans.positions[slot as usize];
                format!(
                    "{} mm  ·  {}  ·  {}  ·  {}",
                    s.dynamics.fans.diameter(slot),
                    spec.blade(),
                    spec.mount(),
                    spec.flow()
                )
            }
            None => match drive {
                Drive::Cpu => format!("接口  {}", s.fan),
                Drive::Psu => "无转速测点".to_string(),
                _ => "点击查看风扇详情".to_string(),
            },
        };
        let w = HOVER_WIDTH;
        let end = if a.view.details() {
            LEFT - 8
        } else {
            WIDTH - 10
        };
        let l = if x + w + 18 > end { x - w - 16 } else { x + 16 };
        let t = if y > twin::HEIGHT - 108 {
            y - 95
        } else {
            y + 18
        } + twin::TOP;
        self.block(l - 1, t - 1, w + 2, 84, 10, 0xb5d6d3);
        self.block(l, t, w, 82, 9, BACK);
        self.block(l + 12, t + 13, 7, 7, 4, ACCENT);
        self.name_text(
            (l + 26, t + 4, w - 33, 24),
            &name(s, drive),
            14,
            true,
            INK,
            DT_LEFT,
        );
        self.text(
            (l + 11, t + 27, w - 22, 26),
            &n.map_or_else(|| state(s, drive, n).to_owned(), |v| format!("{v} RPM")),
            16,
            true,
            TEAL,
            DT_LEFT,
        );
        self.text(
            (l + 11, t + 52, w - 22, 24),
            &caption,
            12,
            false,
            SOFT,
            DT_LEFT,
        );
    }

    pub(super) fn fan_detail(&self, a: &App, drive: Drive) {
        let snap = &a.status.snapshot;
        let s = &a.settings;
        let slot = drive.slot();
        let key = match drive {
            Drive::Cpu => "CPU 散热器",
            Drive::Gpu(_) => "GPU 散热器",
            Drive::Psu => "电源",
            Drive::Header(_) => "机箱",
        };
        let n = reading(s, snap, drive);
        if let Some(slot) = slot {
            self.airflow(a, slot, n);
        }
        self.block(42, 95, 504, 65, 10, BACK);
        self.name_text((52, 99, 484, 30), &name(s, drive), 19, true, INK, DT_CENTER);
        let caption = match slot {
            Some(slot) => {
                let spec = s.dynamics.fans.positions[slot as usize];
                format!(
                    "{}   /   {} mm   /   {}   /   {}   /   {}",
                    slot.name(),
                    s.dynamics.fans.diameter(slot),
                    spec.blade(),
                    spec.mount(),
                    spec.flow()
                )
            }
            None => format!(
                "{key}   /   参考模型  {:.0} mm",
                drive.diameter(s.dynamics.fans)
            ),
        };
        self.text((52, 131, 484, 24), &caption, 14, true, TEAL, DT_CENTER);
        let choices = if slot.is_some() {
            ["从机箱内看", "从机箱外看"]
        } else {
            ["正面", "背面"]
        };
        // A manual orbit may have crossed to the other side of the rotor.
        let (_, _, _, facing, _, _) = a.view.fan_pose();
        self.block(164, 605, 260, 37, 8, FILL);
        for (i, area) in FACES.into_iter().enumerate() {
            let selected = (facing < 0.) == (i == 1);
            if selected {
                self.block(area.0, area.1, area.2, area.3, 8, TEAL);
            }
            self.text(
                area,
                choices[i],
                14,
                true,
                if selected { BACK } else { SOFT },
                DT_CENTER,
            );
        }
        let support =
            (facing < 0.) ^ slot.is_some_and(|p| s.dynamics.fans.positions[p as usize].flipped);
        let face = if facing.abs() < 0.15 {
            "侧面视角"
        } else if support {
            "背面   ·   电机支撑侧"
        } else {
            "正面   ·   开放侧"
        };
        self.block(196, 650, 196, 32, 8, BACK);
        self.text((196, 650, 196, 32), face, 13, false, SOFT, DT_CENTER);

        self.inspector_frame("风扇详情");
        self.block(770, 102, 103, 26, 7, TINT);
        self.text((770, 102, 103, 26), key, 13, true, TEAL, DT_CENTER);
        self.block(X, 136, W, 1, 0, RULE);
        let adjustable = matches!(drive, Drive::Cpu | Drive::Header(_));
        self.name_text(
            (X, 146, if adjustable { 246 } else { W }, 32),
            &name(s, drive),
            17,
            true,
            INK,
            DT_LEFT,
        );
        if adjustable {
            self.fan_button(RENAME, "改名", TINT, TEAL);
        }

        self.block(X, 190, W, 102, 10, 0xeef8f6);
        self.text((X + 16, 198, 140, 26), "实时转速", 14, true, SOFT, DT_LEFT);
        self.text(
            (X + 14, 224, 180, 53),
            &rpm(n),
            if n.is_some() { 30 } else { 27 },
            true,
            INK,
            DT_LEFT,
        );
        let live = n.is_some_and(|v| v > 0);
        let tint = if live { TEAL } else { SOFT };
        self.fan_icon(
            X + 251,
            222,
            15,
            a.view.fan_phase(drive),
            if live || drive == Drive::Psu {
                TEAL
            } else {
                0x9fb6b6
            },
        );
        self.text(
            (X + 195, 246, 112, 28),
            state(s, drive, n),
            14,
            true,
            tint,
            DT_CENTER,
        );
        self.block(X, 444, W, 1, 0, RULE);
        match drive {
            Drive::Header(_) => {
                let loc = slot.expect("model fan slot");
                let spec = s.dynamics.fans.positions[loc as usize];
                self.title(304, "安装规格", loc.name());
                self.item(
                    337,
                    "风扇尺寸",
                    &format!("{} mm", s.dynamics.fans.diameter(loc)),
                );
                self.item(
                    368,
                    "扇叶与安装",
                    &format!("{}   /   {}", spec.blade(), spec.mount()),
                );
                self.item(
                    399,
                    spec.flow(),
                    if spec.intake() {
                        "机箱外  →  机箱内"
                    } else {
                        "机箱内  →  机箱外"
                    },
                );
            }
            Drive::Cpu => {
                self.title(304, "CPU 监测", "处理器");
                self.item(337, "封装温度", &temp(s, snap.cpu.map(|m| m.temp_c)));
                self.item(368, "封装功耗", &watts(snap.cpu, snap.cpu_detail.package_w));
                self.item(
                    399,
                    "占用率",
                    &snap
                        .cpu
                        .map_or_else(|| "—".to_owned(), |m| format!("{}%", m.usage)),
                );
            }
            Drive::Gpu(i) => {
                self.title(304, "显卡监测", &format!("风扇通道 {}", i + 1));
                self.item(337, "GPU 温度", &temp(s, snap.gpu.map(|m| m.temp_c)));
                self.item(368, "整卡功耗", &watts(snap.gpu, snap.gpu_detail.package_w));
                self.item(
                    399,
                    "占用率",
                    &snap
                        .gpu
                        .map_or_else(|| "—".to_owned(), |m| format!("{}%", m.usage)),
                );
                self.title(457, "其余风扇", source(snap.group(Hardware::Gpu)));
                for (row, j) in (0..3).filter(|&j| j != i).enumerate() {
                    self.item(
                        494 + row as i32 * 34,
                        &format!("显卡风扇 {}", j + 1),
                        &rpm(reading(s, snap, Drive::Gpu(j))),
                    );
                }
                self.text(
                    (X, 570, W, 30),
                    "各通道独立显示，横线表示没有读数。",
                    13,
                    false,
                    SOFT,
                    DT_LEFT,
                );
            }
            Drive::Psu => {
                self.title(304, "电源信息", "参考模型");
                self.item(337, "规格", "ATX");
                self.item(368, "风扇尺寸", "120 mm");
                self.item(
                    399,
                    "动画",
                    if a.view.motion_allowed() && s.dynamics.spin {
                        "已开启"
                    } else {
                        "已暂停"
                    },
                );
                self.title(457, "转速来源", "无独立测点");
                self.wrap(
                    X,
                    495,
                    W,
                    67,
                    "电源风扇按固定速度演示。当前没有实测转速，动画快慢与电源负载无关。",
                    SOFT,
                );
            }
        }
        if adjustable {
            let current = header(s, drive);
            self.title(452, "转速接口", source(snap.group(Hardware::Fans)));
            self.block(X, BIND.1, W, BIND.3, 7, FILL);
            self.name_text(
                (X + 12, BIND.1, 212, BIND.3),
                current.unwrap_or("未绑定"),
                14,
                true,
                INK,
                DT_LEFT,
            );
            self.text(
                (RIGHT - 80, BIND.1, 67, BIND.3),
                if snap.fans.is_empty() && (slot.is_none() || current.is_none()) {
                    "暂无接口"
                } else if current.is_some() {
                    "更换接口"
                } else {
                    "绑定接口"
                },
                13,
                true,
                TEAL,
                DT_RIGHT,
            );
            if slot.is_some() {
                self.fan_button(CONFIG, "风扇配置", TEAL, BACK);
            }
            let note = if snap.fans.is_empty() {
                "暂未读到风扇接口，请检查风扇采集来源。"
            } else if shared(s, drive) {
                "多个位置共用此接口，显示同一转速。"
            } else if drive == Drive::Cpu {
                "此接口与底座的 CPU 转速栏共用。"
            } else if current.is_none() {
                "按实际接线选择接口，绑定后显示转速。"
            } else if n.is_none() {
                "未读到接口转速，请检查接线和采集来源。"
            } else {
                "更改绑定只影响显示，不调节实际转速。"
            };
            self.wrap(X, 540, if slot.is_some() { 168 } else { W }, 60, note, SOFT);
        }
        self.block(X, 613, W, 1, 0, RULE);
        for (area, label, action) in STEPS {
            let (bg, fg) = if action == Action::Close {
                (TINT, TEAL)
            } else {
                (FILL, INK)
            };
            self.fan_button(area, label, bg, fg);
        }
    }

    fn fan_button(&self, (x, y, w, h): Area, label: &str, bg: u32, fg: u32) {
        self.block(x, y, w, h, 8, bg);
        self.text((x, y, w, h), label, 14, true, fg, DT_CENTER);
    }

    // Project the fan's local inward normal. Reversing blade pitch or
    // installation direction reverses both streams. The phase comes from
    // the rotor itself, so a stop never leaves an independent timer running.
    fn airflow(&self, a: &App, slot: FanSlot, n: Option<u16>) {
        let (x, y, r, facing, dx, dy) = a.view.fan_pose();
        let spec = a.settings.dynamics.fans.positions[slot as usize];
        let dir = if spec.intake() { 1. } else { -1. };
        let phase = if n.is_some_and(|rpm| rpm > 0)
            && a.settings.dynamics.spin
            && a.view.motion_allowed()
        {
            (a.view.fan_phase(Drive::Header(slot as usize)) * 2. / std::f32::consts::TAU).fract()
        } else {
            0.
        };
        let ink = if spec.intake() { TEAL } else { 0x365d89 };
        let spread = dx.hypot(dy);
        let (vx, vy) = if spread < 0.14 {
            (0., 1.)
        } else {
            (dir * dx / spread, dir * dy / spread)
        };
        let cx = x as f32;
        let cy = (y + twin::TOP) as f32;
        // Keep the arrows in the margins instead of clipping the frame's
        // square corners. The direction still follows the projected axis.
        for side in [-1., 1.] {
            let u = cx + side * (r + 58.);
            let v = cy;
            if spread < 0.14 {
                // Dot = coming towards the viewer. Cross = flowing away.
                let (u, v) = (u.round() as i32, v.round() as i32);
                if !(30..555).contains(&u) || !(180..576).contains(&v) {
                    continue;
                }
                let radius = (9. + phase * 5.).round() as i32;
                self.block(
                    u - radius,
                    v - radius,
                    radius * 2,
                    radius * 2,
                    radius,
                    mix_color(ink, BACK, phase),
                );
                self.block(
                    u - radius + 2,
                    v - radius + 2,
                    radius * 2 - 4,
                    radius * 2 - 4,
                    radius - 2,
                    BACK,
                );
                if facing * dir > 0. {
                    self.block(u - 3, v - 3, 6, 6, 3, ink)
                } else {
                    self.line((u - 4, v - 4), (u + 4, v + 4), ink);
                    self.line((u + 4, v - 4), (u - 4, v + 4), ink);
                }
                continue;
            }
            for i in -2..=1 {
                let stride = i as f32 + phase;
                let t = stride * 21.;
                let p = u + vx * t;
                let q = v + vy * t;
                if !(27.0..557.0).contains(&p) || !(180.0..585.0).contains(&q) {
                    continue;
                }
                let tip = [
                    (-6., -9.),
                    (3., 0.),
                    (-6., 9.),
                    (-1., 9.),
                    (8., 0.),
                    (-1., -9.),
                ]
                .map(|(f, d)| {
                    (
                        (p + vx * f - vy * d).round() as i32,
                        (q + vy * f + vx * d).round() as i32,
                    )
                });
                self.poly(&tip, mix_color(ink, 0xe3f5f3, 0.1 + 0.42 * stride.abs()));
            }
        }
    }
}

fn mix_color(base: u32, target: u32, t: f32) -> u32 {
    let channel = |n: u32| {
        let a = ((base >> n) & 255) as f32;
        let b = ((target >> n) & 255) as f32;
        ((a + (b - a) * t).round() as u32) << n
    };
    channel(16) | channel(8) | channel(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ch270::model::Metrics;

    #[test]
    fn fan_hits_are_limited_to_the_actions_visible_for_each_drive() {
        for drive in [Drive::Cpu, Drive::Header(5), Drive::Psu, Drive::Gpu(1)] {
            let button = |x, y| hit(drive, false, x, y);
            let editable = matches!(drive, Drive::Header(_) | Drive::Cpu);
            assert_eq!(
                button(886, 162),
                Some(if editable {
                    Action::FanRename
                } else {
                    Action::Body
                })
            );
            assert_eq!(
                button(700, 504),
                Some(if editable {
                    Action::FanBinding
                } else {
                    Action::Body
                })
            );
            assert_eq!(
                button(840, 566),
                Some(if drive.slot().is_some() {
                    Action::FanConfigure
                } else {
                    Action::Body
                })
            );
            assert_eq!(button(654, 645), Some(Action::FanPrevious));
            assert_eq!(button(760, 645), Some(Action::FanNext));
            assert_eq!(button(868, 645), Some(Action::Close));
            assert_eq!(button(296, 310), None);
            assert_eq!(button(200, 612), Some(Action::Body));
            assert_eq!(button(340, 612), Some(Action::FanFlip));
            assert_eq!(hit(drive, true, 200, 612), Some(Action::FanFlip));
        }
    }

    #[test]
    fn gpu_fan_cards_follow_projection_without_renumbering_missing_channels() {
        let mut pins = [Some((466, 310)), Some((299, 310)), Some((132, 310)), None];
        for (x, i) in [(125, 2), (295, 1), (465, 0)] {
            assert_eq!(
                gpu_hit(pins, x, 162),
                Some(Action::InspectFan(Drive::Gpu(i)))
            );
            assert_eq!(
                gpu_hit(pins, 650 + 106 * i as i32, 547),
                Some(Action::InspectFan(Drive::Gpu(i)))
            );
        }
        pins[1] = None;
        assert_eq!(
            gpu_hit(pins, 210, 162),
            Some(Action::InspectFan(Drive::Gpu(2)))
        );
        pins.swap(0, 2);
        assert_eq!(
            gpu_hit(pins, 210, 162),
            Some(Action::InspectFan(Drive::Gpu(0)))
        );
        assert_eq!(gpu_hit([None; 4], 295, 162), None);
        assert_eq!(gpu_hit(pins, 300, 590), Some(Action::Body));
    }

    #[test]
    fn per_fan_values_distinguish_missing_stopped_shared_and_illustrative() {
        let mut s = Settings::default();
        let mut snap = Snapshot::default();
        let slot = FanSlot::SideMiddle;
        let drive = Drive::Header(slot as usize);
        assert_eq!(state(&s, drive, reading(&s, &snap, drive)), "未绑定");
        s.dynamics.fans.positions[slot as usize].installed = true;
        s.dynamics.set_header(slot, Some("System 2".into()));
        assert_eq!(state(&s, drive, reading(&s, &snap, drive)), "暂无读数");
        snap.fans.insert("System 2".into(), 0);
        assert_eq!(state(&s, drive, reading(&s, &snap, drive)), "已停转");
        assert!(!shared(&s, drive));
        s.dynamics
            .set_header(FanSlot::Bottom, Some("System 2".into()));
        assert!(shared(&s, drive));
        s.dynamics.fans.positions[FanSlot::Bottom as usize].installed = false;
        assert!(!shared(&s, drive));
        snap.gpu_detail.rpm = [Some(810), None, Some(0)];
        assert_eq!(reading(&s, &snap, Drive::Gpu(0)), None);
        snap.gpu = Some(Metrics {
            temp_c: 51.,
            watts: 83,
            usage: 62,
            mhz: 1900,
        });
        assert_eq!(reading(&s, &snap, Drive::Gpu(0)), Some(810));
        assert_eq!(reading(&s, &snap, Drive::Gpu(1)), None);
        assert_eq!(reading(&s, &snap, Drive::Gpu(2)), Some(0));
        assert_eq!(reading(&s, &snap, Drive::Psu), None);
        assert_eq!(state(&s, Drive::Psu, None), "示意动画");
    }
}
