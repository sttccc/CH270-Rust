use super::*;

impl Canvas {
    // Work in pixels at the selected font and DPI. Character counts alone
    // cannot predict the width of mixed Chinese and Latin model names.
    pub(super) fn name_text(
        &self,
        area: (i32, i32, i32, i32),
        name: &str,
        sz: i32,
        bold: bool,
        tint: u32,
        align: u32,
    ) {
        let mut rect = self.rect(area.0, area.1, area.2, area.3);
        let utf = wide(name);
        let mut extent = SIZE::default();
        let mut size = sz;
        unsafe {
            let prev = SelectObject(self.dc, self.font(sz, bold, name.is_ascii()));
            loop {
                let ok = GetTextExtentPoint32W(
                    self.dc,
                    utf.as_ptr(),
                    (utf.len() - 1) as i32,
                    &mut extent,
                );
                if ok == 0 || extent.cx <= rect.right - rect.left {
                    break;
                }
                if size <= 12 {
                    let mut hint = rect;
                    let mut offset = POINT::default();
                    GetViewportOrgEx(self.dc, &mut offset);
                    OffsetRect(&mut hint, offset.x, offset.y);
                    self.hints.borrow_mut().push((hint, name.to_owned()));
                    break;
                }
                size -= 1;
                SelectObject(self.dc, self.font(size, bold, name.is_ascii()));
            }
            SetTextColor(self.dc, color(tint));
            DrawTextW(
                self.dc,
                utf.as_ptr(),
                -1,
                &mut rect,
                DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX | align,
            );
            SelectObject(self.dc, prev);
        }
    }

    pub(super) fn name_sheet(&self, a: &App) {
        self.text((584, 92, 240, 42), "硬件名称管理", 18, true, INK, DT_CENTER);
        for y in [140, 671] {
            self.block(500, y, 408, 1, 0, RULE);
        }
        if a.names.pages() == 0 {
            self.block(500, 208, 408, 150, 12, FILL);
            self.text(
                (516, 233, 376, 36),
                "暂未检测到硬盘",
                17,
                true,
                INK,
                DT_CENTER,
            );
            self.text(
                (516, 272, 376, 28),
                "等待采样，或到「硬件来源」检查硬盘数据。",
                13,
                false,
                SOFT,
                DT_CENTER,
            );
        } else if a.names.pages() > 1 {
            self.text(
                (594, 585, 220, 32),
                &format!("{} / {}", a.names.page + 1, a.names.pages()),
                14,
                true,
                TEAL,
                DT_CENTER,
            );
        }
        if a.names.selected(NAME_COMPONENTS) {
            self.block(500, 536, 408, 59, 9, TINT);
            self.text(
                (515, 540, 378, 24),
                "名称仅在软件内显示",
                14,
                true,
                TEAL,
                DT_LEFT,
            );
            self.text(
                (515, 564, 378, 24),
                "保留真实型号、3D 参考模型和原有测点绑定。",
                13,
                false,
                SOFT,
                DT_LEFT,
            );
        } else if a.names.selected(NAME_FANS) {
            self.text(
                (500, 588, 408, 24),
                "机箱风扇按安装位置命名，更换转速接口后名称保留。",
                13,
                false,
                SOFT,
                DT_LEFT,
            );
        }
        let hint = if a.names.selected(NAME_DISKS) {
            "硬盘名称跟随设备。无法唯一识别时不可改名。"
        } else {
            "点选一行改名，留空并保存可恢复默认名称。"
        };
        self.text((500, 627, 408, 32), hint, 13, false, SOFT, DT_LEFT);
        if a.preview {
            self.text(
                (638, 683, 186, 38),
                "只读预览，退出后不保存",
                13,
                false,
                SOFT,
                DT_CENTER,
            );
        }
    }

    pub(super) fn name_button(&self, b: Button, a: &App, pressed: bool) {
        if b.id == OPEN_NAMES {
            self.block(0, 0, b.w, b.h, 8, if pressed { 0xa6eddd } else { TINT });
            self.text((14, 0, 212, b.h), "硬件名称管理", 15, true, TEAL, DT_LEFT);
            self.text((300, 0, 65, b.h), "F6", 13, true, TEAL, DT_RIGHT);
            self.poly(
                &[
                    (380, 15),
                    (383, 15),
                    (389, 21),
                    (383, 27),
                    (380, 27),
                    (386, 21),
                ],
                TEAL,
            );
            return;
        }
        if b.id == BACK_GENERAL {
            self.block(0, 0, b.w, b.h, 7, if pressed { TINT } else { FILL });
            self.poly(
                &[(18, 10), (15, 10), (9, 16), (15, 22), (18, 22), (12, 16)],
                TEAL,
            );
            self.text((22, 0, 48, b.h), "常规", 14, true, TEAL, DT_CENTER);
            return;
        }
        let Some(row) = a.names.row(b.id) else { return };
        let ink = if row.key.is_some() { INK } else { DIM };
        self.block(
            0,
            0,
            b.w,
            b.h,
            8,
            if pressed {
                0xd2f3ed
            } else if row.custom {
                0xecfaf7
            } else {
                0xf4f7f7
            },
        );
        self.name_text(
            (12, 0, 84, b.h),
            &row.category,
            14,
            true,
            if row.custom { TEAL } else { SOFT },
            DT_LEFT,
        );
        self.block(98, 12, 1, 25, 0, 0xd5e5e3);
        self.name_text((110, 3, 238, 23), &row.title, 15, true, ink, DT_LEFT);
        self.name_text(
            (110, 25, 238, 20),
            &row.detail,
            12,
            false,
            if row.changed { WARN } else { SOFT },
            DT_LEFT,
        );
        if row.key.is_some() {
            self.text((354, 0, 44, b.h), "改名", 13, true, TEAL, DT_CENTER);
        }
    }
}
