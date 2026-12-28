//! Sensor-driven scene state. No controls, hardware calls, or independent sampling.
use super::mesh::{Drive, ROTORS, Rotor, V};
use ch270::model::{Settings, Snapshot};
use std::{f32::consts::TAU, time::Instant};

/// A continuous visual scale in Celsius, independent of display units.
/// These are palette stops, not thermal limits or health assessments.
pub(in crate::ui) fn thermal_color(c: f32) -> u32 {
    let colors = [0x269cea_u32, 0x00c9a7, 0xffb02e, 0xf34b40];
    let p = ((c - 30.) / 20.).clamp(0., 3.);
    let i = (p as usize).min(2);
    let channel = |shift: u32| {
        let a = ((colors[i] >> shift) & 255) as f32;
        let b = ((colors[i + 1] >> shift) & 255) as f32;
        (a + (b - a) * (p - i as f32)).round() as u32
    };
    channel(16) << 16 | channel(8) << 8 | channel(0)
}

// Seven independent input speeds. The three modeled GPU fans use the same input.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(in crate::ui::twin) struct Frame {
    pub phases: [f32; 7],
    pub tints: [Option<u32>; 2],
}

#[derive(Default)]
pub(super) struct State {
    pub frame: Frame,
    rpm: [u16; 7],
    last: Option<Instant>,
}

impl State {
    pub fn sync(&mut self, settings: &Settings, snap: &Snapshot, enabled: bool) {
        let opts = &settings.dynamics;
        self.frame.tints = [snap.cpu, snap.gpu].map(|m| {
            m.filter(|v| opts.thermal && v.temp_c.is_finite())
                .map(|v| thermal_color(v.temp_c))
        });
        let tach = |v: Option<u16>| v.filter(|rpm| *rpm < 10_000).unwrap_or_default();
        self.rpm.fill(0);
        if opts.spin && enabled {
            self.rpm[0] = tach(snap.fans.get(&settings.fan).copied());
            self.rpm[1] = tach(snap.gpu.and(snap.gpu_rpm));
            for (slot, header) in self.rpm[2..].iter_mut().zip(&opts.headers) {
                *slot = tach(header.as_ref().and_then(|key| snap.fans.get(key)).copied());
            }
        }
        if self.moving() {
            self.last.get_or_insert_with(Instant::now);
        } else {
            self.last = None;
        }
    }

    pub fn moving(&self) -> bool {
        self.rpm.iter().any(|&rpm| rpm != 0)
    }

    pub fn pause(&mut self) {
        self.last = None;
        self.rpm.fill(0);
    }

    pub fn step(&mut self, now: Instant) {
        let Some(previous) = self.last else { return };
        self.last = Some(now);
        let elapsed = now.saturating_duration_since(previous).as_secs_f32();
        if elapsed > 0.25 {
            // Do not replay a suspended window or a blocked message pump.
            return;
        }
        for (angle, rpm) in self.frame.phases.iter_mut().zip(self.rpm) {
            // Slow the visual speed by 40x. With nine identical blades a step
            // beyond half the blade spacing can appear to spin backwards.
            let turns = (rpm as f32 * elapsed / (60. * 40.)).min(1. / 24.);
            *angle = (*angle + turns * TAU) % TAU;
        }
    }
}

/// One pair of HLSL float4 registers per hub. The same coefficients transform
/// normals and points in software. Exploded-view shifts are applied afterwards.
#[derive(Clone, Copy, Default)]
#[repr(C)]
pub(super) struct Spin {
    center_sin: [f32; 4],
    axis_delta: [f32; 4],
}

impl Frame {
    pub fn spins(self, rotors: &[Rotor]) -> [Spin; ROTORS] {
        let mut spins = [Spin::default(); ROTORS];
        for (slot, rotor) in spins.iter_mut().zip(rotors) {
            let channel = match rotor.drive {
                Drive::Cpu => 0,
                Drive::Gpu => 1,
                Drive::Header(i) => 2 + i,
            };
            let (sin, cos) = self.phases[channel].sin_cos();
            let V(x, y, z) = rotor.center;
            let V(a, b, c) = rotor.axis;
            *slot = Spin {
                center_sin: [x, y, z, sin],
                axis_delta: [a, b, c, cos - 1.],
            };
        }
        spins
    }
}

