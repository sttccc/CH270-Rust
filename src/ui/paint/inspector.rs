//! Hardware inspection follows the view selection, never the base's page.
use super::*;
use ch270::model::{Metrics, Snapshot};

const LEFT: i32 = 584;
const X: i32 = LEFT + 21;
const W: i32 = 310;
const RIGHT: i32 = X + W;
const TAB: i32 = W / 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::ui) enum Action {
    Tab(Part),
    Close,
    Disk(i32),
    FlipBoard,
    Body,
}

fn hit_at(part: Part, disks: usize, x: i32, y: i32) -> Option<Action> {
    if !twin::DETAILS.contains(&part) || !(LEFT..936).contains(&x) || !(86..678).contains(&y) {
        return None;
    }
    Some(if (883..921).contains(&x) && (96..134).contains(&y) {
        Action::Close
    } else if (X..RIGHT).contains(&x) && (143..177).contains(&y) {
        Action::Tab(twin::DETAILS[((x - X) / TAB) as usize])
    } else if matches!(part, Part::Board | Part::Storage)
        && (773..RIGHT).contains(&x)
        && (627..665).contains(&y)
    {
        Action::FlipBoard
    } else if part == Part::Storage
        && disks > 1
        && (187..223).contains(&y)
        && (845..RIGHT).contains(&x)
    {
        Action::Disk(if x < 880 { -1 } else { 1 })
    } else {
        Action::Body
    })
}

pub(in crate::ui) fn hit(a: &App, x: i32, y: i32) -> Option<Action> {
    let (part, shift) = a.view.inspector_pose()?;
    let action = hit_at(
        part,
        a.status.snapshot.disks.len(),
        x - shift,
        y + twin::TOP,
    )?;
    Some(if a.view.details() {
        action
    } else {
        Action::Body
    })
}

fn show<T>(v: Option<T>, f: impl FnOnce(T) -> String) -> String {
    v.map_or_else(|| "—".into(), f)
}
fn temp(s: &Settings, v: Option<f32>) -> String {
    show(v, |c| {
        format!("{:.1} {}", s.unit.convert(c), s.unit.label())
    })
}
fn pct(v: Option<f32>) -> String {
    show(v, |p| format!("{p:.1}%"))
}
fn clock(v: Option<u32>) -> String {
    show(v, |mhz| format!("{mhz} MHz"))
}
fn rpm(v: Option<u16>) -> String {
    show(v, |n| format!("{n} RPM"))
}
fn gib(v: Option<f32>) -> String {
    show(v, |n| format!("{n:.1} GiB"))
}

impl Canvas {
    pub(super) fn inspector(&self, a: &App, p: Part) {
        let snap = &a.status.snapshot;
        let source = a.status.active.map_or("等待采样", Source::label);
        self.block(LEFT - 5, 85, 362, 601, 20, 0xeff5f5);
        self.block(LEFT - 1, 85, 354, 594, 17, 0xd8e6e5);
        self.block(LEFT, 86, 352, 592, 16, BACK);
        self.text((X, 95, 102, 40), "硬件详情", 18, true, INK, DT_LEFT);
        self.block(710, 103, 86, 24, 6, TINT);
        self.text((710, 103, 86, 24), source, 12, true, TEAL, DT_CENTER);
        self.text((800, 100, 78, 30), "F4 切换", 12, false, SOFT, DT_CENTER);
        self.text((883, 96, 38, 38), "×", 23, false, SOFT, DT_CENTER);
        self.block(X, 143, W, 34, 8, FILL);
        for (i, (part, label)) in twin::DETAILS
            .into_iter()
            .zip(["CPU", "GPU", "主板", "内存", "硬盘"])
            .enumerate()
        {
            let x = X + i as i32 * TAB;
            if p == part {
                self.block(x, 143, TAB, 34, 8, TEAL);
            }
            self.text(
                (x, 143, TAB, 34),
                label,
                14,
                true,
                if p == part { BACK } else { SOFT },
                DT_CENTER,
            );
        }

        let name = match p {
            Part::Gpu => &snap.gpu_detail.name,
            Part::Cpu => &snap.cpu_detail.name,
            Part::Board => &snap.board.name,
            Part::Memory => "系统物理内存",
            Part::Storage => "存储设备",
            _ => return,
        };
        let name = if name.is_empty() { p.label() } else { name };
        self.text(
            (X, 185, W, 38),
            name,
            if name.chars().count() > 29 { 15 } else { 17 },
            true,
            INK,
            DT_LEFT,
        );

        let note = match p {
            Part::Cpu => self.cpu_detail(a, snap),
            Part::Gpu => self.gpu_detail(a, snap),
            Part::Board => self.board_detail(a, snap),
            Part::Memory => self.memory_detail(a, snap),
            Part::Storage => self.disk_detail(a, snap),
            _ => return,
        };
        self.block(X, 614, W, 1, 0, RULE);
        if matches!(p, Part::Board | Part::Storage) {
            let (side, button) = if a.view.board_rear() {
                ("背面  ·  M2_4", "查看正面  M2_1–3")
            } else {
                ("正面  ·  M2_1 / 2 / 3", "查看背面  M2_4")
            };
            self.text((X, 620, 164, 25), side, 13, true, INK, DT_LEFT);
            self.text((X, 644, 164, 24), note, 12, false, SOFT, DT_LEFT);
            self.block(773, 627, 142, 38, 8, TINT);
            self.text((773, 627, 142, 38), button, 14, true, TEAL, DT_CENTER);
            return;
        }
        self.wrap(
            X,
            625,
            W,
            45,
            if a.status.active.is_none() {
                "正在等待读数。按 F2 查看采集来源与连接状态。"
            } else {
                note
            },
            SOFT,
        );
    }

