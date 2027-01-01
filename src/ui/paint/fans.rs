use super::*;

impl Canvas {
    pub(super) fn fan_layout(&self, a: &App) {
        let s = &a.settings;
        let snap = &a.status.snapshot;
        let mut sources = a.status.snapshot.groups.iter().filter_map(|g| g.source);
        let source = match sources.next() {
            Some(first) if sources.any(|s| s != first) => "多来源",
            Some(first) => first.label(),
            None => "等待采样",
        };
        self.chassis_tabs(source);
        self.block(703, 151, 1, 21, 0, RULE);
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
            self.block(x, 246, 96, 48, 9, FILL);
            let name = if i == 0 {
                s.names.get(&NameKey::CpuFan).unwrap_or(name)
            } else {
                name
            };
            self.name_text((x + 4, 247, 64, 22), name, 13, true, SOFT, DT_LEFT);
            self.fan_icon(
                x + 81,
                259,
                9,
                a.view.fan_phase(drive),
                if rpm.is_some_and(|n| n > 0) {
                    TEAL
                } else {
                    0xb4c5c5
                },
            );
            let text = rpm.map_or_else(|| "暂无读数".into(), |n| format!("{n} RPM"));
            self.text(
                (x + 5, 268, 86, 24),
                &text,
                14,
                true,
                if rpm.is_some() { INK } else { DIM },
                DT_CENTER,
            );
        }
        let layout = s.dynamics.fans;
        let slot = a.fan_slot;
        self.block(500, 300, 408, 1, 0, RULE);
        self.text((500, 307, 97, 35), "侧面规格", 15, true, INK, DT_LEFT);
        self.text(
            (510, 343, 91, 28),
            &format!("位置 · {} 把", layout.count()),
            13,
            false,
            SOFT,
            DT_LEFT,
        );
        for (x, name) in [(605, "风向"), (664, "转速接口"), (801, "转速 / RPM")] {
            self.text((x, 343, 98, 28), name, 13, false, SOFT, DT_LEFT);
        }

        let custom = s.names.get(&NameKey::Fan(slot));
        let position = format!(
            "{}  ·  {} × {} mm",
            slot.name(),
            layout.diameter(slot),
            layout.thickness(slot)
        );
        self.block(500, 585, 408, 1, 0, RULE);
        if custom.is_some() {
            self.text((500, 609, 212, 20), &position, 12, false, SOFT, DT_LEFT);
        }
        self.name_text(
            (500, 590, 212, if custom.is_some() { 20 } else { 38 }),
            custom.unwrap_or(&position),
            16,
            true,
            INK,
            DT_LEFT,
        );
        self.block(655, 641, 1, 21, 0, RULE);
        self.block(500, 677, 408, 1, 0, RULE);
        let message = if snap.fans.is_empty() {
            "未读到接口，请检查数据源"
        } else if !a.view.motion_allowed() {
            "Windows 动画已关闭"
        } else if a.preview {
            "仅在本次预览中生效"
        } else {
            "仅影响模型，不调节转速"
        };
        self.text((636, 683, 188, 38), message, 13, false, SOFT, DT_CENTER);
    }

    pub(super) fn header_chevron(&self, x: i32, y: i32, ink: u32) {
        self.poly(
            &[
                (x - 7, y - 2),
                (x - 5, y - 3),
                (x, y + 2),
                (x + 5, y - 3),
                (x + 7, y - 2),
                (x, y + 5),
            ],
            ink,
        );
    }

    pub(super) fn layout_header(&self, b: Button, a: &App, fill: u32, dim: bool) {
        let slot = FanSlot::ORDER[b.id - HEADER_FIRST];
        let d = &a.settings.dynamics;
        self.block(0, 0, b.w, b.h, 6, fill);
        if !d.fans.installed(slot) {
            let note = if d.fans.fits(slot) {
                "未安装"
            } else {
                "140 mm 布局无中间位"
            };
            self.text((12, 0, b.w - 24, b.h), note, 13, false, DIM, DT_LEFT);
            return;
        }
        let key = d.header(slot);
        let shared = d.header_shared(slot, &a.settings.fan);
        let title =
            key.map(String::as_str)
                .unwrap_or(if dim { "暂无接口" } else { "未绑定" });
        self.name_text(
            (12, 0, if shared { 104 } else { 146 }, b.h),
            title,
            14,
            false,
            if dim {
                DIM
            } else if key.is_some() {
                INK
            } else {
                SOFT
            },
            DT_LEFT,
        );
        if shared {
            self.text((118, 0, 39, b.h), "共用", 12, true, TEAL, DT_CENTER);
        }
        let rpm = key.and_then(|name| a.status.snapshot.fans.get(name));
        let speed = rpm.map_or_else(|| "—".into(), u16::to_string);
        self.text(
            (159, 0, 59, b.h),
            &speed,
            14,
            true,
            if rpm.is_some() { TEAL } else { DIM },
            DT_RIGHT,
        );
        if !dim {
            self.header_chevron(b.w - 18, b.h / 2, SOFT);
        }
    }

    pub(super) fn fan_row(&self, b: Button, a: &App, fill: u32, ink: u32, selected: bool) {
        let slot = FanSlot::ORDER[b.id - SLOT_FIRST];
        let layout = a.settings.dynamics.fans;
        let spec = layout.positions[slot as usize];
        self.block(0, 0, b.w, b.h, 6, fill);
        if selected {
            self.block(0, 5, 4, b.h - 10, 2, TEAL);
        }
        let label = a
            .settings
            .names
            .get(&NameKey::Fan(slot))
            .unwrap_or(slot.name());
        self.name_text((10, 0, 85, b.h), label, 14, true, ink, DT_LEFT);
        if layout.installed(slot) {
            let (color, tint) = if spec.intake() {
                (TEAL, TINT)
            } else {
                (EXHAUST, EXHAUST_TINT)
            };
            self.block(98, 5, 42, b.h - 10, 5, tint);
            self.text((98, 0, 42, b.h), spec.flow(), 13, true, color, DT_CENTER);
        } else {
            self.text((98, 0, 42, b.h), "—", 13, false, DIM, DT_CENTER);
        }
    }
}
