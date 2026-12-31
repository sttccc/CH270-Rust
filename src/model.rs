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
    /// All on-screen readouts follow the base's integer display convention.
    pub fn display(self, c: f32) -> u16 {
        self.convert(c).max(0.) as u16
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

/// Preference for the 3D viewport only. Older settings use the balanced preset.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Quality {
    Eco,
    #[default]
    Balanced,
    High,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    #[default]
    Auto,
    PawnIo,
    Hwinfo,
    DeepCool,
    Nvml,
}

impl Source {
    pub const ALL: [Self; 4] = [Self::Auto, Self::PawnIo, Self::Hwinfo, Self::DeepCool];
    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "自动",
            Self::PawnIo => "PawnIO",
            Self::Hwinfo => "HWiNFO",
            Self::DeepCool => "DeepCool",
            Self::Nvml => "NVML",
        }
    }
}

mod sensors;
pub use sensors::{GroupStatus, Hardware, Kind, Point, SensorConfig, Target};
mod fans;
pub use fans::{FanLayout, FanSlot, FanSpec, SideSize};
mod names;
pub use names::{HardwareNames, NameKey};

/// Presentation only. Physical header numbers have no inherent spatial meaning.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Dynamics {
    pub spin: bool,
    pub thermal: bool,
    /// Show airflow in the whole-case view, independently of fan animation.
    pub airflow: bool,
    /// Top left/right, side upper/lower, bottom. A splitter may feed multiple rotors.
    pub headers: [Option<String>; 5],
    /// Keep the five-element array readable by older releases too.
    pub middle_header: Option<String>,
    pub fans: FanLayout,
    /// Physical M2_1..4 positions chosen by the owner. Never use an OS disk index.
    pub slots: Box<[Option<DiskKey>; 4]>,
}

impl Default for Dynamics {
    fn default() -> Self {
        Self {
            spin: true,
            thermal: true,
            airflow: false,
            headers: Default::default(),
            middle_header: None,
            fans: FanLayout::default(),
            slots: Default::default(),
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
    pub sensors: SensorConfig,
    pub quality: Quality,
    pub dynamics: Dynamics,
    /// Shared editor profile. A confirmed curve session snapshots it separately.
    pub curves: crate::curves::Curves,
    #[serde(skip_serializing_if = "HardwareNames::is_empty")]
    pub names: HardwareNames,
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
            sensors: SensorConfig::default(),
            quality: Quality::default(),
            dynamics: Dynamics::default(),
            curves: Default::default(),
            names: HardwareNames::default(),
        }
    }
}

