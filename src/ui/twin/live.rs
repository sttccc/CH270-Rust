//! Sensor-driven scene state. No controls, hardware calls, or independent sampling.
use super::mesh::{Drive, M2_ZONES, ROTORS, Rotor, V, ZONES, Zone};
use ch270::model::{FanSlot, Settings, Snapshot};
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

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(in crate::ui::twin) struct Frame {
    pub phases: [f32; ROTORS],
    pub tints: [Option<u32>; ZONES],
}

#[derive(Default)]
pub(super) struct State {
    pub frame: Frame,
    turns_per_sec: [f32; ROTORS],
    last: Option<Instant>,
}

impl State {
    pub fn sync(&mut self, settings: &Settings, snap: &Snapshot, enabled: bool) {
        let opts = &settings.dynamics;
        for (zone, temp) in [
            (Zone::Cpu, snap.cpu.map(|m| m.temp_c)),
            (Zone::Ccd1, snap.cpu_detail.ccd_c[0]),
            (Zone::Ccd2, snap.cpu_detail.ccd_c[1]),
            (
                Zone::Iod,
                snap.cpu_detail
                    .iod_hotspot_c
                    .or(snap.cpu_detail.iod_average_c),
            ),
            (Zone::Socket, snap.board.cpu_c),
            (Zone::Gpu, snap.gpu.map(|m| m.temp_c)),
            (Zone::Vram, snap.gpu.and(snap.gpu_detail.vram_c)),
            (Zone::Vrm, snap.board.vrm_c),
            (Zone::Chipset, snap.board.chipset_c),
            (
                Zone::Memory,
                snap.memory.temps_c.iter().copied().reduce(f32::max),
            ),
        ] {
            self.frame.tints[zone as usize] = temp
                .filter(|v| opts.thermal && v.is_finite())
                .map(thermal_color);
        }
        for (zone, binding) in M2_ZONES.into_iter().zip(opts.slots.iter()) {
            self.frame.tints[zone as usize] = binding
                .as_ref()
                .and_then(|key| snap.disk_index(key))
                .and_then(|i| snap.disks[i].temp_c)
                .filter(|t| opts.thermal && t.is_finite())
                .map(thermal_color);
        }
        // Slow measured rates by 40x. The PSU has no tachometer channel.
        let tach = |v: Option<u16>| {
            f32::from(v.filter(|rpm| *rpm < 10_000).unwrap_or_default()) / (60. * 40.)
        };
        self.turns_per_sec.fill(0.);
        if opts.spin && enabled {
            self.turns_per_sec[Drive::Psu.channel()] = 0.30;
            self.turns_per_sec[Drive::Cpu.channel()] = tach(snap.fans.get(&settings.fan).copied());
            for (i, rpm) in snap.gpu_detail.rpm.into_iter().enumerate() {
                self.turns_per_sec[Drive::Gpu(i).channel()] = tach(snap.gpu.and(rpm));
            }
            for slot in FanSlot::ORDER {
                if opts.fans.installed(slot) {
                    self.turns_per_sec[Drive::Header(slot as usize).channel()] = tach(
                        opts.header(slot)
                            .and_then(|key| snap.fans.get(key))
                            .copied(),
                    );
                }
            }
        }
        if self.moving() {
            self.last.get_or_insert_with(Instant::now);
        } else {
            self.last = None;
        }
    }

    pub fn card_only(&mut self) {
        // There is no PSU animation behind the isolated card. A card with
        // stopped or missing tachometers should be able to go completely idle.
        for (i, speed) in self.turns_per_sec.iter_mut().enumerate() {
            if !(Drive::Gpu(0).channel()..=Drive::Gpu(2).channel()).contains(&i) {
                *speed = 0.;
            }
        }
        if !self.moving() {
            self.last = None;
        }
    }

    pub fn isolate(&mut self, drive: Drive) {
        // The preview contains a single unlit fan. Other channels must not
        // dirty the render cache or keep the animation timer running.
        let channel = drive.channel();
        let speed = self.turns_per_sec[channel];
        self.turns_per_sec.fill(0.);
        self.turns_per_sec[channel] = speed;
        self.frame.tints.fill(None);
        if speed == 0. {
            self.last = None;
        }
    }

    pub fn moving(&self) -> bool {
        self.turns_per_sec.iter().any(|&rate| rate > 0.)
    }