    fn summary(&self, values: [(&str, String); 3]) {
        self.block(X, 230, W, 74, 10, 0xeef8f6);
        for (i, (label, value)) in values.into_iter().enumerate() {
            let x = X + 103 * i as i32;
            if i != 0 {
                self.block(x, 245, 1, 43, 0, 0xd1e6e2);
            }
            self.text((x, 236, 103, 25), label, 13, false, SOFT, DT_CENTER);
            self.text(
                (x, 258, 103, 36),
                &value,
                if value.len() > 8 { 16 } else { 18 },
                true,
                INK,
                DT_CENTER,
            );
        }
    }
    fn processor(&self, s: &Settings, m: Option<Metrics>, watts: Option<f32>) {
        self.summary([
            ("温度", temp(s, m.map(|m| m.temp_c))),
            (
                "功耗",
                show(watts.or_else(|| m.map(|v| v.watts as f32)), |v| {
                    format!("{v:.1} W")
                }),
            ),
            ("占用率", show(m, |v| format!("{}%", v.usage))),
        ]);
    }
    fn title(&self, y: i32, name: &str, right: &str) {
        self.block(X, y + 8, 3, 14, 1, ACCENT);
        self.text((X + 11, y, 139, 30), name, 14, true, INK, DT_LEFT);
        self.text((X + 148, y, 162, 30), right, 12, false, SOFT, DT_RIGHT);
    }
    fn pair(&self, y: i32, values: [(&str, String); 2]) {
        for (i, (name, text)) in values.into_iter().enumerate() {
            let x = X + 163 * i as i32;
            self.text((x, y, 67, 31), name, 13, false, SOFT, DT_LEFT);
            self.text((x + 60, y, 87, 31), &text, 14, true, INK, DT_RIGHT);
        }
    }
    fn item(&self, y: i32, name: &str, text: &str) {
        self.text((X, y, 160, 30), name, 14, false, SOFT, DT_LEFT);
        self.text((X + 134, y, 176, 30), text, 15, true, INK, DT_RIGHT);
    }
    fn gauge(&self, y: i32, percent: Option<f32>) {
        self.block(X, y, W, 5, 2, RULE);
        if let Some(v) = percent {
            let fill = (v.clamp(0., 100.) * W as f32 / 100.).round() as i32;
            if fill > 0 {
                self.block(X, y, fill, 5, 2, ACCENT);
            }
        }
    }

