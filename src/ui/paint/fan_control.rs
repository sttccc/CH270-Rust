//! The two data paths meet only here. A simulated command cannot become a
//! measured fan speed, a chassis animation input or a USB display field.
use super::*;
use ch270::sensors::{FanDemand, FanInput};

const HEADERS: [(&str, &str); 4] = [
    ("CPU_FAN", "CPU"),
    ("SYS_FAN1", "System 1"),
    ("SYS_FAN2", "System 2"),
    ("SYS_FAN4", "System 4"),
];

fn mode(lane: FanDemand) -> &'static str {
    if lane.protecting {
        return "高温保护";
    }
    match lane.source {
        None => "固定",
        Some(FanInput::Cpu) => "CPU",
        Some(FanInput::Gpu) => "GPU",
        Some(FanInput::Max) => "两者取高",
    }
}

impl Canvas {
    pub(super) fn fan_control(&self, a: &App) {
        let snap = &a.status.snapshot;
        let open = a.curve.open();
        let frame = a.curve.live;
        let demo = a.preview || !a.admin;
        let simulated = demo && frame.is_some();
        self.chassis_tabs(if demo {
            "离线模拟"
        } else if frame.is_some() {
            "调速中"
        } else if open {
            "窗口已打开"
        } else {
            "实机调速"
        });

        let (cpu, gpu) = frame.map_or_else(
            || snap.curve_temperatures(),
            |v| {
                (
                    Some(f32::from(v.cpu) / 10.),
                    v.gpu.map(|n| f32::from(n) / 10.),
                )
            },
        );
        let caption = if simulated {
            "模拟温度"
        } else if frame.is_some() {
            "控制输入"
        } else {
            "主机温度"
        };
        self.block(500, 155, 408, 90, 12, 0x112e33);
        self.block(704, 172, 1, 55, 0, 0x365056);
        for (x, label, temp) in [(519, "CPU", cpu), (723, "GPU", gpu)] {
            self.text(
                (x, 164, 170, 24),
                &format!("{label}  ·  {caption}"),
                13,
                true,
                0x89e4d2,
                DT_LEFT,
            );
            let value = match temp {
                Some(c) => format!("{c:.1} °C"),
                None if frame.is_some() => "未使用".into(),
                None => "-- °C".into(),
            };
            self.text(
                (x, 187, 170, 45),
                &value,
                if temp.is_some() { 28 } else { 19 },
                true,
                BACK,
                DT_LEFT,
            );
        }

        for (x, w, label, align) in [
            (513, 94, "主板接口", DT_LEFT),
            (608, 90, "温度源", DT_CENTER),
            (
                698,
                100,
                if simulated {
                    "模拟指令"
                } else {
                    "调速指令"
                },
                DT_RIGHT,
            ),
            (801, 94, "实测转速", DT_RIGHT),
        ] {
            self.text((x, 257, w, 29), label, 13, false, SOFT, align);
        }
        for (i, (name, key)) in HEADERS.iter().enumerate() {
            let y = 290 + 55 * i as i32;
            let lane = frame.and_then(|v| v.lanes[i]);
            let protect = lane.is_some_and(|v| v.protecting);
            let (fill, ink) = if protect {
                (EXHAUST_TINT, WARN)
            } else if lane.is_some() {
                (TINT, TEAL)
            } else {
                (FILL, SOFT)
            };
            self.block(500, y, 408, 47, 8, fill);
            self.text((513, y, 94, 47), name, 15, true, INK, DT_LEFT);
            self.text(
                (608, y, 90, 47),
                lane.map_or("—", mode),
                13,
                false,
                ink,
                DT_CENTER,
            );
            let request = lane.map_or_else(|| "—".into(), |v| format!("{}%", v.command));
            self.text((698, y, 100, 47), &request, 15, true, ink, DT_RIGHT);
            // Never put real tachometer data next to synthetic requests.
            let rpm = (!simulated)
                .then(|| snap.fans.get(*key))
                .flatten()
                .map_or_else(|| "—".into(), |rpm| format!("{rpm} RPM"));
            self.text((801, y, 94, 47), &rpm, 14, true, INK, DT_RIGHT);
        }
        self.text(
            (500, 513, 254, 33),
            "SYS_FAN3 禁用  ·  PUMP_SYS 仅监测",
            13,
            false,
            SOFT,
            DT_LEFT,
        );
        let hint = if a.curve.pending.is_some() {
            "正在等待传感器就绪，即将按已保存的四路曲线接管。"
        } else if simulated {
            "模拟运行中，实测转速已隐藏。模拟数据不会写入底座。"
        } else if a.curve.background() {
            "停止后本次不再接管。关闭登录接管只影响下次登录。"
        } else if open {
            "如需退出程序，请先在调速窗口停止并恢复，然后关闭窗口。"
        } else if a.preview {
            "预览模式仅供模拟，实机调速需以管理员身份打开主程序。"
        } else if !a.admin {
            "当前仅供模拟。实机调速请在设置中以管理员身份重启。"
        } else {
            match a.curve.login {
                FanLogin::Unavailable => "登录接管需要从当前版本的 PawnIO 管理员登录任务启动。",
                FanLogin::On => "登录时按已确认的四路曲线接管。接线变化请先关闭此选项。",
                FanLogin::Changed => "曲线已更改或失效。确认已保存的四路方案后重新开启。",
                FanLogin::Off => "先保存四路曲线，再开启登录接管。也可手动管理每路风扇。",
            }
        };
        self.text((500, 549, 408, 32), hint, 13, false, SOFT, DT_LEFT);
        self.block(500, 671, 408, 1, 0, RULE);
    }
}