    pub fn pause(&mut self) {
        self.last = None;
        self.turns_per_sec.fill(0.);
    }

    pub fn step(&mut self, now: Instant) {
        let Some(previous) = self.last else { return };
        self.last = Some(now);
        let elapsed = now.saturating_duration_since(previous).as_secs_f32();
        if elapsed > 0.25 {
            // Do not replay a suspended window or a blocked message pump.
            return;
        }
        for (angle, rate) in self.frame.phases.iter_mut().zip(self.turns_per_sec) {
            // With nine identical blades a step
            // beyond half the blade spacing can appear to spin backwards.
            let turns = (rate * elapsed).min(1. / 24.);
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
            let channel = rotor.drive.channel();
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
    fn cpu_temperatures_do_not_substitute_for_missing_dies_or_the_socket() {
        let mut state = State::default();
        let mut snap = Snapshot {
            cpu: Some(Metrics {
                temp_c: 62.,
                ..Default::default()
            }),
            ..Default::default()
        };
        snap.board.cpu_c = Some(48.);
        snap.cpu_detail.ccd_c = [Some(50.), Some(37.)];
        let mut settings = Settings::default();
        state.sync(&settings, &snap, false);
        for (zone, c) in [
            (Zone::Cpu, 62.),
            (Zone::Socket, 48.),
            (Zone::Ccd1, 50.),
            (Zone::Ccd2, 37.),
        ] {
            assert_eq!(state.frame.tints[zone as usize], Some(thermal_color(c)));
        }
        assert_eq!(state.frame.tints[Zone::Iod as usize], None);
        snap.cpu_detail.iod_hotspot_c = Some(52.);
        snap.cpu_detail.ccd_c[1] = None;
        snap.board.cpu_c = None;
        state.sync(&settings, &snap, false);
        assert_eq!(
            state.frame.tints[Zone::Iod as usize],
            Some(thermal_color(52.))
        );
        assert_eq!(state.frame.tints[Zone::Ccd2 as usize], None);
        assert_eq!(state.frame.tints[Zone::Socket as usize], None);
        settings.dynamics.thermal = false;
        state.sync(&settings, &snap, false);
        assert_eq!(state.frame.tints, [None; ZONES]);
    }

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
            fans: [("CPU".into(), 1200), ("System 4".into(), 600)].into(),
            ..Default::default()
        };
        let mut live = State::default();
        live.sync(&s, &snap, true);
        assert_eq!(live.turns_per_sec[Drive::Cpu.channel()], 0.5);
        assert!(
            live.turns_per_sec[1..Drive::Psu.channel()]
                .iter()
                .all(|&rate| rate == 0.)
        );
        s.dynamics.headers[0] = Some("System 4".into());
        s.dynamics.headers[4] = Some("System 4".into());
        snap.gpu_detail.rpm = [Some(1500), Some(0), Some(750)];
        snap.gpu_detail.vram_c = Some(90.);
        snap.board.vrm_c = Some(30.);
        snap.board.chipset_c = Some(50.);
        snap.memory.temps_c = vec![30., 70.];
        live.sync(&s, &snap, true);
        let t = live.last.unwrap();
        live.step(t + Duration::from_millis(30));
        let a = live.frame.phases;
        assert!((a[0] - TAU * 0.015).abs() < 1e-6);
        assert!(a[1] > a[0] && a[4] == a[8] && a[4] == a[0] * 0.5 && a[2] == 0.);
        assert_eq!(a[3], a[1] * 0.5);
        assert_eq!(
            live.frame.tints[..6],
            [0x00c9a7, 0xffb02e, 0xf34b40, 0x269cea, 0x00c9a7, 0xffb02e].map(Some)
        );
        live.step(t + Duration::from_secs(30));
        assert_eq!(a, live.frame.phases);
        snap.gpu_detail.rpm = [None, Some(800), Some(0)];
        snap.fans.remove("CPU");
        live.sync(&s, &snap, true);
        live.step(t + Duration::from_millis(30030));
        assert_eq!(a[..2], live.frame.phases[..2]);
        assert!(live.frame.phases[2] > a[2]);
        assert_eq!(live.frame.phases[3], a[3]);
        live.sync(&s, &Snapshot::default(), true);
        assert_eq!(live.frame.tints, [None; ZONES]);
        assert!(
            live.turns_per_sec[..Drive::Psu.channel()]
                .iter()
                .all(|&rate| rate == 0.)
        );
        live.sync(&s, &snap, false);
        assert!(!live.moving());
        assert!(live.frame.tints[0].is_some());
        s.dynamics.thermal = false;
        s.dynamics.spin = false;
        live.sync(&s, &snap, true);
        assert!(!live.moving());
        assert_eq!(live.frame.tints, [None; ZONES]);
    }

