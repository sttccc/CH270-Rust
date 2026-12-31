//! One real measurement per required sensor and tick, shared by all four
//! independent plans. No hardware identifiers or write operations in this module.
use crate::curves::Point;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    Cpu,
    Gpu,
    Max,
}

impl Source {
    pub(super) fn token(self) -> &'static str {
        match self {
            Self::Cpu => "cpu",
            Self::Gpu => "gpu",
            Self::Max => "max",
        }
    }
    pub(super) fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "cpu" => Self::Cpu,
            "gpu" => Self::Gpu,
            "max" => Self::Max,
            _ => return None,
        })
    }
}

#[derive(Clone, PartialEq, Eq)]
enum Lane {
    Fixed(u8, u8),
    Curve(Source, u8, Vec<Point>),
}

pub(super) fn parse_curve(s: &str) -> Option<(Source, u8, Vec<Point>)> {
    let (kind, plan) = s.split_once('@')?;
    let source = Source::parse(kind)?;
    let (low, nodes) = plan.split_once('/')?;
    let low = low.parse::<u8>().ok().filter(|n| (1..=100).contains(n))?;
    let mut points = Vec::<Point>::new();
    for node in nodes.split(',') {
        let (t, d) = node.split_once(':')?;
        let temp = t.parse().ok()?;
        let duty = d.parse().ok()?;
        if points.len() == 12
            || !(20..=100).contains(&temp)
            || !(1..=100).contains(&duty)
            || points.last().is_some_and(|p| p.temp >= temp)
        {
            return None;
        }
        points.push(Point { temp, duty });
    }
    (points.len() >= 2).then_some((source, low, points))
}

// Integer tenths of a degree and round-half-up keep the independent
// checks in the Rust controller and hardware host exactly reproducible.
fn interpolate(points: &[Point], temp: u16) -> u8 {
    if temp <= u16::from(points[0].temp) * 10 {
        return points[0].duty;
    }
    for p in points.windows(2) {
        let x0 = u32::from(p[0].temp) * 10;
        let x1 = u32::from(p[1].temp) * 10;
        let x = u32::from(temp);
        if x <= x1 {
            let num = u32::from(p[0].duty) * (x1 - x) + u32::from(p[1].duty) * (x - x0);
            return ((num + (x1 - x0) / 2) / (x1 - x0)) as u8;
        }
    }
    points[points.len() - 1].duty
}

impl Lane {
    fn parse(s: &str) -> Option<Self> {
        if s.contains('@') {
            let (source, low, points) = parse_curve(s)?;
            if points.windows(2).any(|pair| pair[0].duty > pair[1].duty) {
                return None;
            }
            return Some(Self::Curve(source, low, points));
        }
        let (low, target) = s.split_once(':')?;
        let low = low.parse::<u8>().ok()?;
        let target = target.parse::<u8>().ok()?;
        ((1..=100).contains(&low) && (low..=100).contains(&target))
            .then_some(Self::Fixed(low, target))
    }
    fn source(&self) -> Option<Source> {
        match self {
            Self::Fixed(..) => None,
            Self::Curve(s, ..) => Some(*s),
        }
    }
    fn needs_gpu(&self) -> bool {
        matches!(self.source(), Some(Source::Max | Source::Gpu))
    }
    fn demand(&self, cpu: u16, gpu: Option<u16>) -> Option<u8> {
        match self {
            Self::Fixed(_, target) => Some(*target),
            Self::Curve(src, minimum, points) => {
                let temperature = match src {
                    Source::Cpu => cpu,
                    Source::Gpu => gpu?,
                    // A single user curve is sampled at the higher temperature.
                    Source::Max => cpu.max(gpu?),
                };
                Some(interpolate(points, temperature).max(*minimum))
            }
        }
    }
}

/// A copy of what Rust requested. It is neither tachometer feedback nor
/// confirmation of a successful write. It never participates in control.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FanDemand {
    pub source: Option<Source>,
    pub target: u8,
    pub command: u8,
    pub protecting: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FanFrame {
    /// Temperatures in tenths of a degree from this session only.
    pub cpu: u16,
    pub gpu: Option<u16>,
    pub lanes: [Option<FanDemand>; 4],
}

#[derive(Default)]
pub(super) struct Controller {
    pub(super) frame: Option<FanFrame>,
    // One single-use, exact four-curve ticket. Normal sessions cannot
    // request the direct path, even with a well-formed command.
    direct: Option<String>,
    plans: Option<[Option<Lane>; 4]>,
    last: [u8; 4],
    falling: [u8; 4],
}

