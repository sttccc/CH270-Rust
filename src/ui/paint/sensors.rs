use super::*;

impl Canvas {
    pub(super) fn sensor_sheet(&self, a: &App) {
        for y in [140, 671] {
            self.block(500, y, 408, 1, 0, RULE);
        }
        self.block(866, 102, 1, 20, 0, RULE);
        let h = a.points.hardware;
        let g = a.status.snapshot.group(h);
        let snap = &a.status.snapshot;
        let count = snap.points_for(h).count();
        let message = g.issue.as_ref().or(g.note.as_ref());
        if a.panel == Panel::Sources {
            for (x, w, text) in [
                (514, 57, "硬件"),
                (588, 110, "选择"),
                (708, 108, "实际来源"),
                (821, 81, "可用测点"),
            ] {
                self.text((x, 144, w, 36), text, 13, false, SOFT, DT_LEFT);
            }
            self.text(
                (500, 470, 200, 36),
                &format!("{} 数据来源", h.label()),
                16,
                true,
                INK,
                DT_LEFT,
            );
            self.text(
                (700, 470, 208, 36),
                &format!("全局  ·  {}", a.settings.source.label()),
                13,
                false,
                SOFT,
                DT_RIGHT,
            );
            let (msg, tint) = if let Some(issue) = message {
                (
                    issue.as_str(),
                    if g.issue.is_some() || issue.contains("绑定") {
                        WARN
                    } else {
                        SOFT
                    },
                )
            } else if g.source.is_none() {
                ("正在连接传感器…", SOFT)
            } else {
                (
                    match a.settings.source_for(h) {
                        Source::Auto => {
                            "自动选择能提供完整读数的来源。切换到“测点管理”可查看具体读数。"
                        }
                        Source::Nvml => "直接读取 NVIDIA 驱动识别的第一张显卡，无需管理员权限。",
                        _ => "仅使用指定来源。该来源断开时会自动重试，其他硬件继续刷新。",
                    },
                    SOFT,
                )
            };
            self.wrap(500, 607, 408, 55, msg, tint);
        } else {
            let source = g.source.map_or(
                if g.issue.is_some() {
                    "未连接"
                } else {
                    "等待采样"
                },
                Source::label,
            );
            self.text(
                (500, 192, 138, 36),
                &format!("{source}  ·  {count} 项"),
                14,
                true,
                TEAL,
                DT_LEFT,
            );
            if count == 0 {
                self.text(
                    (639, 192, 269, 36),
                    "可在“硬件来源”中切换",
                    13,
                    false,
                    SOFT,
                    DT_RIGHT,
                );
            } else if let Some(msg) = message {
                self.text(
                    (639, 192, 269, 36),
                    msg,
                    12,
                    false,
                    if g.issue.is_some() || msg.contains("绑定") {
                        WARN
                    } else {
                        SOFT
                    },
                    DT_RIGHT,
                );
            } else {
                self.text(
                    (644, 192, 264, 36),
                    "选择测点以查看原名和设备",
                    13,
                    false,
                    SOFT,
                    DT_RIGHT,
                );
            }
            if count == 0 {
                self.block(500, 230, 408, 290, 12, FILL);
                self.text(
                    (520, 305, 368, 40),
                    if g.issue.is_some() {
                        "当前没有可用测点"
                    } else {
                        "等待采样"
                    },
                    17,
                    true,
                    INK,
                    DT_CENTER,
                );
                self.wrap(
                    540,
                    361,
                    328,
                    72,
                    message.map_or("正在获取实时读数…", String::as_str),
                    SOFT,
                );
            }
            self.text(
                (587, 530, 234, 32),
                &format!("{}  /  {}   页", a.points.page + 1, a.page_count()),
                13,
                false,
                SOFT,
                DT_CENTER,
            );
            if let Some(p) = a.current_point() {
                self.text(
                    (500, 568, 408, 24),
                    &format!("原名    {}", p.name),
                    13,
                    true,
                    INK,
                    DT_LEFT,
                );
                self.text(
                    (500, 592, 408, 24),
                    &format!("设备    {}", p.device),
                    13,
                    false,
                    SOFT,
                    DT_LEFT,
                );
            } else if count > 0 {
                self.text(
                    (500, 568, 408, 48),
                    "所选测点已离线，可选择其他测点",
                    13,
                    false,
                    WARN,
                    DT_LEFT,
                );
            }
        }
        let hint = if a.panel == Panel::Points && a.current_point().is_some_and(|p| p.id.is_empty())
        {
            "测点标识不唯一，仅供查看"
        } else if a.panel == Panel::Points && h == Hardware::Fans {
            "按 F2 选择 CPU 风扇，F3 分配机箱风扇"
        } else if a.panel == Panel::Points && h == Hardware::Storage {
            "在硬盘详情页指定 M.2 插槽"
        } else if a.preview {
            "只读预览  ·  更改仅本次有效"
        } else if a.panel == Panel::Sources {
            "选择一行，再单独指定来源"
        } else {
            "绑定仅适用于同一硬件和同类读数"
        };
        self.text((500, 683, 326, 38), hint, 13, false, SOFT, DT_LEFT);
    }

    pub(super) fn sensor_row(&self, b: Button, a: &App, fill: u32, text: u32, selected: bool) {
        self.block(0, 0, b.w, b.h, 7, fill);
        if selected {
            self.block(0, 8, 4, b.h - 16, 2, ACCENT);
        }
        if b.id <= GROUP_LAST {
            let h = Hardware::ALL[b.id - GROUP_FIRST];
            let g = a.status.snapshot.group(h);
            let policy = a
                .settings
                .sensors
                .routes
                .get(&h)
                .copied()
                .map_or("跟随全局", Source::label);
            let actual = g.source.map_or(
                if g.issue.is_some() {
                    "未连接"
                } else {
                    "采集中"
                },
                Source::label,
            );
            let tint = if g.issue.is_some() {
                WARN
            } else if g.source.is_some() {
                TEAL
            } else {
                DIM
            };
            self.text((14, 0, 68, b.h), h.label(), 15, true, text, DT_LEFT);
            self.text((88, 0, 102, b.h), policy, 14, false, SOFT, DT_LEFT);
            self.block(208, 17, 8, 8, 4, tint);
            self.text((224, 0, 98, b.h), actual, 14, true, tint, DT_LEFT);
            self.text(
                (322, 0, 64, b.h),
                &a.status.snapshot.points_for(h).count().to_string(),
                15,
                true,
                text,
                DT_RIGHT,
            );
        } else if let Some(p) = a.point_row(b.id - POINT_FIRST) {
            let s = &a.settings.sensors;
            let bound = s
                .bindings
                .iter()
                .filter(|(_, id)| **id == p.id)
                .map(|(t, _)| t.label())
                .collect::<Vec<_>>();
            if let Some(first) = bound.first() {
                let label = if bound.len() > 1 {
                    format!("{first} +{}", bound.len() - 1)
                } else {
                    first.to_string()
                };
                self.text((174, 0, 112, b.h), &label, 12, true, TEAL, DT_RIGHT);
            }
            self.text(
                (14, 0, if bound.is_empty() { 265 } else { 157 }, b.h),
                s.name(p),
                14,
                selected,
                text,
                DT_LEFT,
            );
            self.text(
                (287, 0, 107, b.h),
                &p.reading(a.settings.unit),
                14,
                true,
                text,
                DT_RIGHT,
            );
        }
    }
}