    #[test]
    fn m2_temperatures_follow_only_a_unique_manually_placed_drive() {
        use ch270::model::{DiskDetail, DiskKey};
        let key = DiskKey {
            name: "SSD 0".into(),
            instance: None,
        };
        let mut state = State::default();
        let mut settings = Settings::default();
        let mut snap = Snapshot {
            disks: vec![DiskDetail {
                key: Some(key.clone()),
                temp_c: Some(48.),
                ..Default::default()
            }],
            ..Default::default()
        };
        state.sync(&settings, &snap, false);
        assert_eq!(state.frame.tints, [None; ZONES]);
        for (i, zone) in M2_ZONES.into_iter().enumerate() {
            settings.dynamics.place_disk(key.clone(), Some(i));
            state.sync(&settings, &snap, false);
            assert_eq!(state.frame.tints[zone as usize], Some(thermal_color(48.)));
            assert_eq!(state.frame.tints.iter().flatten().count(), 1);
        }
        snap.disks.push(snap.disks[0].clone());
        state.sync(&settings, &snap, false);
        assert_eq!(state.frame.tints, [None; ZONES]);
        snap.disks.pop();
        settings.dynamics.thermal = false;
        state.sync(&settings, &snap, false);
        assert_eq!(state.frame.tints, [None; ZONES]);
    }

    #[test]
    fn only_the_psu_runs_without_telemetry_and_obeys_animation_settings() {
        let mut live = State::default();
        let mut settings = Settings::default();
        let empty = Snapshot::default();
        live.sync(&settings, &empty, true);
        assert!(live.moving());
        let t = live.last.unwrap();
        live.step(t + Duration::from_millis(32));
        let phases = live.frame.phases;
        assert!(phases[Drive::Psu.channel()] > 0.);
        assert!(phases[..Drive::Psu.channel()].iter().all(|&a| a == 0.));
        live.pause();
        live.step(t + Duration::from_millis(64));
        assert_eq!(live.frame.phases, phases);
        live.sync(&settings, &empty, false);
        assert!(!live.moving());
        settings.dynamics.spin = false;
        live.sync(&settings, &empty, true);
        assert!(!live.moving());
    }

    #[test]
    fn hidden_middle_rotor_never_borrows_the_bottom_channel() {
        use ch270::model::SideSize;
        let mut s = Settings::default();
        let mut state = State::default();
        let snap = Snapshot {
            fans: [("A".into(), 1200), ("B".into(), 600)].into(),
            ..Default::default()
        };
        let mid = FanSlot::SideMiddle;
        let channel = Drive::Header(mid as usize).channel();
        let bottom = Drive::Header(FanSlot::Bottom as usize).channel();
        s.dynamics.set_header(mid, Some("A".into()));
        s.dynamics.set_header(FanSlot::Bottom, Some("B".into()));
        for (size, installed, rate) in [
            (SideSize::Mm120, false, 0.),
            (SideSize::Mm120, true, 0.5),
            (SideSize::Mm140, true, 0.),
            (SideSize::Mm120, true, 0.5),
        ] {
            s.dynamics.fans.side = size;
            s.dynamics.fans.positions[mid as usize].installed = installed;
            state.sync(&s, &snap, true);
            assert_eq!(state.turns_per_sec[channel], rate);
            assert_eq!(state.turns_per_sec[bottom], 0.25);
            assert_eq!(state.turns_per_sec[Drive::Psu.channel()], 0.30);
        }
    }

    #[test]
    fn rotate_only_vanes_around_their_real_hub() {
        let m = super::super::mesh::case();
        assert_eq!(m.rotors.len(), 5 + m.layout.count());
        let spins = Frame {
            phases: [1.3; ROTORS],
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
            assert!(blade.len() >= 9 * 9 * 4 * 2);
            assert!(
                blade
                    .iter()
                    .all(|f| (f.part == super::super::Part::Psu) == (rotor.drive == Drive::Psu))
            );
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