impl Spin {
    pub fn vector(self, v: V) -> V {
        let [x, y, z, delta] = self.axis_delta;
        let axis = V(x, y, z);
        v + axis.cross(v) * self.center_sin[3] + (v - axis * v.dot(axis)) * delta
    }
    pub fn point(self, p: V) -> V {
        let [x, y, z, _] = self.center_sin;
        let pivot = V(x, y, z);
        pivot + self.vector(p - pivot)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ch270::model::Metrics;
    use std::time::Duration;

    #[test]
    fn speed_follows_only_the_bound_sensor_and_survives_neither_loss_nor_suspend() {
        let mut s = Settings::default();
        let mut snap = Snapshot {
            cpu: Some(Metrics {
                temp_c: 50.,
                ..Default::default()
            }),
            gpu: Some(Metrics {
                temp_c: 70.,
                ..Default::default()
            }),
            gpu_rpm: Some(0),
            fans: [("CPU".into(), 1200), ("System 4".into(), 600)].into(),
        };
        let mut live = State::default();
        live.sync(&s, &snap, true);
        assert_eq!(live.rpm, [1200, 0, 0, 0, 0, 0, 0]);
        s.dynamics.headers[0] = Some("System 4".into());
        s.dynamics.headers[4] = Some("System 4".into());
        snap.gpu_rpm = Some(1500);
        live.sync(&s, &snap, true);
        let t = live.last.unwrap();
        live.step(t + Duration::from_millis(30));
        let a = live.frame.phases;
        assert!((a[0] - TAU * 0.015).abs() < 1e-6);
        assert!(a[1] > a[0] && a[2] == a[6] && a[2] == a[0] * 0.5 && a[3] == 0.);
        assert_eq!(live.frame.tints, [Some(0x00c9a7), Some(0xffb02e)]);
        live.step(t + Duration::from_secs(30));
        assert_eq!(a, live.frame.phases);
        snap.gpu_rpm = Some(0);
        snap.fans.remove("CPU");
        live.sync(&s, &snap, true);
        live.step(t + Duration::from_millis(30030));
        assert_eq!(a[..2], live.frame.phases[..2]);
        assert!(live.frame.phases[2] > a[2]);
        live.sync(&s, &Snapshot::default(), true);
        assert_eq!(live.frame.tints, [None, None]);
        assert!(!live.moving());
        live.sync(&s, &snap, false);
        assert!(!live.moving());
        assert!(live.frame.tints[0].is_some());
        s.dynamics.thermal = false;
        s.dynamics.spin = false;
        live.sync(&s, &snap, true);
        assert!(!live.moving());
        assert_eq!(live.frame.tints, [None, None]);
    }

    #[test]
    fn rotate_only_vanes_around_their_real_hub() {
        let m = super::super::mesh::case();
        assert_eq!(m.rotors.len(), ROTORS);
        let spins = Frame {
            phases: [1.3; 7],
            ..Default::default()
        }
        .spins(&m.rotors);
        for (i, rotor) in m.rotors.iter().enumerate() {
            let spin = spins[i];
            let blade: Vec<_> = m
                .faces
                .iter()
                .filter(|f| f.rotor == Some(i as u8))
                .collect();
            assert_eq!(blade.len(), 9 * 7 * 3 * 2);
            assert!(!blade.iter().any(|f| f.part == super::super::Part::Psu));
            for f in blade {
                let a = f.vertices[0] - rotor.center;
                let b = spin.point(f.vertices[0]) - rotor.center;
                assert!((a.dot(a) - b.dot(b)).abs() < 0.02);
                assert!((a.dot(rotor.axis) - b.dot(rotor.axis)).abs() < 0.0001);
                assert!((a - b).dot(a - b) > 1.);
            }
        }
    }
}
