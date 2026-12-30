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
            (EXHAUST, EXHAUST_TINT)
        };
        self.block(500, 608, 110, 51, 8, background);
        if installed {
            let route = if fan.intake() {
                "由外向内"
            } else {
                "由内向外"
            };
            self.text((500, 611, 110, 24), fan.flow(), 16, true, color, DT_CENTER);
            self.text((500, 634, 110, 21), route, 13, false, color, DT_CENTER);
        } else {
            self.text((500, 608, 110, 51), "空位", 15, true, color, DT_CENTER);
        }
        self.text(
            (637, 683, 184, 38),
            if app.preview {
                "只读预览，退出后不保存"
            } else {
                "仅影响模型，不调节转速"
            },
            13,
            false,
            SOFT,
            DT_CENTER,
        );
    }

    pub(super) fn layout_header(&self, b: Button, app: &App, pressed: bool, dim: bool) {
        let slot = app.fan_slot;
        let d = &app.settings.dynamics;
        self.block(0, 0, b.w, b.h, 8, if pressed { TINT } else { FILL });
        if !d.fans.installed(slot) {
            self.text(
                (0, 0, b.w, b.h),
                "添加风扇后可绑定接口",
                14,
                false,
                DIM,
                DT_CENTER,
            );
            return;
        }
        self.text((14, 3, 64, 21), "转速接口", 13, false, SOFT, DT_LEFT);
        if d.header_shared(slot, &app.settings.fan) {
            self.block(82, 5, 66, 18, 5, TINT);
            self.text((82, 5, 66, 18), "共用读数", 12, true, TEAL, DT_CENTER);
        }
        let key = d.header(slot);
        let title = key.map(String::as_str).unwrap_or(if dim {
            "暂无可用接口"
        } else {
            "选择接口"
        });
        self.name_text(
            (14, 23, 147, 25),
            title,
            15,
            true,
            if dim { DIM } else { INK },
            DT_LEFT,
        );
        if let Some(name) = key {
            let rpm = app.status.snapshot.fans.get(name);
            let speed = rpm.map_or_else(|| "暂无读数".to_string(), |n| format!("{n} RPM"));
            self.text(
                (161, 0, 90, b.h),
                &speed,
                14,
                true,
                if rpm.is_some() { TEAL } else { SOFT },
                DT_RIGHT,
            );
        } else {
            self.text((161, 0, 90, b.h), "风向示意", 13, false, SOFT, DT_RIGHT);
        }
        if !dim {
            self.poly(
                &[
                    (261, 22),
                    (267, 28),
                    (273, 22),
                    (270, 22),
                    (267, 25),
                    (264, 22),
                ],
                SOFT,
            );
        }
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
                if spec.intake() { TEAL } else { EXHAUST },
                DT_LEFT,
            );
        } else {
            self.text((202, 0, 140, b.h), "未安装", 14, false, SOFT, DT_LEFT);
            self.text((346, 0, 55, b.h), "空位", 14, false, SOFT, DT_LEFT);
        }
    }
}
