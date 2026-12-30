use super::*;

impl Canvas {
    // Keep all three destinations in the same place, even above a side sheet.
    pub(super) fn nav_button(&self, b: Button, selected: bool, pressed: bool) {
        let (fill, ink, icon) = if selected {
            (0x103e3a, BACK, 0x62ebcc)
        } else if pressed {
            (TINT, INK, TEAL)
        } else {
            (FILL, INK, TEAL)
        };
        self.block(0, 0, b.w, b.h, 9, fill);
        let view = b.id == OPEN_VIEW;
        self.text(
            (if view { 39 } else { 48 }, 0, 38, b.h),
            b.text,
            15,
            true,
            ink,
            DT_CENTER,
        );
        match b.id {
            OPEN_VIEW => {
                // Isometric cube and the expand/collapse chevron.
                let outline = [
                    (23, 10),
                    (32, 15),
                    (32, 24),
                    (23, 29),
                    (14, 24),
                    (14, 15),
                    (23, 10),
                ];
                for pair in outline.windows(2) {
                    self.line(pair[0], pair[1], icon);
                }
                for end in [(14, 15), (32, 15), (23, 29)] {
                    self.line((23, 20), end, icon);
                }
                let (a, z) = if selected { (21, 16) } else { (16, 21) };
                self.poly(
                    &[
                        (83, a),
                        (88, z),
                        (93, a),
                        (93, a + 2),
                        (88, z + 2),
                        (83, a + 2),
                    ],
                    icon,
                );
            }
            OPEN_CHASSIS => {
                self.block(22, 9, 16, 20, 3, icon);
                self.block(24, 11, 12, 16, 1, fill);
                self.block(26, 13, 8, 7, 1, icon);
                self.block(26, 23, 8, 2, 1, icon);
            }
            _ => {
                for (x, y) in [(27, 12), (34, 19), (29, 26)] {
                    self.block(21, y - 1, 19, 2, 1, icon);
                    self.block(x - 3, y - 3, 6, 6, 3, icon);
                    self.block(x - 1, y - 1, 2, 2, 1, fill);
                }
            }
        }
    }

    pub(super) fn view_menu(&self, a: &App) {
        self.sheet(VIEW_MENU);
        self.block(606, 143, 314, 1, 0, RULE);
        self.block(762, 161, 1, 22, 0, RULE);
        self.block(606, 201, 314, 1, 0, RULE);
        self.text((615, 212, 48, 36), "画质", 14, true, INK, DT_LEFT);
        // Read the actual backend after drawing. A device loss can switch to
        // software while the menu stays open, without changing the preference.
        let hint = if a.view.using_gpu() {
            match a.settings.quality {
                Quality::Eco => "以原生分辨率绘制，降低显卡负载。",
                Quality::Balanced => "优先平滑边缘，兼顾画质与流畅度。",
                Quality::High => "增强部件间的阴影，突出结构细节。",
            }
        } else {
            "当前使用软件渲染，画质选项仅对 GPU 生效。"
        };
        self.text((615, 253, 305, 24), hint, 13, false, SOFT, DT_LEFT);
        self.block(606, 281, 314, 1, 0, RULE);
    }

    pub(super) fn view_toggle(&self, b: Button, on: bool, pressed: bool) {
        if pressed {
            self.block(0, 0, b.w, b.h, 7, FILL);
        }
        self.text((9, 0, 88, b.h), b.text, 14, true, INK, DT_LEFT);
        self.block(b.w - 47, 9, 38, 20, 10, if on { ACCENT } else { 0xa4b3b5 });
        self.block(b.w - if on { 27 } else { 44 }, 12, 14, 14, 7, BACK);
    }

    pub(super) fn chassis_tabs(&self, badge: &str) {
        self.block(740, 100, 115, 25, 7, TINT);
        self.text((740, 100, 115, 25), badge, 13, true, TEAL, DT_CENTER);
        self.block(866, 102, 1, 20, 0, RULE);
        self.block(500, 140, 408, 1, 0, RULE);
    }

    pub(super) fn tab_button(&self, b: Button, selected: bool, pressed: bool) {
        if pressed {
            self.block(0, 0, b.w, b.h, 7, FILL);
        }
        self.text(
            (0, 0, b.w, b.h - 4),
            b.text,
            16,
            true,
            if selected { TEAL } else { SOFT },
            DT_CENTER,
        );
        if selected {
            self.block(14, b.h - 3, b.w - 28, 3, 1, ACCENT);
        }
    }
}
