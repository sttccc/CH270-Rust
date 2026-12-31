//! One real measurement per required sensor and tick, shared by all four
//! independent plans. No hardware identifiers or write operations in this module.
use super::{FanResponse, fan_response::ResponseState};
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
    // None retains the legacy spelling for exact change detection.
    Curve(Source, u8, Option<FanResponse>, Vec<Point>),
}

// Use only canonical unsigned decimal so two distinct tokens can never
// compare equal when deciding which lanes keep their sample history.
fn number(s: &str) -> Option<u8> {
    if !s.bytes().all(|c| c.is_ascii_digit()) || (s.len() > 1 && s.starts_with('0')) {
        return None;
    }
    s.parse().ok()
}

fn parse_response(token: &str) -> Option<FanResponse> {
    let mut fields = token.split(':');
    let mut next = || number(fields.next()?);
    let value = FanResponse {
        window: next()?,
        rise: next()?,
        fall: next()?,
        up: next()?,
        down: next()?,
        band: next()?,
    };
    (fields.next().is_none() && value.valid()).then_some(value)
}

pub(super) fn parse_curve(s: &str) -> Option<(Source, u8, Option<FanResponse>, Vec<Point>)> {
    let (kind, plan) = s.split_once('@')?;
    let source = Source::parse(kind)?;
    let (settings, nodes) = plan.split_once('/')?;
    let (low, response) = match settings.split_once('~') {
        Some((low, token)) => (low, Some(parse_response(token)?)),
        None => (settings, None),
    };
    let low = number(low).filter(|n| (1..=100).contains(n))?;
    let mut points = Vec::<Point>::new();
    for node in nodes.split(',') {
        let (t, d) = node.split_once(':')?;
        let temp = number(t)?;
        let duty = number(d)?;
        if points.len() == 12
            || !(20..=100).contains(&temp)
            || !(1..=100).contains(&duty)
            || points.last().is_some_and(|p| p.temp >= temp)
        {
            return None;
        }
        points.push(Point { temp, duty });
    }
    (points.len() >= 2).then_some((source, low, response, points))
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
            let (source, low, response, points) = parse_curve(s)?;
            if points.windows(2).any(|pair| pair[0].duty > pair[1].duty) {
                return None;
            }
            return Some(Self::Curve(source, low, response, points));
        }
        let (low, target) = s.split_once(':')?;
        let low = number(low)?;
        let target = number(target)?;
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
    fn demand(
        &self,
        cpu: u16,
        gpu: Option<u16>,
        state: &mut ResponseState,
        last: u8,
    ) -> Option<FanDemand> {
        let (filtered, target, command) = match self {
            Self::Fixed(_, target) => (None, *target, (*target).max(last.saturating_sub(5))),
            Self::Curve(src, minimum, response, points) => {
                let temperature = match src {
                    Source::Cpu => cpu,
                    Source::Gpu => gpu?,
                    // A single user curve is sampled at the higher temperature.
                    Source::Max => cpu.max(gpu?),
                };
                let response = response.unwrap_or(FanResponse::PRESETS[0]);
                let filtered = state.temperature(response, temperature);
                let target = interpolate(points, filtered).max(*minimum);
                let command = if last == 0 {
                    // No preceding command on the first direct frame.
                    target
                } else {
                    let raw = interpolate(points, temperature).max(*minimum);
                    state.command(response, raw, target, last).max(*minimum)
                };
                (Some(filtered), target, command)
            }
        };
        Some(FanDemand {
            source: self.source(),
            filtered,
            target,
            command,
        })
    }
}

