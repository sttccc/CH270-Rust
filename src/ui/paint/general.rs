use super::*;

impl Canvas {
    pub(super) fn general(&self, a: &App) {
        let rights = if a.admin {
            "管理员权限"
        } else {
            "普通权限"
        };
        let badge = if a.preview {
            format!("只读预览  ·  {rights}")
        } else {
            rights.to_owned()
        };
        self.text((690, 149, 218, 32), &badge, 13, false, TEAL, DT_RIGHT);
        self.block(866, 102, 1, 20, 0, RULE);

        for y in [140, 404, 544, 671] {
            self.block(500, y, 408, 1, 0, RULE);
        }
        for (y, title) in [(149, "全局数据来源"), (413, "登录启动"), (554, "关闭窗口")]
        {
            self.text((500, y, 150, 32), title, 16, true, INK, DT_LEFT);
        }
        self.sensor_status(a);

        let startup = a.startup;
        let login = if a.preview {
            "预览模式下无法修改登录启动项。"
        } else if startup.other {
            "另一份 CH270 已设置登录启动。勾选后改用当前程序。"
        } else if startup.enabled() && startup.vendor {
            "DeepCool 也会随登录启动。若要自动接管，请在原厂软件中关闭自启动。"
        } else if startup.login == Login::PawnIo {
            "登录后以管理员权限在托盘运行，自动连接 PawnIO。"
        } else if startup.enabled() {
            "登录后以普通权限运行。若要使用 PawnIO，请重新选择数据来源。"
        } else {
            "启用后，登录 Windows 时程序会自动在系统托盘运行。"
        };
        self.wrap(500, 490, 408, 46, login, SOFT);

        let (behavior, detail, tint) = if a.preview {
            (
                "退出只读预览",
                "关闭后释放采集连接，本次预览中的设置不会保存。",
                TEAL,
            )
        } else if a.tray_ok {
            (
                "保留在系统托盘",
                "收起后继续采集。单击托盘图标打开，右键查看快捷菜单。",
                TEAL,
            )
        } else {
            (
                "退出程序",
                "系统托盘暂不可用。关闭窗口将停止采集并退出程序。",
                WARN,
            )
        };
        self.text((667, 554, 241, 32), behavior, 13, true, tint, DT_RIGHT);
        self.text((500, 582, 408, 26), detail, 13, false, SOFT, DT_LEFT);
    }

    // Sensor health is independent of the display switch and the USB connection.
    fn sensor_status(&self, a: &App) {
        let (title, message, tint, fill) = if let Some(error) = &a.status.sensor_issue {
            ("采集失败，正在重试", error.as_str(), WARN, 0xfff6eb)
        } else if let Some(source) = a.status.active {
            let hint = match a.settings.source_for(a.settings.display_group()) {
                Source::Nvml => "显卡由 NVIDIA 驱动直接提供数据。",
                Source::Auto => "各硬件自动匹配可用来源，也可以在“硬件来源”中单独指定。",
                Source::PawnIo => "读取 CPU 和主板传感器需要管理员权限。",
                Source::Hwinfo => "请保持 HWiNFO 运行并开启共享内存。",
                Source::DeepCool => "退出原厂桌面程序后，请保留 DeepCool 传感器服务。",
            };
            let message = match a.status.note.as_deref() {
                Some(note) if note.contains("管理员") => {
                    "PawnIO 需要管理员权限，已自动切换到其他来源。"
                }
                Some(note) => note,
                None => hint,
            };
            (source.label(), message, TEAL, 0xf0f8f6)
        } else {
            ("等待采样", "正在连接传感器…", SOFT, FILL)
        };
        self.block(500, 240, 408, 98, 10, fill);
        self.block(516, 260, 8, 8, 4, tint);
        self.text((533, 250, 172, 28), title, 15, true, tint, DT_LEFT);
        if a.status.active.is_some() {
            self.text(
                (706, 250, 186, 28),
                "当前数显来源",
                13,
                false,
                SOFT,
                DT_RIGHT,
            );
        }
        self.wrap(516, 284, 376, 46, message, SOFT);
    }
}
