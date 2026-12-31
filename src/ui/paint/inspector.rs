//! Hardware inspection follows the view selection, never the base's page.
use super::*;
use ch270::model::{GroupStatus, Metrics, Snapshot};

pub(super) const LEFT: i32 = 584;
pub(super) const X: i32 = LEFT + 21;
pub(super) const W: i32 = 310;
pub(super) const RIGHT: i32 = X + W;
const TAB: i32 = W / 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::ui) enum Action {
    Tab(Part),
    Close,
    Back,
    Sources(Hardware),
    Rename,
    Disk(i32),
    Assign(Option<usize>),
    Locate(usize),
    ToggleGpu,
    ToggleLid,
    FlipBoard,
    FanPrevious,
    FanNext,
    SelectFan,
    FanFlip,
    FanConfigure,
    FanCurves,
    FanBinding,
    FanRename,
    Body,
}

impl App {
    pub(in crate::ui) fn inspector_key(&self) -> Option<NameKey> {
        self.detail_key(self.view.selected)
    }

    // The outgoing inspector still shows its old part while sliding away.
    pub(in crate::ui) fn detail_key(&self, part: Part) -> Option<NameKey> {
        Some(match part {
            Part::Cpu => NameKey::Cpu,
            Part::Gpu => NameKey::Gpu,
            Part::Board => NameKey::Board,
            Part::Memory => NameKey::Memory,
            Part::Storage => NameKey::Disk(self.status.snapshot.disk_key(self.disk_index)?.clone()),
            _ => return None,
        })
    }
}

fn rename_area(part: Part) -> (i32, i32, i32, i32) {
    if part == Part::Storage {
        // Leave the disk selection counter and both arrow buttons above.
        (RIGHT - 64, 239, 54, 32)
    } else {
        (RIGHT - 54, 189, 54, 32)
    }
}

pub(in crate::ui) fn group_for(part: Part) -> Option<Hardware> {
    Some(match part {
        Part::Cpu => Hardware::Cpu,
        Part::Gpu => Hardware::Gpu,
        Part::Board => Hardware::Board,
        Part::Memory => Hardware::Memory,
        Part::Storage => Hardware::Storage,
        Part::Fan | Part::Top | Part::Side | Part::Bottom => Hardware::Fans,
        _ => return None,
    })
}

