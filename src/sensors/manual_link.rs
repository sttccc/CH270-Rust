//! The four positions are fixed on both sides of this private pipe:
//! CPU_FAN, SYS_FAN1, SYS_FAN2, SYS_FAN4. Neither the pump nor the vacant
//! connector has a slot. The parent cannot select or open a physical output.
#[cfg(test)]
use super::fan_regulator::{Controller, parse_curve};
use super::{FanResponse, fan_regulator::Source};
use crate::{curves::Point, model::Settings};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, Write},
    os::windows::fs::MetadataExt,
    path::Path,
};

fn default_sources() -> [Source; 4] {
    [Source::Cpu, Source::Max, Source::Max, Source::Max]
}

fn default_responses() -> [FanResponse; 4] {
    let [_, _, balanced, quiet] = FanResponse::PRESETS;
    [balanced, quiet, quiet, quiet]
}

/// Curve settings only, never consent, sample history or active targets.
#[derive(Clone, Serialize, Deserialize, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Profiles {
    pub source: [Source; 4],
    pub minimum: [u8; 4],
    #[serde(default = "default_responses")]
    pub response: [FanResponse; 4],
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
            response: default_responses(),
            cpu_fan: line([60, 65, 75, 90, 100]),
            sys_fan1: case(),
            sys_fan2: case(),
            sys_fan4: case(),
        }
    }
}

impl Profiles {
    /// CPU_FAN, SYS_FAN1, SYS_FAN2, SYS_FAN4 in helper order.
    pub fn lines(&self) -> [&[Point]; 4] {
        [
            &self.cpu_fan,
            &self.sys_fan1,
            &self.sys_fan2,
            &self.sys_fan4,
        ]
    }

    pub fn line_mut(&mut self, slot: usize) -> &mut Vec<Point> {
        match slot {
            0 => &mut self.cpu_fan,
            1 => &mut self.sys_fan1,
            2 => &mut self.sys_fan2,
            3 => &mut self.sys_fan4,
            _ => panic!("unknown control slot {slot}"),
        }
    }

    /// Import legacy drafts for editing. Starting control always performs
    /// the stricter monotonicity check, even when the user asks for a fixed output.
    pub fn load() -> io::Result<Self> {
        Self::load_or_import(&Settings::path()?.with_file_name("fan-control.json"))
    }

    pub fn save_current(&self) -> io::Result<()> {
        self.validate()?;
        self.save(&Settings::path()?.with_file_name("fan-control.json"))
    }

