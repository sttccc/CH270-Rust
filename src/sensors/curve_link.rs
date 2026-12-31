//! One immutable curve and a session-only manual target per attended window.
//! Only the helper can own a fan. No request carries a device or channel ID.
//! The helper requests a fresh estimate and releases on EOF or a missed deadline.
use super::nvml::Nvml;
use crate::curves::{Curves, Mode};
use std::{
    io::{self, BufRead, BufReader, Write},
    process::Command,
};

fn profile(curves: &Curves, demo: bool, builtin: bool) -> io::Result<String> {
    let rising =
        |points: &[crate::curves::Point]| points.windows(2).all(|p| p[1].duty >= p[0].duty);
    let (name, safe) = match curves.mode {
        _ if builtin && *curves != Curves::default() => {
            return Err(io::Error::other("内置方案与曲线不匹配。"));
        }
        Mode::Mix if builtin => ("builtin", true),
        Mode::Cpu => ("cpu", rising(&curves.cpu)),
        Mode::Gpu => ("gpu", rising(&curves.gpu)),
        Mode::Mix => ("mix", rising(&curves.cpu) && rising(&curves.gpu)),
        Mode::Fixed => ("fixed", curves.fixed > 0),
    };
    if !curves.valid() || !safe {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "接管曲线不能随温度升高而降低输出，固定值也不能为零。请在 F7 中修改。",
        ));
    }
    Ok(format!(
        "curve2 {} {name} {}",
        if demo { "demo" } else { "real" },
        curves.fixed
    ))
}

#[derive(Default)]
struct Regulator {
    output: u8,
    falling: u8,
    active: Option<(ControlMode, u8)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ControlMode {
    Curve,
    Manual,
}

impl Regulator {
    // One tick per verified sample. Dragging the slider cannot bypass the
    // output slew limit. Only the automatic curve needs the cooling debounce.
    fn update(
        &mut self,
        begin: bool,
        mode: ControlMode,
        floor: u8,
        target: u8,
    ) -> Result<u8, &'static str> {
        if begin {
            self.active = Some((mode, floor));
            self.output = 100;
            self.falling = 0;
        } else if self.active != Some((mode, floor)) {
            return Err("order");
        } else if target >= self.output {
            self.output = target;
            self.falling = 0;
        } else {
            self.falling = self.falling.saturating_add(1);
            if mode == ControlMode::Manual || self.falling >= 3 {
                self.output = target.max(self.output - 5);
            }
        }
        Ok(self.output)
    }

    fn reply(
        &mut self,
        line: &str,
        demo: bool,
        curves: &Curves,
        gpu_temperature: impl FnOnce() -> Option<f32>,
    ) -> Result<String, &'static str> {
        let mut fields = line.split_ascii_whitespace();
        let (begin, mode) = match fields.next() {
            Some("begin") => (true, ControlMode::Curve),
            Some("tick") => (false, ControlMode::Curve),
            Some("manual-begin") => (true, ControlMode::Manual),
            Some("manual-tick") => (false, ControlMode::Manual),
            _ => return Err("protocol"),
        };
        let sensor = |value: &str, max: i32| {
            value
                .parse::<i32>()
                .ok()
                .filter(|v| (50..=max).contains(v))
                .map(|v| v as f32 / 10.)
                .ok_or("sensor")
        };
        let cpu = sensor(fields.next().ok_or("protocol")?, 1100)?;
        let board = sensor(fields.next().ok_or("protocol")?, 900)?;
        let simulated = fields.next().ok_or("protocol")?;
        let floor = fields
            .next()
            .ok_or("protocol")?
            .parse::<u8>()
            .ok()
            .filter(|v| (40..=100).contains(v))
            .ok_or("floor")?;
        let manual = if mode == ControlMode::Manual {
            let raw = fields.next().ok_or("protocol")?;
            Some(
                raw.parse::<u8>()
                    .ok()
                    .filter(|v| (40..=100).contains(v) && raw.bytes().all(|b| b.is_ascii_digit()))
                    .ok_or("duty")?,
            )
        } else {
            None
        };
        if fields.next().is_some() || ((!demo || manual.is_some()) && simulated != "-1") {
            return Err("protocol");
        }
        let gpu = if manual.is_none() && matches!(curves.mode, Mode::Mix | Mode::Gpu) {
            Some(if demo {
                sensor(simulated, 1100)?
            } else {
                gpu_temperature()
                    .filter(|v| (5.0..=110.0).contains(v))
                    .ok_or("gpu")?
            })
        } else {
            None
        };
        let demand = match manual {
            Some(duty) => duty,
            None => curves.evaluate(Some(cpu), gpu).target.ok_or("sensor")?,
        };
        let target = if cpu >= 80. || board >= 60. || gpu.is_some_and(|t| t >= 80.) {
            100
        } else {
            floor.max(demand)
        };
        let applied = self.update(begin, mode, floor, target)?;
        let gpu10 = gpu.map_or(-1, |v| (v * 10.).round() as i32);
        Ok(format!("target {applied} {demand} {gpu10}"))
    }
}