impl Controller {
    pub(super) fn for_login(approved: String) -> Self {
        Self {
            direct: Some(approved),
            ..Default::default()
        }
    }
    #[cfg(test)]
    pub(super) fn outputs(&self) -> [u8; 4] {
        self.last
    }
    pub(super) fn idle(&self) -> bool {
        self.plans.is_none()
    }

    #[cfg(test)]
    pub(super) fn handle(
        &mut self,
        request: &str,
        demo: bool,
        read_gpu: impl FnOnce() -> Option<u16>,
    ) -> Result<String, &'static str> {
        self.exchange(request, demo, read_gpu, None)
    }

    /// Only the integrated worker may change a running source or switch
    /// fixed/automatic. It must echo the complete previously accepted plan.
    pub(super) fn exchange(
        &mut self,
        request: &str,
        demo: bool,
        read_gpu: impl FnOnce() -> Option<u16>,
        expected_update: Option<&str>,
    ) -> Result<String, &'static str> {
        if request == "end" {
            *self = Self::default();
            return Ok("idle".into());
        }
        let mut parts = request.split_ascii_whitespace();
        let op = parts.next().ok_or("protocol")?;
        let preview = op == "check";
        let direct = op == "direct";
        let begin = op == "start" || direct;
        if !matches!(op, "check" | "start" | "direct" | "next" | "apply")
            || (preview || begin) != self.idle()
        {
            return Err("order");
        }
        let approval = if direct {
            Some(self.direct.take().ok_or("selection")?)
        } else {
            if op == "start" {
                self.direct = None;
            }
            None
        };
        let mut temp = |max| {
            parts
                .next()
                .and_then(|t| t.parse::<u16>().ok())
                .filter(|v| (50..=max).contains(v))
                .ok_or("temperature")
        };
        let cpu = temp(1100)?;
        let system = temp(900)?;
        let synthetic = parts.next().ok_or("protocol")?;
        if !demo && synthetic != "-1" {
            return Err("protocol");
        }
        if let Some(ref saved) = approval
            && !parts.clone().eq(saved.split(' '))
        {
            return Err("selection");
        }
        if let Some(update) = expected_update
            && (!matches!(op, "next" | "apply") || !parts.clone().eq(update.split(' ')))
        {
            return Err("selection");
        }
        let mut lanes = [None, None, None, None];
        for (i, lane) in lanes.iter_mut().enumerate() {
            let token = parts.next().ok_or("protocol")?;
            if token != "-" {
                *lane = Some(Lane::parse(token).ok_or("curve")?);
            }
            if direct && !matches!(lane, Some(Lane::Curve(..))) {
                return Err("selection");
            }
            if let Some(old) = &self.plans {
                // No route changes the mask. The original dialog is also
                // restricted to its approved modes and temperature sources.
                if old[i].is_some() != lane.is_some()
                    || (expected_update.is_none()
                        && old[i].as_ref().and_then(Lane::source)
                            != lane.as_ref().and_then(Lane::source))
                    || (op == "next" && old[i] != *lane)
                {
                    return Err("selection");
                }
            }
        }
        if parts.next().is_some() || lanes.iter().all(Option::is_none) {
            return Err("protocol");
        }
        let gpu = if lanes.iter().flatten().any(Lane::needs_gpu) {
            Some(
                if demo {
                    synthetic.parse().ok()
                } else {
                    read_gpu()
                }
                .filter(|v| (50..=1100).contains(v))
                .ok_or("gpu")?,
            )
        } else {
            None
        };
        let mut reply = format!("outputs {}", gpu.map_or(-1, i32::from));
        let mut out = [0; 4];
        let mut falling = self.falling;
        let mut demands = [None; 4];
        for (i, lane) in lanes.iter().enumerate() {
            let Some(lane) = lane else {
                reply.push_str(" -");
                continue;
            };
            let demand = lane.demand(cpu, gpu).ok_or("temperature")?;
            let hot = cpu >= (if i == 0 { 750 } else { 800 })
                || system >= 600
                || (lane.needs_gpu() && gpu.is_some_and(|v| v >= 800));
            let desired = if hot { 100 } else { demand };
            if self.plans.as_ref().is_none_or(|p| p[i] != lanes[i]) {
                falling[i] = 0;
            }
            out[i] = if begin || preview || desired >= self.last[i] {
                falling[i] = 0;
                if begin && !direct { 100 } else { desired }
            } else {
                falling[i] = falling[i].saturating_add(1);
                if lane.source().is_some() && falling[i] < 3 {
                    self.last[i]
                } else {
                    desired.max(self.last[i].saturating_sub(5))
                }
            };
            demands[i] = Some(FanDemand {
                source: lane.source(),
                target: demand,
                command: out[i],
                protecting: hot,
            });
            reply.push_str(&format!(" {}:{}", demand, out[i]));
        }
        if !preview {
            // A start request still needs hardware confirmation. Only display
            // subsequent exchanges, never checks, trial pulses or startup.
            self.frame = (!begin).then_some(FanFrame {
                cpu,
                gpu,
                lanes: demands,
            });
            self.plans = Some(lanes);
            self.last = out;
            self.falling = falling;
        }
        Ok(reply)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FOUR: &str = "cpu@15/20:20,100:100 max@23/20:20,100:100 gpu@9/20:20,100:100 10:27";
    fn step(reg: &mut Controller, op: &str, cpu: u16, gpu: u16) -> String {
        reg.handle(&format!("{op} {cpu} 410 {gpu} {FOUR}"), true, || {
            panic!("demo accessed a driver")
        })
        .unwrap()
    }

    #[test]
    fn login_begins_at_curve_values_and_has_no_reusable_trial_bypass() {
        const ALL: &str =
            "cpu@20/25:25,75:75 max@7/25:25,75:75 max@20/25:25,75:75 max@20/25:25,75:75";
        let request = format!("direct 440 390 560 {ALL}");
        let run = |c: &mut Controller, s: &str| c.handle(s, true, || panic!("GPU read in demo"));
        assert_eq!(run(&mut Controller::default(), &request), Err("selection"));
        let mut c = Controller::for_login(ALL.into());
        assert_eq!(
            run(&mut c, &request).unwrap(),
            "outputs 560 44:44 56:56 56:56 56:56"
        );
        assert!(c.frame.is_none());
        assert_eq!(run(&mut c, &request), Err("order"));
        run(&mut c, &format!("next 450 400 560 {ALL}")).unwrap();
        assert_eq!(c.frame.unwrap().lanes[0].unwrap().command, 45);
        run(&mut c, "end").unwrap();
        assert_eq!(run(&mut c, &request), Err("selection"));
        let mut c = Controller::for_login(ALL.into());
        assert_eq!(
            run(&mut c, &request.replace("@7/", "@9/")),
            Err("selection")
        );
        assert_eq!(run(&mut c, &request), Err("selection"));
        for bad in [FOUR, "cpu@10/20:10,60:20 - - -"] {
            assert_eq!(
                run(
                    &mut Controller::for_login(bad.into()),
                    &format!("direct 440 390 560 {bad}")
                ),
                Err("selection")
            );
        }
        assert!(
            run(
                &mut Controller::for_login(ALL.into()),
                &request.replace("390 560", "390 -1")
            )
            .is_err()
        );
        let mut c = Controller::for_login(ALL.into());
        run(&mut c, &request.replace("440", "760")).unwrap();
        assert_eq!(c.outputs(), [100, 75, 75, 75]);
    }

    #[test]
    fn display_only_tracks_running_lanes_and_clears_at_release() {
        let mut reg = Controller::default();
        for op in ["check", "start"] {
            step(&mut reg, op, 460, 640);
            assert_eq!(reg.frame, None);
        }
        step(&mut reg, "next", 460, 640);
        let frame = reg.frame.unwrap();
        assert_eq!((frame.cpu, frame.gpu), (460, Some(640)));
        assert_eq!(frame.lanes.map(|v| v.unwrap().target), [46, 64, 64, 27]);
        assert_eq!(frame.lanes.map(|v| v.unwrap().command), [100, 100, 100, 95]);
        assert_eq!(
            frame.lanes.map(|v| v.unwrap().source),
            [
                Some(Source::Cpu),
                Some(Source::Max),
                Some(Source::Gpu),
                None
            ]
        );
        step(&mut reg, "next", 760, 600);
        assert_eq!(
            reg.frame.unwrap().lanes.map(|v| v.unwrap().protecting),
            [true, false, false, false]
        );
        reg.handle("end", true, || None).unwrap();
        assert_eq!(reg.frame, None);
    }

    #[test]
    fn curve_is_sampled_at_the_hotter_input_then_clamped_to_its_own_limit() {
        let p = Lane::parse("max@9/20:1,30:20,80:70").unwrap();
        for (cpu, gpu, duty) in [
            (100, 190, 9),
            (300, 555, 46),
            (554, 300, 45),
            (700, 500, 60),
            (500, 1100, 70),
        ] {
            assert_eq!(p.demand(cpu, Some(gpu)), Some(duty));
            assert_eq!(p.demand(gpu, Some(cpu)), Some(duty));
        }
        assert_eq!(p.demand(500, None), None);
        // No fixed 40% limit on user's case curves.
        assert_eq!(
            Lane::parse("cpu@1/20:1,40:21").unwrap().demand(240, None),
            Some(5)
        );
    }
    #[test]
    fn one_gpu_read_is_shared_and_only_when_required() {
        let mut reg = Controller::default();
        let mut n = 0;
        let ask = format!("check 670 410 -1 {FOUR}");
        assert_eq!(
            reg.handle(&ask, false, || {
                n += 1;
                Some(532)
            })
            .unwrap(),
            "outputs 532 67:67 67:67 53:53 27:27"
        );
        assert_eq!(n, 1);
        assert!(reg.idle());
        assert_eq!(
            reg.handle(
                "check 410 420 -1 cpu@3/20:20,80:80 - 7:8 -",
                false,
                || panic!()
            )
            .unwrap(),
            "outputs -1 41:41 - 8:8 -"
        );
        assert_eq!(reg.handle(&ask, false, || None), Err("gpu"));
        assert_eq!(reg.handle(&ask, false, || Some(0)), Err("gpu"));
        assert_eq!(
            reg.handle(&ask.replace("-1", "600"), false, || panic!()),
            Err("protocol")
        );
        assert_eq!(reg.handle(&ask, true, || panic!()), Err("gpu"));
        assert!(reg.idle());
    }
    #[test]
    fn gradual_cooling_resets_and_heat_rises_immediately_per_lane() {
        let mut r = Controller::default();
        assert_eq!(
            step(&mut r, "start", 490, 560),
            "outputs 560 49:100 56:100 56:100 27:100"
        );
        assert_eq!(
            step(&mut r, "next", 490, 560),
            "outputs 560 49:100 56:100 56:100 27:95"
        );
        assert_eq!(
            step(&mut r, "next", 490, 560),
            "outputs 560 49:100 56:100 56:100 27:90"
        );
        assert_eq!(
            step(&mut r, "next", 490, 560),
            "outputs 560 49:95 56:95 56:95 27:85"
        );
        for _ in 0..16 {
            step(&mut r, "next", 490, 560);
        }
        assert_eq!(r.last, [49, 56, 56, 27]);
        assert_eq!(
            step(&mut r, "next", 660, 560),
            "outputs 560 66:66 66:66 56:56 27:27"
        );
        assert_eq!(
            step(&mut r, "next", 590, 720),
            "outputs 720 59:66 72:72 72:72 27:27"
        );
        step(&mut r, "next", 660, 560);
        step(&mut r, "next", 600, 550);
        assert_eq!(
            step(&mut r, "next", 600, 550),
            "outputs 550 60:66 60:67 55:67 27:27"
        );
        assert_eq!(
            step(&mut r, "next", 750, 800),
            "outputs 800 75:100 80:100 80:100 27:27"
        );
        assert_eq!(
            step(&mut r, "next", 800, 500),
            "outputs 500 80:100 80:100 50:100 27:100"
        );
    }
    #[test]
    fn approvals_are_scoped_and_missing_temperature_never_reuses_the_previous_reading() {
        let mut r = Controller::default();
        step(&mut r, "start", 520, 550);
        step(&mut r, "next", 520, 550);
        step(&mut r, "next", 520, 550);
        let before = format!("apply 520 410 550 {FOUR}");
        for request in [
            before.replace("max@", "gpu@"),
            before.replace("10:27", "-"),
            before.replace("10:27", "cpu@1/20:20,40:40"),
            before.replace("apply", "next").replace("@23/", "@22/"),
            before.replace("apply", "check"),
            before.replace("apply", "start"),
        ] {
            assert!(r.handle(&request, true, || panic!()).is_err());
        }
        assert_eq!(
            r.handle(&before.replace("410 550", "410 -1"), false, || None),
            Err("gpu")
        );
        assert_eq!(r.last, [100, 100, 100, 90]);
        assert_eq!(
            r.handle(&before.replace("@23/", "@22/"), true, || panic!())
                .unwrap(),
            "outputs 550 52:95 55:100 55:95 27:85"
        );
        assert_eq!(r.handle("end", true, || panic!()).unwrap(), "idle");
        assert!(r.idle());
        assert_eq!(r.last, [0; 4]);
        assert_eq!(r.falling, [0; 4]);
    }
    #[test]
    fn malformed_or_descending_automatic_profiles_cannot_start() {
        for plan in [
            "avg@1/20:1,40:2",
            "cpu@1/20:60,80:50",
            "gpu@0/20:10,40:20",
            "max@10/20:20",
            "cpu@1/20:20,20:50",
            "max@1/19:10,20:80",
            "max@1/21:0,90:110",
            "cpu@10/30:30,40:40,",
        ] {
            let mut reg = Controller::default();
            assert_eq!(
                reg.handle(
                    &format!("start 400 420 -1 - {plan} - -"),
                    false,
                    || panic!()
                ),
                Err("curve")
            );
            assert!(reg.idle());
        }
    }
}
