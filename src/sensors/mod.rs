//! Resolve each physical group independently, sharing a provider read within a tick.
#[cfg(test)]
mod curve_link;
pub(crate) mod fan_login;
mod fan_regulator;
mod fan_response;
mod fan_session;
mod hwinfo;
mod integrated;
mod manual_link;
pub(crate) mod metrics;
mod nvml;
mod pawnio;
mod routing;
pub use crate::runtime::verify_bundle;
pub use fan_login::FanLogin;
pub use fan_regulator::{FanDemand, FanFrame, Source as FanInput};
pub use fan_response::FanResponse;
pub use fan_session::FanMonitor;
pub use integrated::FanOutcome;
pub use manual_link::Profiles as FanProfiles;
pub use pawnio::installed as pawnio_installed;

pub fn hwinfo_available() -> bool {
    hwinfo::read(None).is_ok_and(|snapshot| snapshot.cpu.is_some() || snapshot.gpu.is_some())
}

use crate::{
    bridge::Bridge,
    model::{Hardware, Mode, Page, Settings, Snapshot, Source},
};
use std::{
    io,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant, SystemTime},
};

const PRIVILEGED_GROUPS: [Hardware; 3] = [Hardware::Cpu, Hardware::Board, Hardware::Fans];

pub struct Sample {
    pub active: Source,
    pub snapshot: Snapshot,
    pub note: Option<String>,
}

#[derive(Default)]
pub struct Sensors {
    pub(crate) background: bool,
    pub(crate) storage: bool,
    collector: Option<pawnio::Collector>,
    bridge: Option<Bridge>,
    retry: Option<Instant>,
    hwinfo_after: Option<SystemTime>,
    nvml: nvml::Nvml,
    last: Option<[Source; 6]>,
    health: CollectorHealth,
}

// LHM enumerates devices at Open(). At login it can find only the GPU
// before the CPU / Super I/O driver is ready and keep returning that subset.
#[derive(Default)]
struct CollectorHealth {
    incomplete: [u8; 3],
    seen: [bool; 3],
    next_restart: Option<Instant>,
}

impl CollectorHealth {
    fn restart(&mut self, s: &Settings, snap: &Snapshot, now: Instant) -> bool {
        // An off-page device may disappear while its readings are still
        // in use by the 3D view. Only expect it if it has reported before
        // or is required by the display. Count consecutive misses per group.
        let page = s.page();
        let groups = [
            (
                Hardware::Cpu,
                matches!(page, Page::CpuFan | Page::CpuClock),
                routing::cpu_ready(s, snap, Source::PawnIo),
            ),
            (Hardware::Gpu, page == Page::Gpu, snap.gpu.is_some()),
            (
                Hardware::Fans,
                page == Page::CpuFan,
                routing::fans_ready(s, snap),
            ),
        ];
        for (i, (h, required, ready)) in groups.into_iter().enumerate() {
            let uses = matches!(s.source_for(h), Source::Auto | Source::PawnIo);
            self.seen[i] |= uses && ready;
            let missing = uses && (required || self.seen[i]) && !ready;
            self.incomplete[i] = if missing {
                self.incomplete[i].saturating_add(1)
            } else {
                0
            };
        }
        if self.incomplete.iter().all(|&count| count < 3)
            || self.next_restart.is_some_and(|t| now < t)
        {
            return false;
        }
        self.incomplete.fill(0);
        // Don't repeatedly re-enumerate a permanently unsupported sensor.
        self.next_restart = Some(now + Duration::from_secs(60));
        true
    }
}

// The CLI reports an error for an unavailable requested display. The live UI
// keeps the other groups and exposes their individual acquisition states.
fn display_sample(s: &Settings, snapshot: Snapshot) -> io::Result<Sample> {
    let state = snapshot.group(s.display_group());
    if s.mode != Mode::Psu
        && let Some(reason) = &state.issue
    {
        return Err(io::Error::other(reason.clone()));
    }
    Ok(Sample {
        active: state.source.unwrap_or(s.source),
        note: state.note.clone(),
        snapshot,
    })
}