impl Settings {
    pub fn path() -> io::Result<PathBuf> {
        let dir = env::var_os("APPDATA").ok_or_else(|| io::Error::other("缺少 APPDATA"))?;
        Ok(PathBuf::from(dir).join("CH270-Rust").join("settings.json"))
    }
    pub(crate) fn decode(bytes: &[u8]) -> io::Result<Self> {
        // Serde ignores v0.1's obsolete interval. An empty fan in that
        // version meant the user had explicitly selected frequency only.
        let mut s: Self = serde_json::from_slice(bytes)?;
        if !s.curves.valid() {
            return Err(io::Error::other("预演曲线的温度节点或百分比无效"));
        }
        if s.source == Source::Nvml || !s.sensors.valid() {
            return Err(io::Error::other("配置中的数据来源或测点设置无效"));
        }
        if !s.names.valid() {
            return Err(io::Error::other("配置中的硬件名称无效或重复"));
        }
        let invalid = |name: &str| name.chars().count() > 100 || name.chars().any(char::is_control);
        if invalid(&s.fan)
            || s.dynamics
                .headers
                .iter()
                .chain([&s.dynamics.middle_header])
                .flatten()
                .any(|name| name.trim().is_empty() || invalid(name))
        {
            return Err(io::Error::other("配置中的风扇名称无效"));
        }
        for (i, slot) in s.dynamics.slots.iter().enumerate() {
            if let Some(key) = slot
                && (!key.valid() || s.dynamics.slots[..i].contains(slot))
            {
                return Err(io::Error::other("配置中的硬盘绑定无效或重复"));
            }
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

/// Optional inspection data never participates in choosing a USB display page.
/// All temperatures are Celsius regardless of the user's display unit.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct CpuDetail {
    pub name: String,
    pub ccd_c: [Option<f32>; 2],
    /// A package, SoC or motherboard reading cannot stand in for the I/O die.
    pub iod_hotspot_c: Option<f32>,
    pub iod_average_c: Option<f32>,
    pub package_w: Option<f32>,
    pub cores: Vec<(u16, u16)>,
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct GpuDetail {
    pub name: String,
    /// Sensor order, independent of which headers actually report a value.
    pub rpm: [Option<u16>; 3],
    pub hotspot_c: Option<f32>,
    pub vram_c: Option<f32>,
    pub vram_mhz: Option<u32>,
    pub vram_load: Option<f32>,
    pub used_mib: Option<f32>,
    pub total_mib: Option<f32>,
    pub package_w: Option<f32>,
    pub controller_load: Option<f32>,
    pub video_load: Option<f32>,
    pub bus_load: Option<f32>,
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct BoardDetail {
    pub name: String,
    /// The motherboard monitor's own CPU channel, distinct from Tctl/Tdie.
    pub cpu_c: Option<f32>,
    pub system_c: Option<f32>,
    pub vrm_c: Option<f32>,
    pub chipset_c: Option<f32>,
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct MemoryDetail {
    pub clock_mhz: Option<u32>,
    pub used_gib: Option<f32>,
    pub available_gib: Option<f32>,
    pub load: Option<f32>,
    pub temps_c: Vec<f32>,
}

/// The collector sends a digest of a Windows device instance, never the raw
/// device path. HWiNFO has no such ID, so retain its exact unique group name.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DiskKey {
    pub name: String,
    pub instance: Option<String>,
}

impl DiskKey {
    pub fn label(&self) -> String {
        match self.instance.as_deref().and_then(|id| id.get(..6)) {
            Some(id) => format!("#{id}  {}", self.name),
            None => self.name.clone(),
        }
    }

    fn valid(&self) -> bool {
        !self.name.trim().is_empty()
            && self.name.chars().count() <= 128
            && !self.name.chars().any(char::is_control)
            && self
                .instance
                .as_ref()
                .is_none_or(|id| id.len() == 64 && id.bytes().all(|c| c.is_ascii_hexdigit()))
    }
}

impl Dynamics {
    pub fn header(&self, slot: FanSlot) -> Option<&String> {
        if slot == FanSlot::SideMiddle {
            self.middle_header.as_ref()
        } else {
            self.headers[slot as usize].as_ref()
        }
    }
    pub fn set_header(&mut self, slot: FanSlot, name: Option<String>) {
        if slot == FanSlot::SideMiddle {
            self.middle_header = name;
        } else {
            self.headers[slot as usize] = name;
        }
    }

    /// Bindings survive removal and side-size changes. Only fitted fans
    /// currently using a channel belong in its list of consumers.
    pub fn header_slots(&self, key: &str) -> impl Iterator<Item = FanSlot> {
        FanSlot::ORDER.into_iter().filter(move |&slot| {
            self.fans.installed(slot) && self.header(slot).is_some_and(|name| name == key)
        })
    }

    /// The CPU cooler keeps its own channel even when the base shows a GPU.
    pub fn header_shared(&self, slot: FanSlot, cpu: &str) -> bool {
        self.fans.installed(slot)
            && self
                .header(slot)
                .is_some_and(|key| key == cpu || self.header_slots(key).any(|other| other != slot))
    }

    pub fn slot_for(&self, key: &DiskKey) -> Option<usize> {
        self.slots
            .iter()
            .position(|placed| placed.as_ref() == Some(key))
    }

    /// The UI confirms any replacement before calling this. Moving a disk
    /// always releases its old position, including across the two faces.
    pub fn place_disk(&mut self, key: DiskKey, slot: Option<usize>) {
        if !key.valid() || slot.is_some_and(|i| i >= self.slots.len()) {
            return;
        }
        if let Some(i) = self.slot_for(&key) {
            self.slots[i] = None;
        }
        if let Some(i) = slot {
            self.slots[i] = Some(key);
        }
    }
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct DiskDetail {
    pub name: String,
    pub key: Option<DiskKey>,
    pub temp_c: Option<f32>,
    pub size_gb: Option<f32>,
    pub load: Option<f32>,
    pub read_mb_s: Option<f32>,
    pub write_mb_s: Option<f32>,
}

/// A board control exposed by LHM. Neither its label nor its position in
/// this list establishes a relationship to a tachometer or a physical fan.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct FanControlInfo {
    pub id: String,
    pub name: String,
    /// Reported control value, never an RPM estimate or a software target.
    pub percent: Option<f32>,
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Snapshot {
    pub points: Vec<Point>,
    pub groups: [GroupStatus; 6],
    pub cpu: Option<Metrics>,
    pub gpu: Option<Metrics>,
    /// Resolved once per routed sample. A missing temperature in a resolved
    /// pair is authoritative, including when an explicit binding went away.
    pub curve_inputs: Option<(Option<f32>, Option<f32>)>,
    pub fans: BTreeMap<String, u16>,
    pub controls: Vec<FanControlInfo>,
    pub cpu_detail: CpuDetail,
    pub gpu_detail: GpuDetail,
    pub board: BoardDetail,
    pub memory: MemoryDetail,
    pub disks: Vec<DiskDetail>,
}

impl Snapshot {
    /// CPU and GPU preview inputs in Celsius, independent of USB page readiness.
    /// Unrouted fixtures can still supply their ordinary complete metrics.
    pub fn curve_temperatures(&self) -> (Option<f32>, Option<f32>) {
        self.curve_inputs
            .unwrap_or_else(|| (self.cpu.map(|m| m.temp_c), self.gpu.map(|m| m.temp_c)))
    }

    pub fn disk_index(&self, key: &DiskKey) -> Option<usize> {
        let mut hits = self
            .disks
            .iter()
            .enumerate()
            .filter(|(_, d)| d.key.as_ref() == Some(key));
        let (index, _) = hits.next()?;
        (hits.next().is_none() && key.valid()).then_some(index)
    }

    pub fn disk_key(&self, index: usize) -> Option<&DiskKey> {
        let key = self.disks.get(index)?.key.as_ref()?;
        (self.disk_index(key) == Some(index)).then_some(key)
    }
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
    fn temperature_conversion_precedes_display_truncation() {
        assert_eq!(Unit::C.display(50.86), 50);
        assert_eq!(Unit::F.display(50.86), 123);
    }

    #[test]
    fn legacy_settings_load_without_a_curve_and_new_profiles_roundtrip() {
        let mut settings =
            Settings::decode(br#"{"fan":"System 2","dynamics":{"airflow":true}}"#).unwrap();
        assert_eq!(settings.curves, crate::curves::Curves::default());
        settings.curves.fixed = 73;
        settings.curves.mode = crate::curves::Mode::Fixed;
        let bytes = serde_json::to_vec(&settings).unwrap();
        assert_eq!(Settings::decode(&bytes).unwrap(), settings);
        assert!(Settings::decode(br#"{"curves":{"fixed":101}}"#).is_err());
        assert!(Settings::decode(br#"{"curves":{"gpu":[]}}"#).is_err());
    }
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
        assert_eq!(s.dynamics, Dynamics::default());
        assert!(!serde_json::to_string(&s).unwrap().contains("interval"));
        let no_fan = Settings::decode(br#"{"interval":7,"fan":""}"#).unwrap();
        assert_eq!(no_fan.page(), Page::CpuClock);
    }

    #[test]
    fn quality_round_trips_without_changing_the_display() {
        let mut s = Settings::decode(br#"{"mode":"GPU","source":"hwinfo"}"#).unwrap();
        assert_eq!(s.quality, Quality::Balanced);
        for (quality, name) in [
            (Quality::Eco, "eco"),
            (Quality::Balanced, "balanced"),
            (Quality::High, "high"),
        ] {
            s.quality = quality;
            assert_eq!(serde_json::to_value(&s).unwrap()["quality"], name);
            let back = Settings::decode(&serde_json::to_vec(&s).unwrap()).unwrap();
            assert_eq!(back, s);
            assert_eq!(back.page(), Page::Gpu);
            assert_eq!(back.source, Source::Hwinfo);
        }
        assert!(Settings::decode(br#"{"quality":"unknown"}"#).is_err());
    }

    #[test]
    fn home_airflow_defaults_off_and_round_trips_independently_of_spin() {
        assert!(!Settings::default().dynamics.airflow);
        for json in [
            br#"{}"#.as_slice(),
            br#"{"dynamics":{"spin":false,"thermal":false}}"#,
        ] {
            let mut s = Settings::decode(json).unwrap();
            assert!(!s.dynamics.airflow);
            for enabled in [true, false] {
                s.dynamics.airflow = enabled;
                let back = Settings::decode(&serde_json::to_vec(&s).unwrap()).unwrap();
                assert_eq!(back, s);
            }
        }
    }

    #[test]
    fn case_fans_are_opt_in_and_independent_of_the_display() {
        let mut s = Settings::decode(br#"{"fan":"CPU","enabled":true}"#).unwrap();
        assert!(s.dynamics.headers.iter().all(Option::is_none));
        s.dynamics.headers[0] = Some("System 4".into());
        s.dynamics.headers[1] = Some("System 4".into());
        s.dynamics.thermal = false;
        let back = Settings::decode(&serde_json::to_vec(&s).unwrap()).unwrap();
        assert_eq!(s, back);
        assert_eq!(back.fan, "CPU");
        assert_eq!(back.page(), Page::CpuFan);
        s.dynamics.headers[2] = Some("\n".into());
        assert!(Settings::decode(&serde_json::to_vec(&s).unwrap()).is_err());
    }

    #[test]
    fn shared_headers_follow_the_installed_layout_and_cpu_channel() {
        let mut d = Dynamics::default();
        let (mid, bottom) = (FanSlot::SideMiddle, FanSlot::Bottom);
        let key = "System 1";
        d.set_header(bottom, Some(key.into()));
        d.set_header(mid, Some(key.into()));
        assert!(!d.header_shared(bottom, "CPU"));
        assert!(d.header_shared(bottom, key));
        assert!(!d.header_shared(mid, key));
        d.fans.positions[mid as usize].installed = true;
        assert_eq!(d.header_slots(key).collect::<Vec<_>>(), [mid, bottom]);
        assert!(d.header_shared(bottom, "CPU"));
        assert!(d.header_shared(mid, "CPU"));
        d.fans.side = SideSize::Mm140;
        assert!(!d.header_shared(mid, key));
        assert!(!d.header_shared(bottom, "CPU"));
        assert_eq!(d.header_slots(key).collect::<Vec<_>>(), [bottom]);
        d.fans.side = SideSize::Mm120;
        assert!(d.header_shared(bottom, "CPU"));
        d.set_header(bottom, None);
        assert!(!d.header_shared(mid, "CPU"));
        assert!(!d.header_shared(bottom, key));
        assert_eq!(d.header_slots(key).collect::<Vec<_>>(), [mid]);
    }

    #[test]
    fn layouts_round_trip_without_reassigning_legacy_tachometers() {
        let mut s = Settings::decode(br#"{"dynamics":{"headers":["A","B","C","D","E"]}}"#).unwrap();
        let d = &mut s.dynamics;
        assert_eq!(d.fans.count(), 5);
        for (slot, expected) in FanSlot::ORDER.into_iter().zip([
            Some("A"),
            Some("B"),
            Some("C"),
            None,
            Some("D"),
            Some("E"),
        ]) {
            assert_eq!(d.header(slot).map(String::as_str), expected);
        }
        let mid = FanSlot::SideMiddle;
        d.set_header(mid, Some("System 4".into()));
        d.fans.positions[mid as usize] = FanSpec {
            installed: true,
            reverse_blade: false,
            flipped: true,
        };
        assert_eq!(d.fans.count(), 6);
        d.fans.side = SideSize::Mm140;
        assert!(!d.fans.installed(mid));
        assert_eq!(d.fans.count(), 5);
        let mut back = Settings::decode(&serde_json::to_vec(&s).unwrap()).unwrap();
        assert_eq!(back, s);
        back.dynamics.fans.side = SideSize::Mm120;
        assert!(back.dynamics.fans.installed(mid));
        assert!(back.dynamics.fans.positions[mid as usize].flipped);
        assert_eq!(back.dynamics.header(mid).unwrap(), "System 4");
        assert_eq!(back.dynamics.header(FanSlot::Bottom).unwrap(), "E");
        back.dynamics.set_header(mid, Some("\n".into()));
        assert!(Settings::decode(&serde_json::to_vec(&back).unwrap()).is_err());
    }

    #[test]
    fn disk_slots_are_explicit_unique_and_survive_reordering() {
        let mut s = Settings::decode(br#"{"dynamics":{"spin":false}}"#).unwrap();
        assert!(s.dynamics.slots.iter().all(Option::is_none));
        let a = DiskKey {
            name: "NVMe 1 TB".into(),
            instance: Some("a".repeat(64)),
        };
        let b = DiskKey {
            instance: Some("b".repeat(64)),
            ..a.clone()
        };
        let drive = |key: DiskKey| DiskDetail {
            name: key.name.clone(),
            key: Some(key),
            ..Default::default()
        };
        let mut live = Snapshot {
            disks: vec![drive(a.clone()), drive(b.clone())],
            ..Default::default()
        };
        assert_eq!(live.disk_key(0), Some(&a));
        s.dynamics.place_disk(a.clone(), Some(0));
        s.dynamics.place_disk(b.clone(), Some(3));
        let saved = Settings::decode(&serde_json::to_vec(&s).unwrap()).unwrap();
        assert_eq!(s, saved);
        live.disks.reverse();
        assert_eq!(live.disk_index(&a), Some(1));
        assert_eq!(s.dynamics.slot_for(live.disk_key(0).unwrap()), Some(3));
        s.dynamics.place_disk(a.clone(), Some(3));
        assert_eq!(s.dynamics.slot_for(&b), None);
        assert_eq!(s.dynamics.slots[0], None);
        s.dynamics.place_disk(a.clone(), Some(4));
        assert_eq!(s.dynamics.slot_for(&a), Some(3));
        s.dynamics.place_disk(a.clone(), None);
        assert!(s.dynamics.slots.iter().all(Option::is_none));
        let ambiguous = DiskKey {
            instance: None,
            ..a
        };
        live.disks = vec![
            drive(ambiguous.clone()),
            drive(ambiguous.clone()),
            DiskDetail::default(),
        ];
        assert!(live.disk_key(0).is_none() && live.disk_key(2).is_none());
        live.disks.remove(0);
        assert_eq!(live.disk_key(0), Some(&ambiguous));
        s.dynamics.slots[0] = Some(ambiguous.clone());
        s.dynamics.slots[2] = Some(ambiguous);
        assert!(Settings::decode(&serde_json::to_vec(&s).unwrap()).is_err());
        s.dynamics.slots[0].as_mut().unwrap().instance = Some("invalid".into());
        assert!(Settings::decode(&serde_json::to_vec(&s).unwrap()).is_err());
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
