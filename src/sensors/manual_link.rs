//! The four positions are fixed on both sides of this private pipe:
//! CPU_FAN, SYS_FAN1, SYS_FAN2, SYS_FAN4. Neither the pump nor the vacant
//! connector has a slot. The parent cannot select or open a physical output.
use super::{
    fan_regulator::{Controller, Source, parse_curve},
    nvml::Nvml,
};
use crate::{curves::Point, model::Settings};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, BufRead, BufReader, Write},
    os::windows::fs::MetadataExt,
    path::Path,
    process::Command,
};

fn default_sources() -> [Source; 4] {
    [Source::Cpu, Source::Max, Source::Max, Source::Max]
}

/// Coordinates, sensors and user-set lower limits only, never consent or active targets.
#[derive(Serialize, Deserialize, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub(super) struct Profiles {
    source: [Source; 4],
    minimum: [u8; 4],
    cpu_fan: Vec<Point>,
    sys_fan1: Vec<Point>,
    sys_fan2: Vec<Point>,
    sys_fan4: Vec<Point>,
}

impl Default for Profiles {
    fn default() -> Self {
        let line = |duties: [u8; 5]| {
            [25, 40, 55, 70, 85]
                .into_iter()
                .zip(duties)
                .map(|(temp, duty)| Point { temp, duty })
                .collect()
        };
        let case = || line([40, 45, 60, 75, 100]);
        Self {
            source: default_sources(),
            minimum: [60, 40, 40, 40],
            cpu_fan: line([60, 65, 75, 90, 100]),
            sys_fan1: case(),
            sys_fan2: case(),
            sys_fan4: case(),
        }
    }
}

impl Profiles {
    fn lines(&self) -> [&[Point]; 4] {
        [
            &self.cpu_fan,
            &self.sys_fan1,
            &self.sys_fan2,
            &self.sys_fan4,
        ]
    }

    fn valid(&self) -> bool {
        self.lines().iter().zip(self.minimum).all(|(line, min)| {
            (1..=100).contains(&min)
                && (2..=12).contains(&line.len())
                && line
                    .iter()
                    .all(|p| (20..=100).contains(&p.temp) && (1..=100).contains(&p.duty))
                && line.windows(2).all(|w| w[0].temp < w[1].temp)
        })
    }

    pub(super) fn approved(bytes: &[u8]) -> io::Result<Self> {
        let p: Self = serde_json::from_slice(bytes)?;
        if !p.valid()
            || p.lines()
                .iter()
                .any(|line| line.windows(2).any(|w| w[0].duty > w[1].duty))
        {
            return Err(io::Error::other(
                "请先保存四路有效的自动曲线。升温时节点占空比不能下降。",
            ));
        }
        Ok(p)
    }

    fn encode(&self) -> String {
        self.lines()
            .iter()
            .zip(self.minimum)
            .zip(self.source)
            .map(|((points, min), source)| {
                let nodes = points
                    .iter()
                    .map(|p| format!("{}:{}", p.temp, p.duty))
                    .collect::<Vec<_>>()
                    .join(",");
                format!("{}@{min}/{nodes}", source.token())
            })
            .collect::<Vec<_>>()
            .join(" ")
    }

    fn parse(s: &str) -> Option<Self> {
        let mut fields = s.split(' ');
        let mut minimum = [0; 4];
        let mut source = default_sources();
        let mut line = |i: usize| {
            let (src, min, points) = parse_curve(fields.next()?)?;
            source[i] = src;
            minimum[i] = min;
            Some(points)
        };
        let profiles = Self {
            cpu_fan: line(0)?,
            sys_fan1: line(1)?,
            sys_fan2: line(2)?,
            sys_fan4: line(3)?,
            minimum,
            source,
        };
        (fields.next().is_none() && profiles.valid() && profiles.encode() == s).then_some(profiles)
    }

