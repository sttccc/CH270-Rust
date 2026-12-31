//! One immutable profile per attended window. Only the helper can own a fan.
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
        "curve1 {} {name} {}",
        if demo { "demo" } else { "real" },
        curves.fixed
    ))
}

#[derive(Default)]
struct Regulator {
    output: u8,
    falling: u8,
}

impl Regulator {
    // Exactly one request per second while controlling. Start at the helper's
    // verified pulse value. Three consecutive lower samples unlock a slow fall.
    fn update(&mut self, begin: bool, target: u8) -> Result<u8, &'static str> {
        if begin {
            self.output = 100;
            self.falling = 0;
        } else if self.output == 0 {
            return Err("order");
        } else if target >= self.output {
            self.output = target;
            self.falling = 0;
        } else {
            self.falling = self.falling.saturating_add(1);
            if self.falling >= 3 {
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
        let fields: Vec<_> = line.split_ascii_whitespace().collect();
        let [action @ ("begin" | "tick"), cpu, board, simulated, floor] = fields[..] else {
            return Err("protocol");
        };
        let sensor = |value: &str, max: i32| {
            value
                .parse::<i32>()
                .ok()
                .filter(|v| (50..=max).contains(v))
                .map(|v| v as f32 / 10.)
                .ok_or("sensor")
        };
        let cpu = sensor(cpu, 1100)?;
        let board = sensor(board, 900)?;
        let floor = floor
            .parse::<u8>()
            .ok()
            .filter(|v| (40..=100).contains(v))
            .ok_or("floor")?;
        if !demo && simulated != "-1" {
            return Err("protocol");
        }
        let gpu = if matches!(curves.mode, Mode::Mix | Mode::Gpu) {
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
        let demand = curves.evaluate(Some(cpu), gpu).target.ok_or("sensor")?;
        let target = if cpu >= 80. || board >= 60. || gpu.is_some_and(|t| t >= 80.) {
            100
        } else {
            floor.max(demand)
        };
        let applied = self.update(action == "begin", target)?;
        let gpu10 = gpu.map_or(-1, |v| (v * 10.).round() as i32);
        Ok(format!("target {applied} {demand} {gpu10}"))
    }
}

pub(super) fn run(mut cmd: Command, demo: bool, curves: &Curves, builtin: bool) -> io::Result<()> {
    let header = profile(curves, demo, builtin)?;
    let mut child = cmd.spawn()?;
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
        assert_eq!(profile(&c, true, false).unwrap(), "curve1 demo mix 50");
        assert_eq!(profile(&c, true, true).unwrap(), "curve1 demo builtin 50");
        c.gpu[0].duty = 100;
        assert!(profile(&c, false, false).is_err());
        assert!(profile(&c, false, true).is_err());
        c.mode = Mode::Cpu;
        assert_eq!(profile(&c, false, false).unwrap(), "curve1 real cpu 50");
        c.mode = Mode::Fixed;
        c.fixed = 0;
        assert!(profile(&c, true, false).is_err());
    }

    #[test]
    fn raises_immediately_and_only_falls_after_sustained_cooling() {
        let mut r = Regulator::default();
        assert!(r.update(false, 40).is_err());
        assert_eq!(r.update(true, 40), Ok(100));
        for expected in [100, 100, 95, 90] {
            assert_eq!(r.update(false, 40), Ok(expected));
        }
        assert_eq!(r.update(false, 98), Ok(98));
        assert_eq!(r.update(false, 40), Ok(98));
        assert_eq!(r.update(true, 40), Ok(100));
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