pub(super) fn run(
    mut cmd: Command,
    demo: bool,
    curves: &Curves,
    builtin: bool,
    monitor: &super::FanMonitor,
) -> io::Result<()> {
    let header = profile(curves, demo, builtin)?;
    let mut child = cmd.spawn()?;
    let _attached = monitor.attach(child.id());
    let mut nvml = Nvml::default();
    let mut regulator = Regulator::default();
    let result = (|| -> io::Result<()> {
        let mut send = child.stdin.take().expect("piped session input");
        let receive = BufReader::new(child.stdout.take().expect("piped session output"));
        writeln!(send, "{header}")?;
        for request in receive.lines() {
            let reply = regulator.reply(&request?, demo, curves, || {
                Some(nvml.read().ok()?.gpu?.temp_c)
            });
            writeln!(send, "{}", reply.unwrap_or_else(|e| format!("error {e}")))?;
        }
        Ok(())
    })();
    // Drop the pipe before waiting. A broken session must never kill its owner
    // while it is still releasing and verifying the original board state.
    let status = child.wait()?;
    if !status.success() || result.is_err() {
        return Err(io::Error::other(if demo {
            "离线曲线窗口异常退出。"
        } else {
            "曲线会话异常结束，请立即检查 SYS_FAN1 的转速和原模式。"
        }));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn active_profiles_reject_inverted_segments_and_zero_fixed() {
        let mut c = Curves::default();
        assert_eq!(profile(&c, true, false).unwrap(), "curve2 demo mix 50");
        assert_eq!(profile(&c, true, true).unwrap(), "curve2 demo builtin 50");
        c.gpu[0].duty = 100;
        assert!(profile(&c, false, false).is_err());
        assert!(profile(&c, false, true).is_err());
        c.mode = Mode::Cpu;
        assert_eq!(profile(&c, false, false).unwrap(), "curve2 real cpu 50");
        c.mode = Mode::Fixed;
        c.fixed = 0;
        assert!(profile(&c, true, false).is_err());
    }

    #[test]
    fn raises_immediately_and_only_falls_after_sustained_cooling() {
        let mut r = Regulator::default();
        let mut update = |begin, target| r.update(begin, ControlMode::Curve, 40, target);
        assert!(update(false, 40).is_err());
        assert_eq!(update(true, 40), Ok(100));
        for expected in [100, 100, 95, 90] {
            assert_eq!(update(false, 40), Ok(expected));
        }
        assert_eq!(update(false, 98), Ok(98));
        assert_eq!(update(false, 40), Ok(98));
        assert_eq!(update(true, 40), Ok(100));
    }

    #[test]
    fn manual_ticks_require_an_armed_mode_and_immutable_floor() {
        let mut r = Regulator::default();
        let c = Curves::default();
        let mut reply = |s| r.reply(s, false, &c, || panic!("manual mode needs no GPU"));
        assert_eq!(reply("manual-tick 440 310 -1 50 65"), Err("order"));
        assert_eq!(
            reply("manual-begin 440 310 -1 50 65"),
            Ok("target 100 65 -1".into())
        );
        for line in [
            "manual-tick 440 310 -1 50",
            "manual-tick 440 310 -1 50 39",
            "manual-tick 440 310 -1 50 101",
            "manual-tick 440 310 -1 50 0",
            "manual-tick 440 310 -1 50 +70",
            "manual-tick 440 310 -1 50 66.5",
            "manual-tick 440 310 -1 50 65 70",
            "manual-tick 440 310 -1 40 65",
            "manual-tick 440 310 500 50 65",
            "manual-tick 0 310 -1 50 65",
        ] {
            assert!(reply(line).is_err(), "{line}");
        }
        assert_eq!(
            reply("manual-tick 440 310 -1 50 60"),
            Ok("target 95 60 -1".into())
        );
        assert!(
            r.reply("tick 440 310 -1 50", false, &c, || Some(45.))
                .is_err()
        );
        r.reply("begin 440 310 -1 50", false, &c, || Some(45.))
            .unwrap();
        assert_eq!(
            r.reply("manual-tick 440 310 -1 50 60", false, &c, || panic!()),
            Err("order")
        );
    }

    #[test]
    fn slider_obeys_floor_upward_response_and_heat_override_without_editing_profile() {
        let c = Curves::default();
        let mut r = Regulator::default();
        let mut reply = |s| r.reply(s, true, &c, || panic!()).unwrap();
        assert_eq!(reply("manual-begin 500 420 -1 62 40"), "target 100 40 -1");
        for duty in [95, 90, 85, 80, 75, 70, 65, 62, 62] {
            assert_eq!(
                reply("manual-tick 500 420 -1 62 40"),
                format!("target {duty} 40 -1")
            );
        }
        assert_eq!(reply("manual-tick 510 420 -1 62 84"), "target 84 84 -1");
        assert_eq!(reply("manual-tick 800 420 -1 62 70"), "target 100 70 -1");
        assert_eq!(reply("manual-tick 560 590 -1 62 65"), "target 95 65 -1");
        assert_eq!(reply("manual-tick 500 600 -1 62 65"), "target 100 65 -1");
        assert_eq!(c, Curves::default());
    }

    #[test]
    fn every_slider_transition_respects_the_session_limits() {
        for floor in 40..=100 {
            let mut r = Regulator::default();
            r.update(true, ControlMode::Manual, floor, 100).unwrap();
            for i in 0..256 {
                let request = 40 + ((i * 19 + 27) % 61) as u8;
                let before = r.output;
                let applied = r
                    .update(false, ControlMode::Manual, floor, request.max(floor))
                    .unwrap();
                assert!((floor..=100).contains(&applied));
                assert_eq!(applied, request.max(floor).max(before - 5));
            }
        }
    }

    #[test]
    fn demo_is_detached_and_physical_requests_cannot_inject_gpu() {
        let c = Curves::default();
        let mut r = Regulator::default();
        let never = || panic!("unexpected GPU access");
        assert_eq!(
            r.reply("begin 460 370 700 40", true, &c, never).unwrap(),
            "target 100 70 700"
        );
        assert_eq!(
            r.reply("begin 460 370 700 40", false, &c, never),
            Err("protocol")
        );
        for gpu in [None, Some(f32::NAN), Some(0.), Some(255.)] {
            assert_eq!(r.reply("tick 460 370 -1 40", false, &c, || gpu), Err("gpu"));
        }
        for s in [
            "tick 0 370 -1 40",
            "tick 460 65535 -1 40",
            "begin 400 300 -1 10",
            "write 100",
        ] {
            assert!(r.reply(s, false, &c, never).is_err());
        }
    }

    #[test]
    fn steady_floor_and_heat_override_also_apply_to_fixed() {
        let c = Curves {
            mode: Mode::Fixed,
            fixed: 15,
            ..Curves::default()
        };
        let mut r = Regulator::default();
        let mut reply = |s| r.reply(s, false, &c, || panic!()).unwrap();
        reply("begin 420 300 -1 65");
        for _ in 0..300 {
            reply("tick 420 300 -1 65");
        }
        assert_eq!(reply("tick 420 300 -1 65"), "target 65 15 -1");
        assert_eq!(reply("tick 800 300 -1 65"), "target 100 15 -1");
        for _ in 0..7 {
            reply("tick 420 300 -1 65");
        }
        assert_eq!(reply("tick 420 600 -1 65"), "target 100 15 -1");
    }
}
