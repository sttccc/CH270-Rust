use super::*;

impl Canvas {
    pub(super) fn fan_layout(&self, app: &App) {
        let layout = app.settings.dynamics.fans;
        let slot = app.fan_slot;
        let fan = layout.positions[slot as usize];
        let custom = app.settings.names.get(&NameKey::Fan(slot));
        let installed = layout.installed(slot);
        let diameter = layout.diameter(slot);
        self.chassis_tabs(&format!("已安装 {} 把", layout.count()));
        for y in [455, 671] {
            self.block(500, y, 408, 1, 0, RULE);
        }
        self.text((500, 150, 94, 38), "侧面规格", 16, true, INK, DT_LEFT);
        for (x, name) in [
            (515, "安装位置"),
            (606, "尺寸"),
            (702, "扇叶 / 安装"),
            (846, "风向"),
        ] {
            self.text((x, 192, 107, 27), name, 13, false, SOFT, DT_LEFT);
        }
        let position = format!("{}    ·    {diameter} mm", slot.name());
        if custom.is_some() {
            self.text((500, 484, 212, 20), &position, 12, false, SOFT, DT_LEFT);
        }
        self.name_text(
            (500, 465, 212, if custom.is_some() { 20 } else { 36 }),
            custom.unwrap_or(&position),
            17,
            true,
            INK,
            DT_LEFT,
        );
        for (y, name) in [(512, "扇叶"), (559, "安装")] {
            self.text(
                (500, y, 70, 38),
                name,
                15,
                true,
                if installed { INK } else { DIM },
                DT_LEFT,
            );
        }
        let (color, background) = if !installed {
            (SOFT, FILL)
        } else if fan.intake() {
            (TEAL, TINT)
        } else {
            (0x365d89, 0xeaf2fb)
        };
        self.block(500, 608, 408, 51, 8, background);
        if installed {
            let route = if fan.intake() {
                "机箱外  →  机箱内"
            } else {
                "机箱内  →  机箱外"
            };
            self.text((515, 608, 51, 51), fan.flow(), 16, true, color, DT_LEFT);
            self.text((578, 608, 208, 51), route, 14, true, color, DT_LEFT);
            let speed = app.settings.dynamics.header(slot).map_or_else(
                || "未绑定".into(),
                |key| {
                    app.status
                        .snapshot
                        .fans
                        .get(key)
                        .map_or_else(|| "暂无读数".into(), |n| format!("{n} RPM"))
                },
            );
            self.text((774, 608, 118, 51), &speed, 14, true, color, DT_RIGHT);
        } else {
            self.text(
                (514, 608, 382, 51),
                "此位置为空。添加风扇后可选择扇叶与安装方向。",
                14,
                false,
                color,
                DT_LEFT,
            );
        }
        self.text(
            (500, 683, 308, 38),
            if app.preview {
                "只读预览，退出后不保存"
            } else {
                "自动保存，仅影响 3D 模型"
            },
            13,
            false,
            SOFT,
            DT_LEFT,
        );
        let assembly = !installed || app.fan_view == twin::FanView::Assembly;
        if !assembly {
            self.name_text(
                (20, 102, 432, 38),
                custom.unwrap_or(&position),
                21,
                true,
                INK,
                DT_CENTER,
            );
            self.text(
                (20, 144, 432, 25),
                &format!("{}   /   {}   /   {}", fan.blade(), fan.mount(), fan.flow()),
                15,
                true,
                color,
                DT_CENTER,
            );
        }
        let caption = if assembly {
            "按安装位置查看整机布局"
        } else if fan.flipped == (app.fan_view == twin::FanView::Inside) {
            "背面   ·   电机支撑侧"
        } else {
            "正面   ·   开放侧"
        };
        self.text((16, 655, 440, 29), caption, 13, false, SOFT, DT_CENTER);
    }

    pub(super) fn fan_row(&self, b: Button, app: &App, fill: u32, ink: u32, selected: bool) {
        let slot = FanSlot::ORDER[b.id - SLOT_FIRST];
        let layout = app.settings.dynamics.fans;
        let spec = layout.positions[slot as usize];
        self.block(0, 0, b.w, b.h, 7, if selected { ACCENT } else { fill });
        if selected {
            self.block(1, 1, b.w - 2, b.h - 2, 6, fill);
        }
        let label = app
            .settings
            .names
            .get(&NameKey::Fan(slot))
            .unwrap_or(slot.name());
        self.name_text((15, 0, 86, b.h), label, 14, true, ink, DT_LEFT);
        if !layout.fits(slot) {
            self.text(
                (106, 0, 288, b.h),
                "140 mm 布局仅有上、下两个位置",
                13,
                false,
                DIM,
                DT_LEFT,
            );
            return;
        }
        self.text(
            (106, 0, 87, b.h),
            &format!("{} mm", layout.diameter(slot)),
            14,
            false,
            ink,
            DT_LEFT,
        );
        if layout.installed(slot) {
            self.text(
                (202, 0, 135, b.h),
                &format!("{}   /   {}", spec.blade(), spec.mount()),
                14,
                false,
                ink,
                DT_LEFT,
            );
            self.text(
                (346, 0, 54, b.h),
                spec.flow(),
                14,
                true,
                if spec.intake() { TEAL } else { 0x365d89 },
                DT_LEFT,
            );
        } else {
            self.text((202, 0, 140, b.h), "未安装", 14, false, SOFT, DT_LEFT);
            self.text((346, 0, 55, b.h), "空位", 14, false, SOFT, DT_LEFT);
        }
    }
}