    fn load_or_import(file: &Path) -> io::Result<Self> {
        // Use v4 as a read-only seed only if the new file does not exist.
        // A corrupt v5 never silently reverts to older control data.
        match fs::symlink_metadata(file) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                Self::read_profile(&file.with_file_name("manual-curves.json"), true)
            }
            Err(e) => Err(e),
            Ok(_) => Self::read_profile(file, false),
        }
    }

    fn read_profile(file: &Path, legacy: bool) -> io::Result<Self> {
        match fs::symlink_metadata(file) {
            Err(e) if legacy && e.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Ok(m)
                if m.is_file()
                    && m.file_attributes()
                        & windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT
                        == 0
                    && m.len() <= 16384 => {}
            _ => return Err(io::Error::other("风扇曲线文件无法读取")),
        }
        let bytes = fs::read(file)?;
        let value: Self = if legacy {
            let mut raw: serde_json::Value = serde_json::from_slice(&bytes)?;
            let fields = raw
                .as_object_mut()
                .ok_or_else(|| io::Error::other("旧曲线格式无效"))?;
            if fields
                .insert(
                    "source".to_owned(),
                    serde_json::to_value(default_sources())?,
                )
                .is_some()
            {
                return Err(io::Error::other("旧曲线格式不匹配"));
            }
            serde_json::from_value(raw)?
        } else {
            // A partially written v5 must never choose a different sensor.
            serde_json::from_slice(&bytes)?
        };
        if !value.valid() {
            return Err(io::Error::other("风扇曲线节点无效"));
        }
        Ok(value)
    }

    fn save(&self, path: &Path) -> io::Result<()> {
        if !self.valid() {
            return Err(io::Error::other("无效的风扇曲线"));
        }
        let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
        fs::create_dir_all(
            path.parent()
                .ok_or_else(|| io::Error::other("配置目录不存在"))?,
        )?;
        let mut f = fs::File::create_new(&tmp)?;
        let result = f
            .write_all(&serde_json::to_vec_pretty(self)?)
            .and_then(|()| f.sync_all());
        drop(f);
        let result = result.and_then(|()| fs::rename(&tmp, path));
        if result.is_err() {
            // Only remove a scratch file we successfully created ourselves.
            let _ = fs::remove_file(tmp);
        }
        result
    }
}

