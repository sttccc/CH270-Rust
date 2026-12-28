//! Select one coherent snapshot for the current page. Never splice sensors
//! from two services (which may be monitoring different CPUs / GPUs).
mod hwinfo;
mod metrics;
mod pawnio;
pub use crate::runtime::verify_bundle;
pub use pawnio::installed as pawnio_installed;

pub fn hwinfo_available() -> bool {
    hwinfo::read().is_ok_and(|snapshot| snapshot.cpu.is_some() || snapshot.gpu.is_some())
}

use crate::{
    bridge::Bridge,
    model::{Mode, Page, Settings, Snapshot, Source},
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
    last: Option<(Source, Mode)>,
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
        let missing = match s.page() {
            Page::CpuFan => snap.cpu.is_none() || !snap.fans.contains_key(&s.fan),
            Page::CpuClock => snap.cpu.is_none_or(|m| m.mhz == 0),
            Page::Gpu => snap.gpu.is_none(),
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

fn select(
    s: &Settings,
    mut read: impl FnMut(Source) -> io::Result<Snapshot>,
) -> io::Result<Sample> {
    let mut partial = None;
    let mut issue = None;
    for source in [Source::PawnIo, Source::Hwinfo, Source::DeepCool] {
        if s.source != Source::Auto && s.source != source {
            continue;
        }
        let snapshot = match read(source).and_then(|snap| {
            if s.page() == Page::CpuClock && snap.cpu.is_some_and(|cpu| cpu.mhz == 0) {
                Err(io::Error::other("缺少 CPU 频率，可切换到转速页"))
            } else if (s.mode == Mode::Cpu && snap.cpu.is_none())
                || (s.mode == Mode::Gpu && snap.gpu.is_none())
            {
                Err(io::Error::other(format!(
                    "缺少完整的 {} 读数",
                    s.mode.label()
                )))
            } else {
                Ok(snap)
            }
        }) {
            Ok(v) => v,
            Err(e) => {
                if s.source != Source::Auto {
                    return Err(e);
                }
                if issue.is_none() {
                    issue = Some(e.to_string());
                }
                continue;
            }
        };
        let missing = s.page() == Page::CpuFan && !snapshot.fans.contains_key(&s.fan);
        let sample = Sample {
            active: source,
            snapshot,
            note: issue.clone(),
        };
        if !missing || s.source != Source::Auto {
            return Ok(sample);
        }
        if partial.is_none() {
            issue = Some(format!("{} 缺少所选风扇", source.label()));
            partial = Some(sample);
        }
    }
    partial.ok_or_else(|| io::Error::other(issue.unwrap_or_else(|| "没有可用传感器".into())))
}

impl Sensors {
    pub fn sample(&mut self, s: &Settings) -> io::Result<Sample> {
        self.sample_with_details(s, None)
    }
    pub fn sample_with_details(
        &mut self,
        s: &Settings,
        mut details: Option<&mut String>,
    ) -> io::Result<Sample> {
        let key = (s.source, s.mode);
        if self.last != Some(key) {
            self.retry = None;
            self.health = CollectorHealth::default();
            self.last = Some(key);
            if !matches!(s.source, Source::Auto | Source::PawnIo) {
                self.collector = None;
            }
            if s.source != Source::DeepCool {
                self.bridge = None;
            }
        }
        let result = select(s, |source| match source {
            Source::PawnIo => self.pawn(s, details.take()),
            Source::Hwinfo => hwinfo::read(),
            Source::DeepCool => self.deepcool(),
            Source::Auto => unreachable!(),
        });
        if !matches!(&result, Ok(sample) if sample.active==Source::DeepCool) {
            self.bridge = None;
        }
        result
    }

    fn pawn(&mut self, s: &Settings, details: Option<&mut String>) -> io::Result<Snapshot> {
        if s.mode == Mode::Cpu && !crate::win::elevated() {
            self.collector = None;
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                if pawnio::installed() {
                    "读取 CPU 和风扇需要管理员权限"
                } else {
                    "请安装 PawnIO 驱动或选择其他来源"
                },
            ));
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
        let result = self.collector.as_mut().unwrap().read(details, self.storage);
        match &result {
            Err(_) => {
                self.collector = None;
                self.retry = Some(Instant::now() + Duration::from_secs(5));
            }
            Ok(snap) if self.health.restart(s, snap, Instant::now()) => {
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
            Ok(cpu(true))
        })
        .unwrap();
        assert_eq!(tried, [Source::PawnIo]);
        assert_eq!(sample.active, Source::PawnIo);
        let sample = select(&Settings::default(), |src| match src {
            Source::PawnIo => Ok(cpu(false)),
            Source::Hwinfo => Ok(cpu(true)),
            _ => panic!(),
        })
        .unwrap();
        assert_eq!(sample.active, Source::Hwinfo);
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
