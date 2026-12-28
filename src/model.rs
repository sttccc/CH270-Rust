use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, env, fs, io, path::PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum Mode {
    Cpu,
    Gpu,
    Psu,
}

impl Mode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Cpu => "CPU",
            Self::Gpu => "GPU",
            Self::Psu => "PSU",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Unit {
    C,
    F,
}

impl Unit {
    pub fn label(self) -> &'static str {
        match self {
            Self::C => "°C",
            Self::F => "°F",
        }
    }
    pub fn convert(self, c: f32) -> f32 {
        match self {
            Self::C => c,
            Self::F => c * 1.8 + 32.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CpuField {
    Fan,
    Clock,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PsuField {
    Fan,
    Power,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    #[default]
    Auto,
    PawnIo,
    Hwinfo,
    DeepCool,
}

impl Source {
    pub const ALL: [Self; 4] = [Self::Auto, Self::PawnIo, Self::Hwinfo, Self::DeepCool];
    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "自动",
            Self::PawnIo => "PawnIO",
            Self::Hwinfo => "HWiNFO",
            Self::DeepCool => "DeepCool",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub enabled: bool,
    pub mode: Mode,
    pub unit: Unit,
    pub cpu_field: CpuField,
    pub psu_field: PsuField,
    pub fan: String,
    pub source: Source,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            enabled: true,
            mode: Mode::Cpu,
            unit: Unit::C,
            cpu_field: CpuField::Fan,
            psu_field: PsuField::Fan,
            fan: "CPU".into(),
            source: Source::Auto,
        }
    }
}

impl Settings {
    pub fn path() -> io::Result<PathBuf> {
        let dir = env::var_os("APPDATA").ok_or_else(|| io::Error::other("缺少 APPDATA"))?;
        Ok(PathBuf::from(dir).join("CH270-Rust").join("settings.json"))
    }
    fn decode(bytes: &[u8]) -> io::Result<Self> {
        // Serde ignores v0.1's obsolete interval. An empty fan in that
        // version meant the user had explicitly selected frequency only.
        let mut s: Self = serde_json::from_slice(bytes)?;
        if s.fan.chars().count() > 100 || s.fan.chars().any(char::is_control) {
            return Err(io::Error::other("配置中的风扇名称无效"));
        }
        if s.fan.is_empty() {
            s.cpu_field = CpuField::Clock;
            s.fan = "CPU".into();
        }
        Ok(s)
    }
    pub fn load() -> io::Result<Self> {
        match fs::read(Self::path()?) {
            Ok(bytes) => Self::decode(&bytes),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e),
        }
    }
    pub fn save(&self) -> io::Result<()> {
        let path = Self::path()?;
        let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
        fs::create_dir_all(path.parent().unwrap())?;
        // The GUI can now be elevated at logon. Never truncate a pre-existing
        // file or follow a link in the user's settings directory.
        let data = serde_json::to_vec_pretty(self)?;
        let mut file = fs::File::create_new(&tmp)?;
        std::io::Write::write_all(&mut file, &data)?;
        drop(file);
        fs::rename(tmp, path)
    }

    /// The selected field is independent of sensor values and time.
    pub fn page(&self) -> Page {
        match self.mode {
            Mode::Cpu => match self.cpu_field {
                CpuField::Fan => Page::CpuFan,
                CpuField::Clock => Page::CpuClock,
            },
            Mode::Gpu => Page::Gpu,
            Mode::Psu => match self.psu_field {
                PsuField::Fan => Page::PsuFan,
                PsuField::Power => Page::PsuPower,
            },
        }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Metrics {
    pub temp_c: f32,
    pub watts: u16,
    pub usage: u8,
    pub mhz: u16,
}

/// Validate all three providers before casting floats to the HID fields.
/// The base has only four digits for either MHz or RPM. A stopped fan is
/// valid, but a disconnected header reporting 0xffff is not a speed.
pub(crate) fn four_digits(value: f64) -> Option<u16> {
    (0.0..10_000.0).contains(&value).then_some(value as u16)
}

impl Metrics {
    pub(crate) fn from_sensor(
        cpu: bool,
        temp: f64,
        watts: f64,
        usage: f64,
        clock: Option<f64>,
    ) -> Option<Self> {
        // A counter reset can yield thousands of watts. Some inaccessible
        // drivers return zero for every CPU counter. Preserve real idle GPUs.
        if !(-50.0..=150.0).contains(&temp)
            || !(0.0..=1500.0).contains(&watts)
            || !usage.is_finite()
            || usage < 0.0
            || (cpu && (temp == 0.0 || watts == 0.0))
            || (temp == 0.0 && watts == 0.0)
        {
            return None;
        }
        let mhz = clock.and_then(four_digits);
        // The CPU RPM page works independently of clock availability.
        Some(Self {
            temp_c: temp as f32,
            watts: watts as u16,
            usage: usage.min(100.0) as u8,
            mhz: if cpu { mhz.unwrap_or_default() } else { mhz? },
        })
    }
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Snapshot {
    pub cpu: Option<Metrics>,
    pub gpu: Option<Metrics>,
    pub fans: BTreeMap<String, u16>,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
#[repr(u8)]
pub enum Page {
    Off = 0,
    CpuClock = 2,
    CpuFan = 3,
    Gpu = 4,
    PsuFan = 5,
    PsuPower = 6,
}

impl Page {
    pub fn select(s: &Settings, snap: &Snapshot) -> Self {
        if !s.enabled
            || (s.mode == Mode::Cpu && snap.cpu.is_none())
            || (s.page() == Page::CpuClock && snap.cpu.is_some_and(|m| m.mhz == 0))
            || (s.mode == Mode::Gpu && snap.gpu.is_none())
        {
            return Self::Off;
        }
        s.page()
    }

    pub fn last_unit(self) -> &'static str {
        match self {
            Self::CpuFan | Self::PsuFan => "RPM",
            Self::PsuPower => "W",
            _ => "MHz",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fixed_field_survives_sensor_changes_and_mode_switches() {
        let mut s = Settings::default();
        let mut snap = Snapshot::default();
        assert_eq!(Page::select(&s, &snap), Page::Off);
        snap.cpu = Some(Metrics {
            mhz: 5030,
            ..Metrics::default()
        });
        assert_eq!(Page::select(&s, &snap), Page::CpuFan);
        for rpm in [0, 1105, 1152] {
            snap.fans.insert("CPU".into(), rpm);
            assert_eq!(Page::select(&s, &snap), Page::CpuFan);
        }
        s.mode = Mode::Gpu;
        assert_eq!(Page::select(&s, &snap), Page::Off);
        snap.gpu = Some(Metrics::default());
        assert_eq!(Page::select(&s, &snap), Page::Gpu);
        s.mode = Mode::Psu;
        assert_eq!(Page::select(&s, &snap), Page::PsuFan);
        s.psu_field = PsuField::Power;
        assert_eq!(Page::select(&s, &snap), Page::PsuPower);
        s.mode = Mode::Cpu;
        assert_eq!(Page::select(&s, &snap), Page::CpuFan);
        s.cpu_field = CpuField::Clock;
        assert_eq!(Page::select(&s, &snap), Page::CpuClock);
        s.enabled = false;
        assert_eq!(Page::select(&s, &snap), Page::Off);
    }

    #[test]
    fn loads_old_config_without_reintroducing_a_timer() {
        let s = Settings::decode(
            br#"{"enabled":true,"mode":"CPU","unit":"C","interval":3,"fan":"CPU"}"#,
        )
        .unwrap();
        assert_eq!(s.page(), Page::CpuFan);
        assert_eq!(s.source, Source::Auto);
        assert!(!serde_json::to_string(&s).unwrap().contains("interval"));
        let no_fan = Settings::decode(br#"{"interval":7,"fan":""}"#).unwrap();
        assert_eq!(no_fan.page(), Page::CpuClock);
    }

    #[test]
    fn config_round_trip_and_reject_invalid() {
        let s = Settings {
            fan: "System 2".into(),
            unit: Unit::F,
            cpu_field: CpuField::Clock,
            psu_field: PsuField::Power,
            source: Source::Hwinfo,
            ..Default::default()
        };
        assert_eq!(
            Settings::decode(&serde_json::to_vec(&s).unwrap()).unwrap(),
            s
        );
        assert!(Settings::decode(br#"{"cpu_field":"Auto"}"#).is_err());
        assert!(Settings::decode(br#"{"mode":"USB"}"#).is_err());
    }
}