pub(super) fn run(
    mut cmd: Command,
    demo: bool,
    monitor: &super::FanMonitor,
    approved: Option<Profiles>,
) -> io::Result<()> {
    let path = if demo {
        None
    } else {
        Some(Settings::path()?.with_file_name("fan-control.json"))
    };
    let direct = approved.is_some();
    let loaded = match approved {
        Some(plans) => Ok(plans),
        None => path
            .as_deref()
            .map_or_else(|| Ok(Profiles::default()), Profiles::load_or_import),
    };
    let valid = loaded.is_ok();
    let profiles = loaded.unwrap_or_default();
    let mut child = cmd.spawn()?;
    let _attached = monitor.attach(child.id());
    let result = (|| -> io::Result<()> {
        let mut tx = child.stdin.take().expect("manual input");
        let reader = BufReader::new(child.stdout.take().expect("manual output"));
        let mut control = if direct {
            Controller::for_login(profiles.encode())
        } else {
            Controller::default()
        };
        let mut nvml = Nvml::default();
        writeln!(
            tx,
            "manual2 {} {} {}",
            if demo { "demo" } else { "real" },
            if direct {
                "login"
            } else if valid {
                "ok"
            } else {
                "invalid"
            },
            profiles.encode()
        )?;
        for line in reader.lines() {
            let line = line?;
            let reply = if line.len() > 512 || !line.is_ascii() {
                "error".into()
            } else if let Some(s) = line.strip_prefix("save ") {
                match (control.idle(), valid, Profiles::parse(s), path.as_deref()) {
                    (true, true, Some(p), Some(dest)) if p.save(dest).is_ok() => "saved",
                    (true, true, Some(_), None) => "temporary",
                    _ => "error",
                }
                .to_owned()
            } else {
                control
                    .handle(&line, demo, || nvml.temperature_tenths())
                    .unwrap_or_else(|e| format!("error {e}"))
            };
            writeln!(tx, "{reply}")?;
            monitor.update(if reply.starts_with("outputs ") {
                control.frame
            } else {
                None
            });
        }
        Ok(())
    })();
    // EOF or a bad exchange will also tell the board worker to release.
    let status = child.wait()?;
    if !status.success() || result.is_err() {
        return Err(io::Error::other(if demo {
            "多路调速模拟已中断。"
        } else {
            "多路调速窗口异常退出，请核对各路转速和原模式。"
        }));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coordinates_round_trip_without_control_state() {
        let mut p = Profiles::default();
        p.sys_fan4[2].duty = 81;
        p.source[2] = Source::Gpu;
        p.minimum = [33, 25, 21, 55];
        p.sys_fan2.remove(2);
        let s = p.encode();
        assert_eq!(Profiles::parse(&s), Some(p));
        for bad in [
            s.replacen("gpu@", "avg@", 1),
            s.replacen("25:60", "25:0", 1),
            s.replacen("25:40", "25:101", 1),
            s.replacen("33/", "0/", 1),
            s.replacen("33/", "101/", 1),
            s.replacen("gpu@", "avg@", 1),
            s.replacen("25:60", "40:61", 1),
            format!("{s} 20:40"),
            format!("{s} "),
            String::new(),
        ] {
            assert_eq!(Profiles::parse(&bad), None);
        }
        let value = serde_json::to_value(Profiles::default()).unwrap();
        assert_eq!(value.as_object().unwrap().len(), 6);
        assert_eq!(
            value["source"],
            serde_json::json!(["cpu", "max", "max", "max"])
        );
        for key in ["cpu_fan", "sys_fan1", "sys_fan2", "sys_fan4"] {
            assert!(value[key].is_array());
        }
    }

    #[test]
    fn saving_writes_points_sources_limits_and_never_overwrites_v4() {
        let dir = std::env::temp_dir().join(format!(
            "ch270-test-manual-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("manual-curves.json");
        let mut p = Profiles::load_or_import(&dir.join("fan-control.json")).unwrap();
        p.save(&path).unwrap();
        p.minimum = [1, 26, 37, 100];
        p.sys_fan1[2].duty = 22;
        p.save(&path).unwrap();
        assert_eq!(Profiles::read_profile(&path, false).unwrap(), p);
        let mut old = serde_json::to_value(&p).unwrap();
        old.as_object_mut().unwrap().remove("source");
        let legacy = serde_json::to_vec_pretty(&old).unwrap();
        fs::write(&path, &legacy).unwrap();
        let v5 = dir.join("fan-control.json");
        assert_eq!(Profiles::load_or_import(&v5).unwrap(), p);
        assert!(!v5.exists());
        p.source[1] = Source::Gpu;
        p.save(&v5).unwrap();
        assert_eq!(Profiles::load_or_import(&v5).unwrap(), p);
        assert_eq!(fs::read(&path).unwrap(), legacy);
        fs::write(&v5, &legacy).unwrap();
        assert!(Profiles::load_or_import(&v5).is_err());
        fs::write(&v5, b"{bad").unwrap();
        assert!(Profiles::load_or_import(&v5).is_err());
        fs::remove_file(&v5).unwrap();
        let saved = fs::read(&path).unwrap();
        p.minimum[2] = 0;
        assert!(p.save(&path).is_err());
        assert_eq!(fs::read(&path).unwrap(), saved);
        fs::write(&path, b"{invalid").unwrap();
        assert!(Profiles::read_profile(&path, false).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"{invalid");
        fs::remove_file(path).unwrap();
        fs::remove_dir(dir).unwrap();
    }

    impl Controller {
        fn reply(&mut self, line: &str) -> Option<String> {
            self.handle(line, false, || panic!("fixed mode must not read GPU"))
                .ok()
        }
    }

    #[test]
    fn changing_a_user_minimum_or_goal_requires_manual_apply() {
        let mut f = Controller::default();
        f.reply("start 490 420 -1 27:50 25:43 - -").unwrap();
        for bad in [
            "next 490 420 -1 27:50 25:50 - -",
            "next 490 420 -1 27:50 24:43 - -",
            "apply 490 420 -1 27:50 0:50 - -",
            "apply 490 420 -1 27:50 84:43 - -",
            "apply 490 420 -1 27:50 25:43 - 21:50",
            "apply 490 420 -1 - 25:43 - -",
        ] {
            assert!(f.reply(bad).is_none(), "{bad}");
        }
        for _ in 0..20 {
            f.reply("next 490 420 -1 27:50 25:43 - -").unwrap();
        }
        assert_eq!(f.outputs(), [50, 43, 0, 0]);
        assert_eq!(
            f.reply("apply 490 420 -1 27:50 84:84 - -").unwrap(),
            "outputs -1 50:50 84:84 - -"
        );
        assert!(f.reply("next 490 420 -1 27:50 25:43 - -").is_none());
        assert_eq!(
            f.reply("apply 490 420 -1 27:50 1:1 - -").unwrap(),
            "outputs -1 50:50 1:79 - -"
        );
    }

    #[test]
    fn per_lane_targets_are_independent_and_cannot_rearm_or_change_mask() {
        let mut f = Controller::default();
        for line in [
            "start 480 420 -1 - - - -",
            "start 480 420 -1 0:50 - - -",
            "start 480 420 -1 - 40:60 - - 40:61",
            "next 480 420 -1 - 40:60 - -",
            "start 480 420 -1 60:75 40:39 - -",
            "start 0 420 -1 60:75 - - -",
        ] {
            assert!(f.reply(line).is_none(), "{line}");
        }
        assert_eq!(
            f.reply("start 490 420 -1 60:75 40:50 - 67:70").unwrap(),
            "outputs -1 75:100 50:100 - 70:100"
        );
        for bad in [
            "start 490 420 -1 60:75 40:50 - 67:70",
            "next 490 420 -1 - 40:50 - 67:70",
            "next 490 420 -1 60:75 40:50 - 66:70",
            "next 490 420 -1 60:75 40:50 40:51 67:70",
        ] {
            assert!(f.reply(bad).is_none());
        }
        for _ in 0..18 {
            f.reply("next 730 420 -1 60:75 40:50 - 67:70").unwrap();
        }
        assert_eq!(
            f.reply("apply 520 420 -1 60:75 40:88 - 67:70").unwrap(),
            "outputs -1 75:75 88:88 - 70:70"
        );
        assert_eq!(
            f.reply("next 750 420 -1 60:75 40:88 - 67:70").unwrap(),
            "outputs -1 75:100 88:88 - 70:70"
        );
        assert_eq!(
            f.reply("next 800 420 -1 60:75 40:88 - 67:70").unwrap(),
            "outputs -1 75:100 88:100 - 70:100"
        );
        assert_eq!(
            f.reply("next 520 420 -1 60:75 40:88 - 67:70").unwrap(),
            "outputs -1 75:95 88:95 - 70:95"
        );
        assert_eq!(
            f.reply("next 520 600 -1 60:75 40:88 - 67:70").unwrap(),
            "outputs -1 75:100 88:100 - 70:100"
        );
        assert_eq!(f.reply("end").unwrap(), "idle");
        assert!(f.reply("next 520 420 -1 60:75 40:88 - 67:70").is_none());
    }

    #[test]
    fn every_nonempty_selection_respects_floor_step_and_target() {
        for mask in 1..16 {
            let mut f = Controller::default();
            let mut last = [100; 4];
            for tick in 0..80 {
                let mut request = String::from(if tick == 0 {
                    "start 500 420 -1"
                } else if tick == 38 || tick == 39 {
                    "apply 500 420 -1"
                } else {
                    "next 500 420 -1"
                });
                let mut answer = String::from("outputs -1");
                for i in 0..4 {
                    if mask & (1 << i) == 0 {
                        request.push_str(" -");
                        answer.push_str(" -");
                    } else {
                        let floor = [1, 25, 80, 100][i];
                        let target = if tick == 38 { 100 } else { floor };
                        request.push_str(&format!(" {floor}:{target}"));
                        last[i] = if tick == 0 {
                            100u8
                        } else {
                            target.max(last[i].saturating_sub(5))
                        };
                        answer.push_str(&format!(" {target}:{}", last[i]));
                    }
                }
                assert_eq!(f.reply(&request).as_deref(), Some(answer.as_str()));
            }
        }
    }
}