fn hit_at(part: Part, disks: usize, x: i32, y: i32) -> Option<Action> {
    if !twin::DETAILS.contains(&part) || !(LEFT..936).contains(&x) || !(86..678).contains(&y) {
        return None;
    }
    let (ex, ey, ew, eh) = rename_area(part);
    Some(if (883..921).contains(&x) && (96..134).contains(&y) {
        Action::Close
    } else if (707..813).contains(&x) && (100..130).contains(&y) {
        Action::Sources(group_for(part)?)
    } else if (X..RIGHT).contains(&x) && (143..177).contains(&y) {
        Action::Tab(twin::DETAILS[((x - X) / TAB) as usize])
    } else if (part != Part::Storage || disks > 0)
        && (ex..ex + ew).contains(&x)
        && (ey..ey + eh).contains(&y)
    {
        Action::Rename
    } else if matches!(part, Part::Cpu | Part::Gpu)
        && (773..RIGHT).contains(&x)
        && (627..665).contains(&y)
    {
        if part == Part::Cpu {
            Action::ToggleLid
        } else {
            Action::ToggleGpu
        }
    } else if part == Part::Storage
        && disks > 0
        && (X..RIGHT).contains(&x)
        && (335..371).contains(&y)
    {
        let index = ((x - X) / TAB) as usize;
        Action::Assign((index < 4).then_some(index))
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
    if let Some(drive) = a.view.active_fan {
        let action = fan_info::hit(drive, a.view.fan_pose().3 < 0., x, y + twin::TOP)?;
        if action == Action::FanBinding
            && a.status.snapshot.fans.is_empty()
            && drive
                .slot()
                .and_then(|slot| a.settings.dynamics.header(slot))
                .is_none()
        {
            return Some(Action::Body);
        }
        return Some(action);
    }
    let (part, shift) = a.view.inspector_pose()?;
    if part == Part::Gpu
        && !a.view.pcb()
        && !a.view.animating()
        && fan_info::gpu_readout_at(a.view.gpu_pins(), x, y + twin::TOP)
    {
        return Some(Action::Body);
    }
    if part == Part::Board
        && !a.view.animating()
        && let Some(target) = a.view.board_target(x, y)
    {
        return Some(Action::Tab(target));
    }
    if matches!(part, Part::Board | Part::Storage)
        && !a.view.animating()
        && let Some(slot) = a.view.slot_at(x, y)
        && let Some(key) = &a.settings.dynamics.slots[slot]
        && let Some(index) = a.status.snapshot.disk_index(key)
    {
        return Some(Action::Locate(index));
    }
    let action = hit_at(
        part,
        a.status.snapshot.disks.len(),
        x - shift,
        y + twin::TOP,
    )?;
    let disabled = part == Part::Storage
        && matches!(action, Action::Assign(_) | Action::Rename)
        && a.status.snapshot.disk_key(a.disk_index).is_none();
    Some(if a.view.details() && !disabled {
        action
    } else {
        Action::Body
    })
}

fn show<T>(v: Option<T>, f: impl FnOnce(T) -> String) -> String {
    v.map_or_else(|| "—".into(), f)
}
pub(super) fn temp(s: &Settings, v: Option<f32>) -> String {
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
pub(super) fn rpm(v: Option<u16>) -> String {
    show(v, |n| format!("{n} RPM"))
}
pub(super) fn watts(m: Option<Metrics>, package: Option<f32>) -> String {
    show(package.or_else(|| m.map(|v| v.watts.into())), |v| {
        format!("{v:.1} W")
    })
}
fn source(group: &GroupStatus) -> &'static str {
    group.source.map_or(
        if group.issue.is_some() {
            "暂无读数"
        } else {
            "等待采样"
        },
        Source::label,
    )
}
fn gib(v: Option<f32>) -> String {
    show(v, |n| format!("{n:.1} GiB"))
}

type Callout<'a> = (&'a str, String, String, Option<f32>);

impl Canvas {
    pub(super) fn cpu_labels(&self, a: &App, image: &twin::Image) {
        let s = &a.settings;
        let snap = &a.status.snapshot;
        let d = &snap.cpu_detail;
        let package = snap.cpu.map(|v| v.temp_c);
        let (iod, name) = if let Some(c) = d.iod_hotspot_c {
            (Some(c), "热点温度")
        } else if let Some(c) = d.iod_average_c {
            (Some(c), "平均温度")
        } else {
            (None, "无独立读数")
        };
        self.block(36, 80, 518, 30, 6, BACK);
        self.text(
            (46, 80, 306, 30),
            "参考模型  ·  AMD Ryzen 9 9950X",
            15,
            true,
            TEAL,
            DT_LEFT,
        );
        self.text(
            (350, 80, 194, 30),
            "Zen 5    /    16 核 32 线程",
            13,
            false,
            SOFT,
            DT_RIGHT,
        );
        self.callouts(
            s,
            image.cpu_pins,
            [
                ("CPU 封装", temp(s, package), "整体温度".into(), package),
                ("I/O 芯片", temp(s, iod), name.into(), iod),
                ("CCD 1", temp(s, d.ccd_c[0]), "8 核心".into(), d.ccd_c[0]),
                ("CCD 2", temp(s, d.ccd_c[1]), "8 核心".into(), d.ccd_c[1]),
            ],
        );
        if !a.view.delidded() && image.cpu_pins[0].is_some() {
            self.text(
                (56, 586, 480, 32),
                "集成散热顶盖    /    IHS",
                15,
                true,
                TEAL,
                DT_CENTER,
            );
        }
        if image.cpu_pins.iter().all(Option::is_none) {
            self.text(
                (56, 619, 480, 32),
                "旋转到正面查看温度标注",
                14,
                false,
                SOFT,
                DT_CENTER,
            );
        }
    }

    pub(super) fn pcb_labels(&self, a: &App, image: &twin::Image) {
        let s = &a.settings;
        let snap = &a.status.snapshot;
        let d = &snap.gpu_detail;
        let core = snap.gpu.map(|m| m.temp_c);
        let watts = d.package_w.or_else(|| snap.gpu.map(|g| g.watts.into()));
        self.block(36, 80, 518, 30, 6, BACK);
        self.text(
            (46, 80, 356, 30),
            "参考模型  ·  七彩虹 iGame RTX 5060 Ti Ultra Z OC",
            14,
            true,
            TEAL,
            DT_LEFT,
        );
        self.text(
            (403, 80, 141, 30),
            "8 GB   /   GDDR7",
            13,
            false,
            SOFT,
            DT_RIGHT,
        );
        // Projected contacts track the same surface in software and on D3D.
        // Never assign board power to an individual phase or infer missing data.
        let data = [
            ("显存结温", temp(s, d.vram_c), clock(d.vram_mhz), d.vram_c),
            (
                "整卡功耗",
                show(watts, |v| format!("{v:.1} W")),
                "供电区".into(),
                None,
            ),
            ("PCIe 总线负载", pct(d.bus_load), "金手指".into(), None),
            (
                "GPU 核心",
                temp(s, core),
                clock(snap.gpu.filter(|g| g.mhz > 0).map(|g| g.mhz.into())),
                core,
            ),
        ];
        self.callouts(s, image.pcb_pins, data);
    }
    fn callouts(&self, s: &Settings, pins: [Option<(i32, i32)>; 4], data: [Callout; 4]) {
        for (i, (label, value, extra, celsius)) in data.into_iter().enumerate() {
            let Some((u, v)) = pins[i] else {
                continue;
            };
            let v = v + twin::TOP;
            let x = if i % 2 == 0 { 46 } else { 330 };
            let (y, edge, turn) = if i < 2 {
                (127, 193, 215)
            } else {
                (574, 574, 552)
            };
            let tint = celsius.filter(|_| s.dynamics.thermal).map_or(
                if value == "—" { 0x93a6a8 } else { ACCENT },
                twin::thermal_color,
            );
            let stem = x + 109;
            if (196..570).contains(&v) {
                self.line((stem, edge), (stem, turn), TEAL);
                self.line((stem, turn), (u, v), TEAL);
                self.block(u - 6, v - 6, 12, 12, 6, BACK);
                self.block(u - 4, v - 4, 8, 8, 4, tint);
            }
            self.block(x - 1, y - 1, 220, 68, 10, 0xc9dfdd);
            self.block(x, y, 218, 66, 9, BACK);
            self.block(x + 14, y + 15, 8, 8, 4, tint);
            self.text((x + 29, y + 5, 174, 27), label, 13, true, SOFT, DT_LEFT);
            self.text(
                (x + 13, y + 27, 108, 34),
                &value,
                22,
                true,
                if value == "—" { DIM } else { INK },
                DT_LEFT,
            );
            self.text((x + 111, y + 29, 94, 31), &extra, 13, false, TEAL, DT_RIGHT);
        }
    }

    pub(super) fn source_link(&self, x: i32, y: i32, group: &GroupStatus) {
        self.block(x, y, 106, 30, 7, TINT);
        self.text((x + 1, y, 86, 30), source(group), 12, true, TEAL, DT_CENTER);
        self.text((x + 83, y - 1, 20, 30), "›", 18, true, TEAL, DT_CENTER);
    }

    pub(super) fn inspector(&self, a: &App, p: Part) {
        let snap = &a.status.snapshot;
        let Some(hardware) = group_for(p) else { return };
        let group = snap.group(hardware);
        self.inspector_frame("硬件详情");
        self.source_link(707, 100, group);
        self.text((815, 100, 68, 30), "F4 切换", 12, false, SOFT, DT_CENTER);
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

        if p == Part::Storage {
            self.text((X, 185, 130, 38), p.label(), 17, true, INK, DT_LEFT);
        } else if let Some(key) = a.detail_key(p) {
            self.inspector_name(a, p, Some(&key), key.original(snap));
        }

        let note = match p {
            Part::Cpu => {
                self.cpu_detail(a, snap);
                ""
            }
            Part::Gpu => {
                self.gpu_detail(a, snap);
                ""
            }
            Part::Board => self.board_detail(a, snap),
            Part::Memory => self.memory_detail(a, snap),
            Part::Storage => self.disk_detail(a, snap),
            _ => return,
        };
        self.block(X, 614, W, 1, 0, RULE);
        if matches!(p, Part::Cpu | Part::Gpu) {
            let (caption, hint, next) = if p == Part::Cpu && a.view.delidded() {
                ("开盖示意  ·  双 CCD", "每块 CCD 共用一个测温值", "合上顶盖")
            } else if p == Part::Cpu {
                ("CPU  ·  顶盖视图", "点击移除顶盖查看裸片", "移除顶盖")
            } else if a.view.pcb() {
                ("PCB  ·  元件位置示意", "显存共用一个结温读数", "查看整卡")
            } else {
                ("整卡  ·  三风扇散热", "0 RPM 表示停转", "拆开查看 PCB")
            };
            self.text((X, 620, 165, 25), caption, 13, true, INK, DT_LEFT);
            self.text((X, 644, 165, 24), hint, 12, false, SOFT, DT_LEFT);
            self.block(773, 627, 142, 38, 8, TEAL);
            self.text((773, 627, 142, 38), next, 14, true, BACK, DT_CENTER);
            return;
        }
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
            if group.source.is_none() {
                "正在等待读数。在“设置”中查看采集状态。"
            } else {
                note
            },
            SOFT,
        );
    }

    pub(super) fn inspector_frame(&self, title: &str) {
        self.block(LEFT - 5, 85, 362, 601, 20, 0xeff5f5);
        self.block(LEFT - 1, 85, 354, 594, 17, 0xd8e6e5);
        self.block(LEFT, 86, 352, 592, 16, BACK);
        self.text((X, 95, 102, 40), title, 18, true, INK, DT_LEFT);
        self.text((883, 96, 38, 38), "×", 23, false, SOFT, DT_CENTER);
    }

    fn inspector_name(&self, a: &App, part: Part, key: Option<&NameKey>, original: &str) {
        let names = &a.settings.names;
        let (bx, by, bw, bh) = rename_area(part);
        let x = if part == Part::Storage { X + 12 } else { X };
        let width = bx - x - 7;
        if let Some(key) = key
            && let Some(name) = names.get(key)
        {
            self.name_text((x, by - 7, width, 25), name, 17, true, INK, DT_LEFT);
            let warning = names
                .changed(key, &a.status.snapshot)
                .then(|| format!("型号有变  ·  {original}"));
            self.name_text(
                (x, by + 18, width, 20),
                warning.as_deref().unwrap_or(original),
                12,
                false,
                if warning.is_some() { WARN } else { SOFT },
                DT_LEFT,
            );
        } else {
            self.name_text((x, by, width, bh), original, 17, true, INK, DT_LEFT);
        }
        let (bg, fg) = if key.is_some() {
            (TINT, TEAL)
        } else {
            (BACK, DIM)
        };
        self.block(bx, by, bw, bh, 7, bg);
        self.text((bx, by, bw, bh), "改名", 13, true, fg, DT_CENTER);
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
    fn processor(&self, s: &Settings, m: Option<Metrics>, package: Option<f32>) {
        self.summary([
            ("温度", temp(s, m.map(|m| m.temp_c))),
            ("功耗", watts(m, package)),
            ("占用率", show(m, |v| format!("{}%", v.usage))),
        ]);
    }
    pub(super) fn title(&self, y: i32, name: &str, right: &str) {
        self.block(X, y + 8, 3, 14, 1, ACCENT);
        self.text((X + 11, y, 139, 30), name, 14, true, INK, DT_LEFT);
        self.text((X + 148, y, 162, 30), right, 12, false, SOFT, DT_RIGHT);
    }
    fn pair(&self, y: i32, values: [(&str, String); 2]) {
        for (i, (name, text)) in values.into_iter().enumerate() {
            let x = X + 163 * i as i32;
            self.name_text((x, y, 58, 31), name, 13, false, SOFT, DT_LEFT);
            self.text((x + 60, y, 87, 31), &text, 14, true, INK, DT_RIGHT);
        }
    }
    pub(super) fn item(&self, y: i32, name: &str, text: &str) {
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

    fn gpu_detail(&self, a: &App, snap: &Snapshot) {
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
        self.title(498, "显卡风扇转速", "按传感器通道排列");
        self.block(X, 534, W, 68, 8, FILL);
        for (i, n) in d.rpm.into_iter().enumerate() {
            let n = snap.gpu.and(n);
            let x = X + 106 * i as i32;
            if i > 0 {
                self.block(x - 4, 546, 1, 44, 0, RULE);
            }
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
    }

    fn cpu_detail(&self, a: &App, snap: &Snapshot) {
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
                (
                    s.names.get(&NameKey::CpuFan).unwrap_or("风扇"),
                    rpm(snap.fans.get(&s.fan).copied()),
                ),
            ],
        );
        self.title(392, "各核心频率", "MHz");
        if d.cores.is_empty() {
            self.wrap(
                X,
                441,
                W,
                80,
                if snap.group(Hardware::Cpu).source == Some(Source::DeepCool) {
                    "原厂服务未提供 CCD 温度和各核心频率。可在“设置”中选择 PawnIO，并以管理员身份运行。"
                } else if !a.admin
                    && (snap.group(Hardware::Cpu).source == Some(Source::PawnIo) || s.source_for(Hardware::Cpu) == Source::PawnIo)
                {
                    "使用 PawnIO 读取 CCD 温度和各核心频率时，请以管理员身份运行。"
                } else {
                    "当前来源未提供各核心的独立频率。在“设置”中查看数据来源。"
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
    }

    fn board_detail(&self, a: &App, snap: &Snapshot) -> &'static str {
        let b = &snap.board;
        let s = &a.settings;
        self.summary([
            ("系统", temp(s, b.system_c)),
            ("供电 MOS", temp(s, b.vrm_c)),
            ("芯片组", temp(s, b.chipset_c)),
        ]);
        let source = snap
            .group(Hardware::Fans)
            .source
            .map_or("暂无读数", Source::label);
        self.title(
            323,
            "风扇接口",
            &format!("{source}  ·  {} 路  /  RPM", snap.fans.len()),
        );
        if snap.fans.is_empty() {
            self.wrap(
                X,
                385,
                W,
                100,
                "没有主板风扇读数。可在“设置”中选择 PawnIO，并以管理员身份运行以读取主板温度和转速。",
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
        if a.view.board_rear() {
            "翻到正面查看温度标注"
        } else {
            "点击 CPU 查看裸片温度"
        }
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
        let key = snap.disk_key(a.disk_index);
        let slot = key.and_then(|k| a.settings.dynamics.slot_for(k));
        self.block(X, 229, W, 52, 9, FILL);
        let name = if snap.disks.iter().filter(|disk| disk.name == d.name).count() > 1
            && let Some(key) = key
        {
            key.label()
        } else {
            d.name.clone()
        };
        self.inspector_name(
            a,
            Part::Storage,
            a.detail_key(Part::Storage).as_ref(),
            &name,
        );
        self.title(
            294,
            "安装位置",
            if key.is_none() {
                "无法区分物理盘"
            } else if a.preview {
                "预览中临时绑定"
            } else {
                "手动选择  ·  自动保存"
            },
        );
        self.block(X, 335, W, 36, 7, FILL);
        for (i, label) in ["M2_1", "M2_2", "M2_3", "M2_4", "未绑定"]
            .into_iter()
            .enumerate()
        {
            let x = X + TAB * i as i32;
            let selected = key.is_some() && slot.unwrap_or(4) == i;
            if selected {
                self.block(x, 335, TAB, 36, 7, TEAL);
            }
            let tint = if key.is_none() {
                DIM
            } else if selected {
                BACK
            } else {
                SOFT
            };
            self.text((x, 335, TAB, 36), label, 13, true, tint, DT_CENTER);
            if !selected && i < 4 && a.settings.dynamics.slots[i].is_some() {
                self.block(x + 22, 365, 18, 3, 1, ACCENT);
            }
        }
        self.item(385, "硬盘温度", &temp(&a.settings, d.temp_c));
        self.item(418, "总容量", &show(d.size_gb, |n| format!("{n:.1} GB")));
        self.item(451, "空间占用", &pct(d.load));
        self.gauge(486, d.load);
        self.title(499, "实时读写", if n > 1 { "←  →  切换硬盘" } else { "" });
        for (y, label, value) in [(535, "读取", d.read_mb_s), (568, "写入", d.write_mb_s)] {
            self.item(y, label, &show(value, |v| format!("{v:.2} MB/s")));
        }
        if snap.group(Hardware::Storage).source == Some(Source::DeepCool) {
            "原厂未标明磁盘，无法绑定"
        } else if key.is_none() {
            "无法唯一识别此硬盘"
        } else {
            "下划线表示已有其他硬盘"
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rename_button_follows_the_name_row_without_hiding_disk_switches() {
        for p in [Part::Cpu, Part::Gpu, Part::Board, Part::Memory] {
            assert_eq!(hit_at(p, 0, 888, 205), Some(Action::Rename));
            assert_eq!(hit_at(p, 0, 853, 205), Some(Action::Body));
        }
        assert_eq!(hit_at(Part::Storage, 2, 888, 205), Some(Action::Disk(1)));
        assert_eq!(hit_at(Part::Storage, 2, 878, 255), Some(Action::Rename));
        assert_eq!(hit_at(Part::Storage, 1, 878, 255), Some(Action::Rename));
        assert_eq!(hit_at(Part::Storage, 0, 878, 255), Some(Action::Body));
        assert_eq!(hit_at(Part::Storage, 1, 878, 271), Some(Action::Body));
    }

    #[test]
    fn inspector_intercepts_only_its_visible_bounds_and_controls() {
        for (i, p) in twin::DETAILS.into_iter().enumerate() {
            assert_eq!(
                hit_at(p, 3, 758, 114),
                Some(Action::Sources(Hardware::ALL[i]))
            );
            assert_eq!(hit_at(p, 3, 843, 114), Some(Action::Body));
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
        for x in [654, 760, 866] {
            assert_eq!(hit_at(Part::Gpu, 2, x, 560), Some(Action::Body));
        }
        assert_eq!(hit_at(Part::Gpu, 2, 842, 645), Some(Action::ToggleGpu));
        assert_eq!(hit_at(Part::Cpu, 2, 842, 645), Some(Action::ToggleLid));
        for i in 0..5 {
            assert_eq!(
                hit_at(Part::Storage, 1, X + TAB * i + 9, 350),
                Some(Action::Assign((i < 4).then_some(i as usize)))
            );
        }
        assert_eq!(hit_at(Part::Storage, 0, X + 9, 350), Some(Action::Body));
        assert_eq!(hit_at(Part::Gpu, 1, 900, 115), Some(Action::Close));
        assert_eq!(hit_at(Part::Cpu, 1, 500, 300), None);
        assert_eq!(hit_at(Part::Empty, 1, 900, 115), None);
    }
}