    fn gpu_detail(&self, a: &App, snap: &Snapshot) -> &'static str {
        let d = &snap.gpu_detail;
        let s = &a.settings;
        self.processor(s, snap.gpu, d.package_w);
        self.pair(
            312,
            [
                ("热点", temp(s, d.hotspot_c)),
                ("显存结温", temp(s, d.vram_c)),
            ],
        );
        self.pair(
            344,
            [
                ("核心", clock(snap.gpu.map(|g| g.mhz.into()))),
                ("显存", clock(d.vram_mhz)),
            ],
        );
        let used = match (d.used_mib, d.total_mib) {
            (Some(m), Some(t)) => format!("{m:.0} / {t:.0} MiB"),
            _ => show(d.used_mib, |m| format!("{m:.0} MiB")),
        };
        self.title(383, "显存占用", &used);
        let load = d
            .vram_load
            .or_else(|| Some(d.used_mib? / d.total_mib? * 100.));
        self.gauge(416, load);
        self.pair(
            426,
            [("占用率", pct(load)), ("控制器", pct(d.controller_load))],
        );
        self.pair(
            456,
            [("视频引擎", pct(d.video_load)), ("总线", pct(d.bus_load))],
        );
        self.title(498, "显卡风扇", "模型从上到下排列");
        for (i, n) in d.rpm.into_iter().enumerate() {
            let x = X + 106 * i as i32;
            self.block(x, 534, 98, 68, 8, FILL);
            self.fan_icon(
                x + 20,
                553,
                11,
                a.view.fan_phase(Drive::Gpu(i)),
                if n.is_some_and(|v| v > 0) {
                    TEAL
                } else {
                    0x9eb2b4
                },
            );
            self.text(
                (x + 37, 538, 60, 28),
                &format!("风扇 {}", i + 1),
                13,
                true,
                SOFT,
                DT_LEFT,
            );
            self.text(
                (x + 2, 565, 94, 30),
                &rpm(n),
                15,
                true,
                if n.is_some() { INK } else { DIM },
                DT_CENTER,
            );
        }
        if a.status.active == Some(Source::DeepCool) {
            "原厂服务未提供显卡转速。按 F2 切换到 PawnIO 或 HWiNFO 查看可用数据。"
        } else {
            "0 RPM 表示停转，横线表示缺少读数。编号按传感器排列，实物位置可能不同。"
        }
    }

    fn cpu_detail(&self, a: &App, snap: &Snapshot) -> &'static str {
        let d = &snap.cpu_detail;
        let s = &a.settings;
        self.processor(s, snap.cpu, d.package_w);
        self.pair(
            315,
            [
                ("CCD 1", temp(s, d.ccd_c[0])),
                ("CCD 2", temp(s, d.ccd_c[1])),
            ],
        );
        self.pair(
            349,
            [
                (
                    "频率",
                    clock(snap.cpu.filter(|m| m.mhz > 0).map(|m| m.mhz.into())),
                ),
                ("风扇", rpm(snap.fans.get(&s.fan).copied())),
            ],
        );
        self.title(392, "各核心频率", "MHz");
        if d.cores.is_empty() {
            self.wrap(
                X,
                441,
                W,
                80,
                if a.status.active == Some(Source::PawnIo) && !a.admin {
                    "当前为普通权限。请以管理员身份运行以读取处理器和主板数据。"
                } else {
                    "当前来源未提供各核心的独立频率。按 F2 查看传感器来源。"
                },
                SOFT,
            );
        } else {
            let peak = d.cores.iter().map(|(_, v)| *v).max().unwrap_or(1);
            for (i, (index, mhz)) in d.cores.iter().take(16).enumerate() {
                let x = X + 79 * (i as i32 % 4);
                let y = 430 + 45 * (i as i32 / 4);
                self.text(
                    (x, y, 27, 24),
                    &format!("#{index}"),
                    12,
                    false,
                    SOFT,
                    DT_LEFT,
                );
                self.text(
                    (x + 27, y, 40, 24),
                    &mhz.to_string(),
                    14,
                    true,
                    INK,
                    DT_RIGHT,
                );
                self.block(x, y + 27, 67, 3, 1, RULE);
                self.block(
                    x,
                    y + 27,
                    (67 * i32::from(*mhz) / i32::from(peak)).max(1),
                    3,
                    1,
                    ACCENT,
                );
            }
        }
        "最多显示前 16 个核心，色条按本次最高频率缩放。风扇跟随底座选定的接口。"
    }

    fn board_detail(&self, a: &App, snap: &Snapshot) -> &'static str {
        let b = &snap.board;
        let s = &a.settings;
        self.summary([
            ("系统", temp(s, b.system_c)),
            ("供电 MOS", temp(s, b.vrm_c)),
            ("芯片组", temp(s, b.chipset_c)),
        ]);
        self.title(323, "风扇接口", &format!("{} 路  /  RPM", snap.fans.len()));
        if snap.fans.is_empty() {
            self.wrap(
                X,
                385,
                W,
                100,
                "没有主板风扇读数。使用 PawnIO 读取主板时，请以管理员身份运行。",
                SOFT,
            );
        }
        for (i, (name, n)) in snap.fans.iter().take(12).enumerate() {
            let x = X + 160 * (i as i32 % 2);
            let y = 363 + 40 * (i as i32 / 2);
            self.block(x, y, 150, 33, 6, FILL);
            self.text((x + 7, y, 91, 33), name, 12, false, SOFT, DT_LEFT);
            self.text(
                (x + 99, y, 43, 33),
                &n.to_string(),
                14,
                true,
                if *n > 0 { TEAL } else { DIM },
                DT_RIGHT,
            );
        }
        "按 F3 绑定机箱风扇"
    }

    fn memory_detail(&self, a: &App, snap: &Snapshot) -> &'static str {
        let m = &snap.memory;
        let total = m.used_gib.zip(m.available_gib).map(|(u, f)| u + f);
        self.summary([
            ("物理总量", gib(total)),
            ("已用", gib(m.used_gib)),
            ("剩余", gib(m.available_gib)),
        ]);
        self.title(328, "物理内存占用", &pct(m.load));
        self.gauge(371, m.load);
        self.item(398, "内存频率", &clock(m.clock_mhz));
        self.title(459, "温度传感器", "最高温度用于着色");
        if m.temps_c.is_empty() {
            self.item(504, "内存温度", "暂无读数");
        }
        for (i, t) in m.temps_c.iter().take(4).enumerate() {
            let x = X + 160 * (i as i32 % 2);
            let y = 500 + 46 * (i as i32 / 2);
            self.block(x, y, 150, 38, 7, FILL);
            self.text(
                (x + 9, y, 57, 38),
                &format!("测点 {}", i + 1),
                13,
                false,
                SOFT,
                DT_LEFT,
            );
            self.text(
                (x + 68, y, 71, 38),
                &temp(&a.settings, Some(*t)),
                15,
                true,
                INK,
                DT_RIGHT,
            );
        }
        "总量由系统已用和剩余物理内存相加得出。模型上的两条内存不代表实际插槽数量。"
    }

    fn disk_detail(&self, a: &App, snap: &Snapshot) -> &'static str {
        let n = snap.disks.len();
        let Some(d) = snap.disks.get(a.disk_index) else {
            self.wrap(
                X,
                248,
                W,
                96,
                "暂无硬盘读数。使用 PawnIO 时，打开此页后会在下一次采样中检测硬盘。",
                SOFT,
            );
            return "可独立查看插槽位置";
        };
        if n > 1 {
            self.text(
                (738, 187, 97, 36),
                &format!("{} / {n}", a.disk_index + 1),
                14,
                true,
                SOFT,
                DT_RIGHT,
            );
            for (x, text) in [(845, "‹"), (881, "›")] {
                self.block(x, 189, 32, 32, 6, TINT);
                self.text((x, 188, 32, 32), text, 24, true, TEAL, DT_CENTER);
            }
        }
        self.block(X, 231, W, 60, 9, FILL);
        self.text((X + 13, 231, W - 26, 60), &d.name, 16, true, INK, DT_LEFT);
        self.item(312, "硬盘温度", &temp(&a.settings, d.temp_c));
        self.item(354, "总容量", &show(d.size_gb, |n| format!("{n:.1} GB")));
        self.item(396, "空间占用", &pct(d.load));
        self.gauge(438, d.load);
        self.title(472, "实时读写", if n > 1 { "←  →  切换硬盘" } else { "" });
        for (y, label, value) in [(514, "读取", d.read_mb_s), (554, "写入", d.write_mb_s)] {
            self.item(y, label, &show(value, |v| format!("{v:.2} MB/s")));
        }
        if a.status.active == Some(Source::DeepCool) {
            "原厂读数未标明对应硬盘"
        } else {
            "磁盘顺序与槽位无关"
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn inspector_intercepts_only_its_visible_bounds_and_controls() {
        for (i, p) in twin::DETAILS.into_iter().enumerate() {
            assert_eq!(
                hit_at(Part::Gpu, 3, X + TAB * i as i32 + TAB / 2, 160),
                Some(Action::Tab(p))
            );
        }
        assert_eq!(hit_at(Part::Storage, 3, 894, 206), Some(Action::Disk(1)));
        assert_eq!(hit_at(Part::Storage, 1, 894, 206), Some(Action::Body));
        for p in [Part::Board, Part::Storage] {
            assert_eq!(hit_at(p, 0, 842, 645), Some(Action::FlipBoard));
        }
        assert_eq!(hit_at(Part::Gpu, 2, 842, 645), Some(Action::Body));
        assert_eq!(hit_at(Part::Gpu, 1, 900, 115), Some(Action::Close));
        assert_eq!(hit_at(Part::Cpu, 1, 500, 300), None);
        assert_eq!(hit_at(Part::Empty, 1, 900, 115), None);
    }
}