impl Sensors {
    fn tray_read(&self, settings: &Settings) -> bool {
        self.background && !self.storage && settings.sensors.bindings.is_empty()
    }

    // Reopening the mapping alone cannot guarantee a new poll. A short
    // suspend can leave the previous sample inside HWiNFO's normal timeout.
    pub(crate) fn after_resume(now: SystemTime) -> Self {
        Self {
            hwinfo_after: Some(now),
            ..Default::default()
        }
    }

    pub fn sample(&mut self, s: &Settings) -> io::Result<Sample> {
        self.sample_with_details(s, None)
    }
    pub fn sample_with_details(
        &mut self,
        s: &Settings,
        details: Option<&mut String>,
    ) -> io::Result<Sample> {
        let snapshot = self.read_groups(s, details, None);
        display_sample(s, snapshot)
    }

    pub(crate) fn read_groups(
        &mut self,
        s: &Settings,
        mut details: Option<&mut String>,
        preview_stop: Option<&AtomicBool>,
    ) -> Snapshot {
        // A display page switch must not cancel the driver's retry cooldown.
        let key = Hardware::ALL.map(|h| s.source_for(h));
        if self.last != Some(key) {
            self.retry = None;
            self.health = CollectorHealth::default();
            self.last = Some(key);
        }
        let mut used = [false; 5];
        let admin = crate::win::elevated();
        // Without elevation PawnIO can return plausible but invalid CPU,
        // board or fan values. Exclude these groups before choosing a fallback
        // rather than overwriting a more specific failure from another source.
        let restricted = (!admin
            && PRIVILEGED_GROUPS
                .into_iter()
                .any(|h| matches!(s.source_for(h), Source::Auto | Source::PawnIo)))
        .then(|| {
            if pawnio::installed() {
                "读取 PawnIO 的 CPU、主板和风扇需要管理员权限"
            } else {
                "请安装 PawnIO 驱动或选择其他来源"
            }
        });
        let snap = routing::resolve(s, self.storage, restricted, |source| {
            // Do not open fallback providers while the preview is closing.
            if preview_stop.is_some_and(|stop| stop.load(Ordering::Relaxed)) {
                return Err(io::ErrorKind::Interrupted.into());
            }
            used[source as usize] = true;
            match source {
                Source::PawnIo => self.pawn(s, details.take(), admin, preview_stop),
                Source::Hwinfo => hwinfo::read(self.hwinfo_after),
                Source::DeepCool => self.deepcool(),
                Source::Nvml => self.nvml.read(),
                Source::Auto => unreachable!(),
            }
        });
        if !used[Source::DeepCool as usize] {
            self.bridge = None;
        }
        if !used[Source::Nvml as usize] {
            self.nvml = Default::default();
        }
        if !used[Source::PawnIo as usize] {
            self.collector = None;
        }
        snap
    }

    fn pawn(
        &mut self,
        s: &Settings,
        details: Option<&mut String>,
        admin: bool,
        preview_stop: Option<&AtomicBool>,
    ) -> io::Result<Snapshot> {
        if self.collector.is_none() {
            if !pawnio::installed() {
                return Err(io::Error::other("请安装 PawnIO 驱动或选择其他来源"));
            }
            if self.retry.is_some_and(|t| Instant::now() < t) {
                return Err(io::Error::other("PawnIO 采集暂不可用，稍后重试"));
            }
            self.retry = Some(Instant::now() + Duration::from_secs(5));
            self.collector = Some(pawnio::Collector::start()?);
        }
        let disks = self.storage
            && matches!(
                s.source_for(Hardware::Storage),
                Source::PawnIo | Source::Auto
            );
        let tray = self.tray_read(s) && details.is_none();
        let result = self
            .collector
            .as_mut()
            .unwrap()
            .read(details, disks, tray, preview_stop);
        match &result {
            Err(_) => {
                self.collector = None;
                self.retry = Some(Instant::now() + Duration::from_secs(5));
            }
            Ok(snap) if admin && self.health.restart(s, snap, Instant::now()) => {
                self.collector = None;
                self.retry = None;
            }
            _ => {}
        }
        result
    }

