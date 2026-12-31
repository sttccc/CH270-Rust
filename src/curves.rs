//! Read-only duty estimates. No output channel, controller or device handle is involved.
use serde::{Deserialize, Serialize};
use std::{collections::VecDeque, time::SystemTime};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Input {
    Cpu,
    Gpu,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    #[default]
    Mix,
    Cpu,
    Gpu,
    Fixed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Point {
    pub temp: u8,
    pub duty: u8,
}

impl Point {
    fn valid(self) -> bool {
        (20..=100).contains(&self.temp) && self.duty <= 100
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Curves {
    pub mode: Mode,
    pub cpu: Vec<Point>,
    pub gpu: Vec<Point>,
    pub fixed: u8,
}

impl Default for Curves {
    fn default() -> Self {
        let points = |pairs: &[(u8, u8)]| {
            pairs
                .iter()
                .map(|&(temp, duty)| Point { temp, duty })
                .collect()
        };
        Self {
            mode: Mode::Mix,
            cpu: points(&[(30, 30), (48, 30), (62, 46), (76, 68), (88, 100), (95, 100)]),
            gpu: points(&[(30, 26), (40, 26), (55, 45), (70, 70), (82, 100), (95, 100)]),
            fixed: 50,
        }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Demand {
    pub cpu: Option<u8>,
    pub gpu: Option<u8>,
    pub target: Option<u8>,
}

fn temperature(value: Option<f32>) -> Option<f32> {
    value.filter(|t| (-50.0..=150.0).contains(t))
}

/// Piecewise linear interpolation on a validated curve. Hold the outer points
/// beyond the editable range and keep fractional sensor readings until rounding.
fn interpolate(points: &[Point], temp: f32) -> u8 {
    let end = points.partition_point(|p| f32::from(p.temp) < temp);
    if end == 0 {
        return points[0].duty;
    }
    let a = points[end - 1];
    let Some(b) = points.get(end) else {
        return a.duty;
    };
    let offset = f64::from(temp) - f64::from(a.temp);
    let rise = f64::from(b.duty) - f64::from(a.duty);
    (f64::from(a.duty) + offset * rise / f64::from(b.temp - a.temp)).round() as u8
}

impl Curves {
    pub fn valid(&self) -> bool {
        self.fixed <= 100
            && [&self.cpu, &self.gpu].into_iter().all(|points| {
                (2..=12).contains(&points.len())
                    && points.iter().all(|p| p.valid())
                    && points.windows(2).all(|w| w[0].temp < w[1].temp)
            })
    }

    pub fn points(&self, input: Input) -> &[Point] {
        match input {
            Input::Cpu => &self.cpu,
            Input::Gpu => &self.gpu,
        }
    }

    fn points_mut(&mut self, input: Input) -> &mut Vec<Point> {
        match input {
            Input::Cpu => &mut self.cpu,
            Input::Gpu => &mut self.gpu,
        }
    }

    /// A dragged node may not cross a neighbour or silently change its index.
    pub fn set(&mut self, input: Input, index: usize, p: Point) -> bool {
        let line = self.points_mut(input);
        if !p.valid()
            || index >= line.len()
            || (index > 0 && line[index - 1].temp >= p.temp)
            || line.get(index + 1).is_some_and(|next| next.temp <= p.temp)
        {
            return false;
        }
        line[index] = p;
        true
    }

    pub fn insert(&mut self, input: Input, p: Point) -> Option<usize> {
        let line = self.points_mut(input);
        if line.len() >= 12 || !p.valid() {
            return None;
        }
        let index = line.binary_search_by_key(&p.temp, |q| q.temp).err()?;
        line.insert(index, p);
        Some(index)
    }

    pub fn remove(&mut self, input: Input, index: usize) -> bool {
        let line = self.points_mut(input);
        if line.len() <= 2 || index >= line.len() {
            return false;
        }
        line.remove(index);
        true
    }

    pub fn evaluate(&self, cpu: Option<f32>, gpu: Option<f32>) -> Demand {
        if !self.valid() {
            return Demand::default();
        }
        let cpu = temperature(cpu).map(|t| interpolate(&self.cpu, t));
        let gpu = temperature(gpu).map(|t| interpolate(&self.gpu, t));
        let target = match self.mode {
            Mode::Cpu => cpu,
            Mode::Gpu => gpu,
            Mode::Fixed => Some(self.fixed),
            // A missing input must not be silently interpreted as a cool device.
            Mode::Mix => cpu.zip(gpu).map(|(a, b)| a.max(b)),
        };
        Demand { cpu, gpu, target }
    }
}

const WINDOW_SECS: u64 = 300;

#[derive(Clone, Debug)]
struct Sample {
    second: u64,
    cpu: Option<f32>,
    gpu: Option<f32>,
}

/// One accepted snapshot per wall-clock second. Keep gaps instead of inventing
/// intermediate observations, including when polling stalls or the PC sleeps.
#[derive(Default, Clone, Debug)]
pub struct History {
    samples: VecDeque<Sample>,
    latest: Option<SystemTime>,
}

impl History {
    /// A source or binding change affects one trace only. Missing seconds
    /// stay missing, so the remaining trace still uses its original timeline.
    pub(crate) fn invalidate(&mut self, input: Input) {
        self.samples.retain_mut(|sample| {
            match input {
                Input::Cpu => sample.cpu = None,
                Input::Gpu => sample.gpu = None,
            }
            sample.cpu.is_some() || sample.gpu.is_some()
        });
    }

    pub fn push(&mut self, at: SystemTime, cpu: Option<f32>, gpu: Option<f32>) {
        if self.latest.is_some_and(|last| at < last) {
            self.samples.clear();
        }
        self.latest = Some(at);
        let Ok(time) = at.duration_since(SystemTime::UNIX_EPOCH) else {
            return;
        };
        let second = time.as_secs();
        while self
            .samples
            .front()
            .is_some_and(|s| second - s.second >= WINDOW_SECS)
        {
            self.samples.pop_front();
        }
        if self.samples.back().is_some_and(|s| s.second == second) {
            self.samples.pop_back();
        }
        self.samples.push_back(Sample {
            second,
            cpu: temperature(cpu),
            gpu: temperature(gpu),
        });
    }

    /// Oldest first. The age in seconds is also the horizontal chart offset.
    pub fn recent(
        &self,
        now: SystemTime,
    ) -> impl Iterator<Item = (u32, Option<f32>, Option<f32>)> + '_ {
        let second = now
            .duration_since(SystemTime::UNIX_EPOCH)
            .ok()
            .filter(|_| self.latest.is_none_or(|last| now >= last))
            .map(|time| time.as_secs());
        self.samples.iter().filter_map(move |s| {
            let age = second?.checked_sub(s.second)?;
            (age < WINDOW_SECS).then_some((age as u32, s.cpu, s.gpu))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn simulated_profiles_take_the_higher_duty_not_the_higher_temperature() {
        let curves = Curves::default();
        for (cpu_t, gpu_t, cpu, gpu) in [
            (43., 36., 30, 26),
            (57., 73., 40, 78),
            (83., 46., 87, 34),
            (62., 60., 46, 53),
        ] {
            assert_eq!(
                curves.evaluate(Some(cpu_t), Some(gpu_t)),
                Demand {
                    cpu: Some(cpu),
                    gpu: Some(gpu),
                    target: Some(cpu.max(gpu)),
                }
            );
        }
    }

    #[test]
    fn interpolate_fractional_temperatures_and_hold_outer_endpoints() {
        let curves = Curves {
            mode: Mode::Cpu,
            cpu: vec![Point { temp: 40, duty: 85 }, Point { temp: 60, duty: 5 }],
            ..Default::default()
        };
        for (t, duty) in [(10., 85), (40., 85), (45.25, 64), (60., 5), (110., 5)] {
            assert_eq!(curves.evaluate(Some(t), None).target, Some(duty));
        }
        // Rounding the fraction 7/12 before multiplying would turn 31.5 into 31.499998.
        let line = [Point { temp: 40, duty: 0 }, Point { temp: 52, duty: 54 }];
        assert_eq!(interpolate(&line, 47.), 32);
    }

    #[test]
    fn required_inputs_depend_on_mode() {
        let mut curves = Curves::default();
        for bad in [
            None,
            Some(f32::NAN),
            Some(f32::INFINITY),
            Some(-51.),
            Some(151.),
        ] {
            let partial = curves.evaluate(bad, Some(70.));
            assert_eq!(partial.cpu, None);
            assert_eq!(partial.gpu, Some(70));
            assert_eq!(partial.target, None);
            assert_eq!(curves.evaluate(Some(70.), bad).target, None);
        }
        curves.mode = Mode::Gpu;
        assert_eq!(curves.evaluate(None, Some(70.)).target, Some(70));
        assert_eq!(curves.evaluate(Some(70.), None).target, None);
        curves.mode = Mode::Fixed;
        curves.fixed = 0;
        assert_eq!(curves.evaluate(None, None).target, Some(0));
        curves.fixed = 101;
        assert!(!curves.valid());
        assert_eq!(curves.evaluate(None, None).target, None);
    }

    #[test]
    fn edits_preserve_order_and_reject_out_of_bounds_changes() {
        let mut curves = Curves::default();
        let original = curves.clone();
        let p = Point { temp: 49, duty: 33 };
        let side = Input::Gpu;
        assert_eq!(curves.insert(side, p), Some(2));
        assert_eq!(curves.insert(side, p), None);
        assert!(!curves.set(side, 2, Point { temp: 40, ..p }));
        assert!(!curves.set(side, 2, Point { temp: 57, ..p }));
        assert!(!curves.set(side, usize::MAX, p));
        assert!(!curves.remove(side, usize::MAX));
        assert_eq!(curves.points(side)[2], p);
        assert!(curves.set(side, 2, Point { duty: 36, ..p }));
        assert_eq!(curves.evaluate(None, Some(49.)).gpu, Some(36));
        assert!(curves.remove(side, 2));
        for invalid in [
            Point { temp: 19, ..p },
            Point { temp: 101, ..p },
            Point { duty: 101, ..p },
        ] {
            assert!(!curves.set(side, 1, invalid));
            assert_eq!(curves.insert(side, invalid), None);
        }
        assert_eq!(curves, original);
    }

    #[test]
    fn configured_curves_have_two_to_twelve_distinct_nodes() {
        let mut curves = Curves::default();
        for temp in 20..26 {
            curves.insert(Input::Cpu, Point { temp, duty: 0 }).unwrap();
        }
        assert!(curves.valid());
        assert_eq!(
            curves.insert(
                Input::Cpu,
                Point {
                    temp: 100,
                    duty: 99
                }
            ),
            None
        );
        while curves.remove(Input::Cpu, 0) {}
        assert_eq!(curves.cpu.len(), 2);
        assert!(curves.valid());
        curves.cpu[1].temp = curves.cpu[0].temp;
        assert!(!curves.valid());
        curves.cpu.clear();
        assert_eq!(curves.evaluate(Some(75.), Some(50.)), Demand::default());
    }

    #[test]
    fn history_replaces_a_second_without_carrying_stale_measurements() {
        let mut h = History::default();
        let start = SystemTime::UNIX_EPOCH;
        h.push(start, Some(40.), Some(50.));
        h.push(start + Duration::from_millis(200), Some(41.), None);
        let now = start + Duration::from_secs(20);
        h.push(now, Some(f32::NAN), Some(51.));
        assert_eq!(
            h.recent(now).collect::<Vec<_>>(),
            [(20, Some(41.), None), (0, None, Some(51.))]
        );
        assert_eq!(h.recent(start).count(), 0);
        h.push(start, Some(30.), None);
        assert_eq!(h.recent(now).collect::<Vec<_>>(), [(20, Some(30.), None)]);
    }

    #[test]
    fn history_expires_while_idle_and_stays_bounded() {
        let mut h = History::default();
        let start = SystemTime::UNIX_EPOCH;
        for i in 1..=1200 {
            h.push(start + Duration::from_secs(i), None, Some(51.));
        }
        let now = start + Duration::from_secs(1200);
        assert_eq!(h.samples.len(), 300);
        assert_eq!(h.recent(now).next().unwrap().0, 299);
        assert_eq!(h.recent(now + Duration::from_secs(299)).count(), 1);
        assert_eq!(h.recent(now + Duration::from_secs(300)).count(), 0);
    }

    #[test]
    fn invalidating_one_input_preserves_the_other_inputs_gaps() {
        let mut history = History::default();
        let start = SystemTime::UNIX_EPOCH;
        let now = start + Duration::from_secs(2);
        history.push(start, Some(40.), Some(50.));
        history.push(start + Duration::from_secs(1), Some(42.), None);
        history.push(now, Some(45.), Some(55.));
        history.invalidate(Input::Cpu);
        assert_eq!(
            history.recent(now).collect::<Vec<_>>(),
            [(2, None, Some(50.)), (0, None, Some(55.))]
        );
        history.invalidate(Input::Gpu);
        assert_eq!(history.recent(now).count(), 0);
    }
}
