//! Resolve each physical group independently, sharing a provider read within a tick.
mod hwinfo;
pub(crate) mod metrics;
mod nvml;
mod pawnio;
mod routing;
pub use crate::runtime::verify_bundle;
pub use pawnio::installed as pawnio_installed;

pub fn hwinfo_available() -> bool {
    hwinfo::read().is_ok_and(|snapshot| snapshot.cpu.is_some() || snapshot.gpu.is_some())
}

use crate::{
    bridge::Bridge,
    model::{Hardware, Mode, Page, Settings, Snapshot, Source},
};
use std::{
    io,
    time::{Duration, Instant},
};

pub struct Sample {
    pub active: Source,
    pub snapshot: Snapshot,
    pub note: Option<String>,
}

#[derive(Default)]
pub struct Sensors {
    pub(crate) storage: bool,
    collector: Option<pawnio::Collector>,
    bridge: Option<Bridge>,
    retry: Option<Instant>,
    nvml: nvml::Nvml,
    last: Option<([Source; 6], Mode)>,
    health: CollectorHealth,
}

// LHM enumerates devices at Open(). At login it can find only the GPU
// before the CPU / Super I/O driver is ready and keep returning that subset.
#[derive(Default)]
struct CollectorHealth {
    incomplete: u8,
    next_restart: Option<Instant>,
}

impl CollectorHealth {
    fn restart(&mut self, s: &Settings, snap: &Snapshot, now: Instant) -> bool {
        let uses = |h| matches!(s.source_for(h), Source::Auto | Source::PawnIo);
        let missing = match s.page() {
            Page::CpuFan => {
                (uses(Hardware::Cpu) && snap.cpu.is_none())
                    || (uses(Hardware::Fans) && !snap.fans.contains_key(&s.fan))
            }
            Page::CpuClock => uses(Hardware::Cpu) && snap.cpu.is_none_or(|m| m.mhz == 0),
            Page::Gpu => uses(Hardware::Gpu) && snap.gpu.is_none(),
            _ => false,
        };
        if !missing {
            self.incomplete = 0;
            return false;
        }
        self.incomplete = self.incomplete.saturating_add(1);
        if self.incomplete < 3 || self.next_restart.is_some_and(|t| now < t) {
            return false;
        }
        self.incomplete = 0;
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
    pub fn sample(&mut self, s: &Settings) -> io::Result<Sample> {
        self.sample_with_details(s, None)
    }
    pub fn sample_with_details(
        &mut self,
        s: &Settings,
        details: Option<&mut String>,
    ) -> io::Result<Sample> {
        let snapshot = self.read_groups(s, details);
        display_sample(s, snapshot)
    }

    pub(crate) fn read_groups(
        &mut self,
        s: &Settings,
        mut details: Option<&mut String>,
    ) -> Snapshot {
        let key = (Hardware::ALL.map(|h| s.source_for(h)), s.mode);
        if self.last != Some(key) {
            self.retry = None;
            self.health = CollectorHealth::default();
            self.last = Some(key);
        }
        let mut used = [false; 5];
        let admin = crate::win::elevated();
        let mut snap = routing::resolve(s, self.storage, |source| {
            used[source as usize] = true;
            match source {
                Source::PawnIo => {
                    let mut frame = self.pawn(s, details.take(), admin)?;
                    if !admin {
                        // A driver may return plausible but invalid partial CPU values
                        // without privilege. Independent GPU reads still work.
                        frame.cpu = None;
                        frame.cpu_detail = Default::default();
                        frame.fans.clear();
                        frame.points.retain(|p| {
                            !matches!(p.hardware, Hardware::Cpu | Hardware::Board | Hardware::Fans)
                        });
                        frame.board = Default::default();
                    }
                    Ok(frame)
                }
                Source::Hwinfo => hwinfo::read(),
                Source::DeepCool => self.deepcool(),
                Source::Nvml => self.nvml.read(),
                Source::Auto => unreachable!(),
            }
        });
        if !admin && used[Source::PawnIo as usize] && pawnio::installed() {
            for h in [Hardware::Cpu, Hardware::Board, Hardware::Fans] {
                let g = &mut snap.groups[h as usize];
                if g.source.is_none() && matches!(s.source_for(h), Source::Auto | Source::PawnIo) {
                    g.issue = Some("读取 PawnIO 的 CPU、主板和风扇需要管理员权限".into());
                }
            }
        }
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
    ) -> io::Result<Snapshot> {
        if !admin
            && !matches!(s.source_for(Hardware::Gpu), Source::PawnIo | Source::Auto)
            && !matches!(
                s.source_for(Hardware::Memory),
                Source::PawnIo | Source::Auto
            )
            && !(self.storage
                && matches!(
                    s.source_for(Hardware::Storage),
                    Source::PawnIo | Source::Auto
                ))
        {
            self.collector = None;
            return Err(io::Error::other(if pawnio::installed() {
                "读取 CPU 和风扇需要管理员权限"
            } else {
                "请安装 PawnIO 驱动或选择其他来源"
            }));
        }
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
        let result = self.collector.as_mut().unwrap().read(details, disks);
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
            self.bridge = Some(
                Bridge::connect().map_err(|_| io::Error::other("无法连接 DeepCool 传感器服务"))?,
            );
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
    fn select(
        s: &Settings,
        read: impl FnMut(Source) -> io::Result<Snapshot>,
    ) -> io::Result<Sample> {
        display_sample(s, routing::resolve(s, false, read))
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