    fn deepcool(&mut self) -> io::Result<Snapshot> {
        if self.bridge.is_none() {
            self.bridge = Some(Bridge::connect()?);
        }
        let result = self.bridge.as_mut().unwrap().snapshot();
        if result.is_err() {
            self.bridge = None;
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Metrics;

    #[test]
    fn omitted_engine_loads_do_not_change_routes_or_curve_inputs() {
        let mut devices: Vec<metrics::Device> = serde_json::from_str(
            r##"[
            {"kind":"Cpu","name":"CPU","readings":[
                ["Temperature","CPU Package",44],["Load","CPU Total",2],
                ["Clock","CPU Core #1",4010],["Power","CPU Package",30]]},
            {"kind":"GpuNvidia","name":"GPU","readings":[
                ["Temperature","GPU Core",56],["Load","GPU D3D Usage",10],
                ["Clock","GPU Core",1780],["Power","GPU Package",42],
                ["Fan","GPU Fan 1",900],["Load","GPU Memory Controller",5]]},
            {"kind":"SuperIO","name":"Board","readings":[["Fan","CPU Fan",1010]],
                "controls":[{"id":"sys1","name":"System 1","percent":42}]}
        ]"##,
        )
        .unwrap();
        let settings = Settings {
            source: Source::PawnIo,
            ..Default::default()
        };
        let read = |rows: &[metrics::Device]| {
            routing::resolve(&settings, false, None, |_| Ok(metrics::snapshot(rows)))
        };
        let compact = read(&devices);
        assert_eq!(compact.curve_temperatures(), (Some(44.), Some(56.)));
        assert_eq!(compact.cpu.unwrap().mhz, 4010);
        assert_eq!(compact.gpu.unwrap().usage, 10);
        for (device, label) in devices.iter_mut().zip(["CPU Core #1", "D3D 3D"]) {
            device.readings.push(("Load".into(), label.into(), 31.));
        }
        let mut full = read(&devices);
        assert_eq!(full.points.len(), compact.points.len() + 2);
        full.points.retain(|p| {
            p.kind != crate::model::Kind::Load
                || !matches!(p.name.as_str(), "CPU Core #1" | "D3D 3D")
        });
        assert_eq!(full, compact);
    }

    #[test]
    fn visible_storage_or_bound_reads_keep_all_channel_points() {
        let mut sensors = Sensors::default();
        let mut settings = Settings::default();
        assert!(!sensors.tray_read(&settings));
        sensors.background = true;
        assert!(sensors.tray_read(&settings));
        sensors.storage = true;
        assert!(!sensors.tray_read(&settings));
        sensors.storage = false;
        settings
            .sensors
            .bindings
            .insert(crate::model::Target::CpuLoad, "PawnIo/Cpu/example".into());
        assert!(!sensors.tray_read(&settings));
        settings.sensors.bindings.clear();
        assert!(sensors.tray_read(&settings));
        sensors.background = false;
        assert!(!sensors.tray_read(&settings));
    }

    fn select(
        s: &Settings,
        read: impl FnMut(Source) -> io::Result<Snapshot>,
    ) -> io::Result<Sample> {
        display_sample(s, routing::resolve(s, false, None, read))
    }
    fn cpu(fan: bool) -> Snapshot {
        let mut snap = Snapshot {
            cpu: Some(Metrics::default()),
            ..Default::default()
        };
        if fan {
            snap.fans.insert("CPU".into(), 0);
        }
        snap
    }
    #[test]
    fn retries_partial_enumeration_at_boot_but_rate_limits_permanent_gaps() {
        let mut health = CollectorHealth::default();
        let t = Instant::now();
        let s = Settings::default();
        let gpu = Snapshot {
            gpu: Some(Metrics::default()),
            ..Default::default()
        };
        assert!(!health.restart(&s, &gpu, t));
        assert!(!health.restart(&s, &cpu(true), t));
        assert!(!health.restart(&s, &gpu, t));
        assert!(!health.restart(&s, &gpu, t));
        assert!(health.restart(&s, &gpu, t));
        for _ in 0..10 {
            assert!(!health.restart(&s, &cpu(false), t + Duration::from_secs(10)));
        }
        assert!(health.restart(&s, &cpu(false), t + Duration::from_secs(61)));
        assert!(!health.restart(&s, &cpu(true), t + Duration::from_secs(62)));
    }

    #[test]
    fn disappearing_off_page_telemetry_is_retried_after_three_consecutive_misses() {
        let s = Settings {
            mode: Mode::Gpu,
            ..Default::default()
        };
        let mut health = CollectorHealth::default();
        let now = Instant::now();
        let mut frame = Snapshot {
            gpu: Some(Metrics::default()),
            ..Default::default()
        };
        // Never assume a GPU-only reader has access to board temperatures or fans.
        for _ in 0..4 {
            assert!(!health.restart(&s, &frame, now));
        }
        frame.fans.insert("CPU".into(), 0);
        frame.cpu = Some(Metrics::default());
        assert!(!health.restart(&s, &frame, now));
        for _ in 0..4 {
            frame.fans.clear();
            frame.cpu = Some(Metrics::default());
            assert!(!health.restart(&s, &frame, now));
            frame.fans.insert("CPU".into(), 0);
            frame.cpu = None;
            assert!(!health.restart(&s, &frame, now));
        }
        assert!(!health.restart(&s, &frame, now));
        assert!(health.restart(&s, &frame, now));
    }

    #[test]
    fn fan_page_does_not_depend_on_clock_telemetry() {
        let settings = Settings {
            source: Source::PawnIo,
            ..Default::default()
        };
        let mut snap = cpu(true);
        snap.cpu = Some(Metrics {
            temp_c: 44.25,
            watts: 38,
            usage: 1,
            mhz: 0,
        });
        snap.fans.insert("CPU".into(), 1096);
        let fan = select(&settings, |_| Ok(snap.clone())).unwrap();
        assert_eq!(Page::select(&settings, &fan.snapshot), Page::CpuFan);
        let clock = Settings {
            cpu_field: crate::model::CpuField::Clock,
            ..settings
        };
        assert!(select(&clock, |_| Ok(snap.clone())).is_err());
        assert_eq!(Page::select(&clock, &snap), Page::Off);
    }
    #[test]
    fn first_complete_source_wins_including_stopped_fan() {
        let mut tried = vec![];
        let sample = select(&Settings::default(), |src| {
            tried.push(src);
            let mut frame = cpu(true);
            frame.gpu = frame.cpu;
            frame.memory.load = Some(20.);
            frame.board.cpu_c = Some(45.);
            Ok(frame)
        })
        .unwrap();
        assert_eq!(tried, [Source::PawnIo]);
        assert_eq!(sample.active, Source::PawnIo);
        let sample = select(&Settings::default(), |src| match src {
            Source::PawnIo => Ok(cpu(false)),
            Source::Hwinfo => Ok(cpu(true)),
            _ => Ok(Snapshot::default()),
        })
        .unwrap();
        assert_eq!(sample.active, Source::PawnIo);
        assert_eq!(
            sample.snapshot.group(Hardware::Fans).source,
            Some(Source::Hwinfo)
        );
    }
    #[test]
    fn skips_wrong_device_but_never_overrides_explicit_source() {
        let resolve = |src| match src {
            Source::PawnIo => Ok(Snapshot {
                gpu: Some(Metrics::default()),
                ..Default::default()
            }),
            Source::Hwinfo => Err(io::Error::other("stale")),
            Source::DeepCool => Ok(cpu(true)),
            _ => panic!(),
        };
        assert_eq!(
            select(&Settings::default(), resolve).unwrap().active,
            Source::DeepCool
        );
        for source in [Source::PawnIo, Source::Hwinfo] {
            assert!(
                select(
                    &Settings {
                        source,
                        ..Default::default()
                    },
                    resolve
                )
                .is_err()
            );
        }
        let gpu = Settings {
            mode: Mode::Gpu,
            ..Default::default()
        };
        assert_eq!(select(&gpu, resolve).unwrap().active, Source::PawnIo);
    }
}