    fn valid(&self) -> bool {
        self.response.into_iter().all(FanResponse::valid)
            && self.lines().iter().zip(self.minimum).all(|(line, min)| {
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
        p.validate()?;
        Ok(p)
    }

    pub fn validate(&self) -> io::Result<()> {
        if !self.valid()
            || self
                .lines()
                .iter()
                .any(|line| line.windows(2).any(|w| w[0].duty > w[1].duty))
        {
            return Err(io::Error::other(
                "请核对四路响应参数和自动曲线。升温时节点占空比不能下降。",
            ));
        }
        Ok(())
    }

    pub(super) fn encode(&self) -> String {
        self.lines()
            .iter()
            .zip(self.minimum)
            .zip(self.source)
            .zip(self.response)
            .map(|(((points, min), source), response)| {
                let nodes = points
                    .iter()
                    .map(|p| format!("{}:{}", p.temp, p.duty))
                    .collect::<Vec<_>>()
                    .join(",");
                format!("{}@{min}~{}/{nodes}", source.token(), response.token())
            })
            .collect::<Vec<_>>()
            .join(" ")
    }

    #[cfg(test)]
    fn parse(s: &str) -> Option<Self> {
        let mut fields = s.split(' ');
        let mut minimum = [0; 4];
        let mut source = default_sources();
        let mut response = default_responses();
        let mut line = |i: usize| {
            let (src, min, state, points) = parse_curve(fields.next()?)?;
            source[i] = src;
            minimum[i] = min;
            response[i] = state?;
            Some(points)
        };
        let profiles = Self {
            cpu_fan: line(0)?,
            sys_fan1: line(1)?,
            sys_fan2: line(2)?,
            sys_fan4: line(3)?,
            minimum,
            source,
            response,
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
            return Err(io::Error::other("风扇曲线节点或响应参数无效"));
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_absent_legacy_settings_inherit_balanced_cpu_and_quiet_case() {
        let mut profiles = Profiles::default();
        profiles.minimum[2] = 19;
        profiles.source[1] = Source::Gpu;
        let mut data = serde_json::to_value(&profiles).unwrap();
        data.as_object_mut().unwrap().remove("response");
        let read = |v: &serde_json::Value| Profiles::approved(&serde_json::to_vec(v).unwrap());
        let loaded = read(&data).unwrap();
        assert_eq!(loaded, profiles);
        let [_, _, balanced, quiet] = FanResponse::PRESETS;
        assert_eq!(loaded.response, [balanced, quiet, quiet, quiet]);
        for invalid in [
            serde_json::Value::Null,
            serde_json::to_value([balanced; 3]).unwrap(),
        ] {
            data["response"] = invalid;
            assert!(read(&data).is_err());
        }
        profiles.response[1] = FanResponse {
            window: 3,
            rise: 5,
            fall: 10,
            up: 100,
            down: 100,
            band: 5,
        };
        let mut saved = serde_json::to_value(&profiles).unwrap();
        assert_eq!(read(&saved).unwrap(), profiles);
        assert_eq!(Profiles::parse(&profiles.encode()), Some(profiles));
        saved["response"][1]["unexpected"] = serde_json::json!(1);
        assert!(read(&saved).is_err());
        saved["response"][1]
            .as_object_mut()
            .unwrap()
            .remove("unexpected");
        saved["response"][1].as_object_mut().unwrap().remove("rise");
        assert!(read(&saved).is_err());
    }

    #[test]
    fn response_limits_are_checked_in_both_files_and_protocol() {
        let mut data = serde_json::to_value(Profiles::default()).unwrap();
        let baseline = data["response"][0].clone();
        for (field, value, token) in [
            ("window", 2, "2:2:5:8:4:2"),
            ("window", 9, "9:2:5:8:4:2"),
            ("rise", 6, "5:6:5:8:4:2"),
            ("fall", 0, "5:2:0:8:4:2"),
            ("fall", 11, "5:2:11:8:4:2"),
            ("up", 0, "5:2:5:0:4:2"),
            ("up", 101, "5:2:5:101:4:2"),
            ("down", 0, "5:2:5:8:0:2"),
            ("down", 101, "5:2:5:8:101:2"),
            ("band", 6, "5:2:5:8:4:6"),
        ] {
            data["response"][0] = baseline.clone();
            data["response"][0][field] = serde_json::json!(value);
            assert!(Profiles::approved(&serde_json::to_vec(&data).unwrap()).is_err());
            assert!(parse_curve(&format!("cpu@20~{token}/20:1,90:80")).is_none());
        }
        for token in [
            "",
            "3:1",
            "3:1:3:15:5:1:",
            "3:1:3:15:05:1",
            "+3:1:3:15:5:1",
            "3:1:3:15:5:1~",
        ] {
            assert!(parse_curve(&format!("cpu@20~{token}/20:1,90:80")).is_none());
        }
    }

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
            s.replacen("33~", "0~", 1),
            s.replacen("33~", "101~", 1),
            s.replacen("33~", "33~~", 1),
            s.replacen("25:60", "40:61", 1),
            format!("{s} 20:40"),
            format!("{s} "),
            String::new(),
        ] {
            assert_eq!(Profiles::parse(&bad), None);
        }
        let value = serde_json::to_value(Profiles::default()).unwrap();
        assert_eq!(value.as_object().unwrap().len(), 7);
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
        old.as_object_mut().unwrap().remove("response");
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
            "outputs -1 75:75 88:88 - 70:70"
        );
        assert_eq!(
            f.reply("next 800 420 -1 60:75 40:88 - 67:70").unwrap(),
            "outputs -1 75:75 88:88 - 70:70"
        );
        assert_eq!(
            f.reply("next 520 420 -1 60:75 40:88 - 67:70").unwrap(),
            "outputs -1 75:75 88:88 - 70:70"
        );
        assert_eq!(
            f.reply("next 520 600 -1 60:75 40:88 - 67:70").unwrap(),
            "outputs -1 75:75 88:88 - 70:70"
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