/// A copy of what Rust requested. It is neither tachometer feedback nor
/// confirmation of a successful write. It never participates in control.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FanDemand {
    pub source: Option<Source>,
    /// Effective temperature in tenths of a degree, absent for fixed duty.
    pub filtered: Option<u16>,
    pub target: u8,
    pub command: u8,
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
    history: [ResponseState; 4],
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
        temp(900)?; // Still reject stale or invalid board data.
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
        let mut history = self.history;
        let mut demands = [None; 4];
        for (i, lane) in lanes.iter().enumerate() {
            let Some(lane) = lane else {
                reply.push_str(" -");
                continue;
            };
            if self.plans.as_ref().is_none_or(|p| p[i] != lanes[i]) {
                history[i] = ResponseState::default();
            }
            let mut demand = lane
                .demand(cpu, gpu, &mut history[i], self.last[i])
                .ok_or("temperature")?;
            if begin && !direct {
                // Reserved for the legacy trial protocol, never direct login.
                demand.command = 100;
            }
            out[i] = demand.command;
            demands[i] = Some(demand);
            reply.push_str(&format!(" {}:{}", demand.target, demand.command));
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
            self.history = history;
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

    fn tick(c: &mut Controller, plan: &str, cpu: u16, gpu: u16) -> [u8; 4] {
        let op = if c.idle() { "direct" } else { "next" };
        c.handle(&format!("{op} {cpu} 410 {gpu} {plan}"), true, || panic!())
            .unwrap();
        c.outputs()
    }

    #[test]
    fn four_presets_share_the_same_ramp_vectors_as_the_sensor_host() {
        let plan = FanResponse::PRESETS
            .map(|r| format!("cpu@1~{}/20:20,100:100", r.token()))
            .join(" ");
        let mut c = Controller::for_login(plan.clone());
        assert_eq!(tick(&mut c, &plan, 400, 0), [40; 4]);
        for expected in [
            [80, 40, 40, 40],
            [80, 55, 40, 40],
            [80, 70, 48, 40],
            [80, 80, 56, 45],
            [80, 80, 64, 50],
        ] {
            assert_eq!(tick(&mut c, &plan, 800, 0), expected);
        }
        for expected in [
            [80, 80, 64, 50],
            [80, 80, 64, 50],
            [75, 75, 64, 50],
            [70, 70, 64, 50],
            [65, 65, 60, 50],
            [60, 60, 56, 50],
            [55, 55, 52, 50],
            [50, 50, 48, 47],
        ] {
            assert_eq!(tick(&mut c, &plan, 400, 0), expected);
        }
        for _ in 0..10 {
            tick(&mut c, &plan, 400, 0);
        }
        assert_eq!(c.outputs(), [40; 4]);
    }

    #[test]
    fn max_precedes_median_and_a_stale_peak_never_drives_a_late_increase() {
        let plan = ["max@1~5:2:5:8:4:2/20:20,100:100"; 4].join(" ");
        let mut c = Controller::for_login(plan.clone());
        for (cpu, gpu) in [
            (400, 400),
            (800, 400),
            (400, 800),
            (400, 400),
            (400, 400),
            (400, 400),
            (800, 400),
            (400, 800),
        ] {
            assert_eq!(tick(&mut c, &plan, cpu, gpu), [40; 4]);
        }
        let before = c.history;
        for invalid in ["0 410 400", "800 901 400", "800 410 -1"] {
            assert!(
                c.handle(&format!("next {invalid} {plan}"), true, || panic!())
                    .is_err()
            );
            assert_eq!(c.history, before);
        }
        // Only lane 0 changes profile. Its history restarts with this sample,
        // while the other three lanes receive their third consecutive rise.
        let next = plan.replacen("5:2:", "5:1:", 1);
        assert!(
            c.handle(&format!("next 800 410 400 {next}"), true, || panic!())
                .is_err()
        );
        let request = format!("apply 800 410 400 {next}");
        assert!(
            c.exchange(&request, true, || panic!(), Some(&plan))
                .is_err()
        );
        assert_eq!(c.history, before);
        c.exchange(&request, true, || panic!(), Some(&next))
            .unwrap();
        assert_eq!(c.outputs(), [40, 48, 48, 48]);
        assert_eq!(tick(&mut c, &next, 400, 400), [40, 48, 48, 48]);
        assert_eq!(
            c.frame.unwrap().lanes.map(|lane| lane.unwrap().filtered),
            [Some(800); 4]
        );
        let raised = next.replacen("@1~", "@90~", 1);
        c.exchange(
            &format!("apply 400 410 400 {raised}"),
            true,
            || panic!(),
            Some(&raised),
        )
        .unwrap();
        assert_eq!(c.outputs(), [90, 48, 48, 48]);
    }

    #[test]
    fn custom_band_uses_tenths_and_keeps_the_previous_reference_at_the_boundary() {
        let plan = ["cpu@1~1:0:1:2:1:2/20:20,100:100"; 4].join(" ");
        let mut c = Controller::for_login(plan.clone());
        assert_eq!(tick(&mut c, &plan, 400, 0), [40; 4]);
        for (sample, filtered, command) in [
            (420, 400, 40),
            (421, 421, 42),
            (401, 421, 42),
            (400, 400, 41),
            (400, 400, 40),
            (850, 850, 42),
        ] {
            assert_eq!(tick(&mut c, &plan, sample, 0), [command; 4]);
            let frame = c.frame.unwrap();
            assert_eq!(frame.cpu, sample);
            assert_eq!(frame.lanes[0].unwrap().filtered, Some(filtered));
        }
    }

    #[test]
    fn switching_from_legacy_to_explicit_instant_resets_only_that_lane() {
        let old = ["cpu@1/20:20,100:100"; 4].join(" ");
        let new = old.replacen("@1/", "@1~1:0:3:100:5:0/", 1);
        let mut c = Controller::for_login(old.clone());
        assert_eq!(tick(&mut c, &old, 600, 0), [60; 4]);
        for _ in 0..2 {
            assert_eq!(tick(&mut c, &old, 400, 0), [60; 4]);
        }
        c.exchange(
            &format!("apply 400 410 -1 {new}"),
            true,
            || panic!(),
            Some(&new),
        )
        .unwrap();
        assert_eq!(c.outputs(), [60, 55, 55, 55]);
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
        assert_eq!(c.outputs(), [75; 4]);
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
            reg.frame.unwrap().lanes.map(|v| v.unwrap().filtered),
            [Some(760), Some(760), Some(600), None]
        );
        reg.handle("end", true, || None).unwrap();
        assert_eq!(reg.frame, None);
    }

    #[test]
    fn curve_is_sampled_at_the_hotter_input_then_clamped_to_its_own_limit() {
        let p = Lane::parse("max@9/20:1,30:20,80:70").unwrap();
        let target = |lane: &Lane, cpu, gpu| {
            lane.demand(cpu, gpu, &mut ResponseState::default(), 0)
                .map(|v| v.target)
        };
        for (cpu, gpu, duty) in [
            (100, 190, 9),
            (300, 555, 46),
            (554, 300, 45),
            (700, 500, 60),
            (500, 1100, 70),
        ] {
            assert_eq!(target(&p, cpu, Some(gpu)), Some(duty));
            assert_eq!(target(&p, gpu, Some(cpu)), Some(duty));
        }
        assert_eq!(target(&p, 500, None), None);
        // No fixed 40% limit on user's case curves.
        assert_eq!(
            target(&Lane::parse("cpu@1/20:1,40:21").unwrap(), 240, None),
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
            "outputs 800 75:75 80:80 80:80 27:27"
        );
        assert_eq!(
            step(&mut r, "next", 800, 500),
            "outputs 500 80:80 80:80 50:80 27:27"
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
        assert_eq!(r.history, [ResponseState::default(); 4]);
    }
    #[test]
    fn malformed_or_descending_automatic_profiles_cannot_start() {
        for plan in [
            "avg@1/20:1,40:2",
            "cpu@01/20:1,40:2",
            "cpu@1/+20:1,40:2",
            "cpu@1/20:1,40:02",
            "1:+50",
            "01:50",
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
