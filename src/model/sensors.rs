use super::{BTreeMap, Deserialize, Serialize, Settings, Snapshot, Source, Unit, four_digits};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Hardware {
    Cpu,
    Gpu,
    Board,
    Memory,
    Storage,
    Fans,
}

impl Hardware {
    pub const ALL: [Self; 6] = [
        Self::Cpu,
        Self::Gpu,
        Self::Board,
        Self::Memory,
        Self::Storage,
        Self::Fans,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Cpu => "CPU",
            Self::Gpu => "GPU",
            Self::Board => "主板",
            Self::Memory => "内存",
            Self::Storage => "硬盘",
            Self::Fans => "风扇",
        }
    }
    pub fn supports(self, src: Source) -> bool {
        match src {
            Source::Nvml => self == Self::Gpu,
            Source::DeepCool => self != Self::Board,
            _ => true,
        }
    }
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct GroupStatus {
    pub source: Option<Source>,
    pub issue: Option<String>,
    pub note: Option<String>,
    /// Time of the last complete sample on this route, exposed only on failure.
    /// Successful samples do not change equality just because time has passed.
    pub last_success: Option<std::time::SystemTime>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Temperature,
    Power,
    Load,
    Clock,
    Fan,
    Voltage,
    Data,
    SmallData,
    Throughput,
    Health,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Point {
    pub hardware: Hardware,
    pub device: String,
    pub name: String,
    pub kind: Kind,
    pub value: f64,
    // An empty identifier marks an ambiguous point. It may be viewed but
    // should never be remembered by row number or by the last observed value.
    pub id: String,
}

impl Point {
    pub fn reading(&self, unit: Unit) -> String {
        let v = self.value;
        match self.kind {
            Kind::Temperature => format!("{:.1} {}", unit.convert(v as f32), unit.label()),
            Kind::Power => format!("{v:.1} W"),
            Kind::Health | Kind::Load => format!("{v:.1} %"),
            Kind::Clock => format!("{v:.0} MHz"),
            Kind::Fan => format!("{v:.0} RPM"),
            Kind::Voltage => format!("{v:.3} V"),
            Kind::Data => format!("{v:.2} GiB"),
            Kind::SmallData => format!("{v:.0} MiB"),
            Kind::Throughput => format!("{v:.1} MB/s"),
        }
    }
}

// Every override has a specific physical group, quantity and plausible range.
// E.g. a fan duty percentage cannot be assigned to an RPM field.
macro_rules! targets {
    ($($field:ident: $group:ident, $kind:ident, $name:literal;)*) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
        #[serde(rename_all = "snake_case")]
        pub enum Target { $($field,)* }
        impl Target {
            pub const ALL: &'static [Self] = &[$(Self::$field,)*];
            pub fn hardware(self) -> Hardware { match self {$( Self::$field => Hardware::$group,)*} }
            pub fn kind(self) -> Kind { match self {$( Self::$field => Kind::$kind,)*} }
            pub fn label(self) -> &'static str { match self {$( Self::$field => $name,)*} }
        }
    };
}

targets! {
    CpuTemp: Cpu, Temperature, "CPU 温度";
    CpuPower: Cpu, Power, "CPU 功耗";
    CpuLoad: Cpu, Load, "CPU 占用";
    CpuClock: Cpu, Clock, "CPU 频率";
    GpuTemp: Gpu, Temperature, "GPU 温度";
    GpuPower: Gpu, Power, "GPU 功耗";
    GpuLoad: Gpu, Load, "GPU 占用";
    GpuClock: Gpu, Clock, "GPU 频率";
    GpuHotspot: Gpu, Temperature, "显卡热点";
    VramTemp: Gpu, Temperature, "显存温度";
    GpuFan1: Gpu, Fan, "显卡风扇 1";
    GpuFan2: Gpu, Fan, "显卡风扇 2";
    GpuFan3: Gpu, Fan, "显卡风扇 3";
    BoardCpu: Board, Temperature, "主板 CPU";
    System: Board, Temperature, "系统温度";
    Vrm: Board, Temperature, "供电温度";
    Chipset: Board, Temperature, "芯片组温度";
    MemoryLoad: Memory, Load, "内存占用";
    MemoryClock: Memory, Clock, "内存频率";
}

impl Target {
    pub fn accepts(self, point: &Point) -> bool {
        if point.id.is_empty() || self.hardware() != point.hardware || self.kind() != point.kind {
            return false;
        }
        let v = point.value;
        match self.kind() {
            Kind::Power => (0.0..=1500.0).contains(&v) && (self != Self::CpuPower || v >= 1.),
            Kind::Temperature => (-50.0..=150.0).contains(&v) && (self != Self::CpuTemp || v != 0.),
            Kind::Clock => {
                (self == Self::MemoryClock && (1.0..=100_000.).contains(&v))
                    || (four_digits(v).is_some() && (self == Self::GpuClock || v >= 1.))
            }
            Kind::Fan => four_digits(v).is_some(),
            Kind::Load => (0.0..=100.0).contains(&v),
            _ => false,
        }
    }

    fn apply(self, snap: &mut Snapshot, value: f64) -> bool {
        let n = value as u16;
        let c = Some(value as f32);
        match self {
            Self::GpuHotspot => snap.gpu_detail.hotspot_c = c,
            Self::VramTemp => snap.gpu_detail.vram_c = c,
            Self::GpuFan1 => snap.gpu_detail.rpm[0] = Some(n),
            Self::GpuFan2 => snap.gpu_detail.rpm[1] = Some(n),
            Self::GpuFan3 => snap.gpu_detail.rpm[2] = Some(n),
            Self::BoardCpu => snap.board.cpu_c = c,
            Self::System => snap.board.system_c = c,
            Self::Vrm => snap.board.vrm_c = c,
            Self::Chipset => snap.board.chipset_c = c,
            Self::MemoryLoad => snap.memory.load = c,
            Self::MemoryClock => snap.memory.clock_mhz = Some(value as u32),
            _ => {
                let (metrics, watts) = if self.hardware() == Hardware::Cpu {
                    (&mut snap.cpu, &mut snap.cpu_detail.package_w)
                } else {
                    (&mut snap.gpu, &mut snap.gpu_detail.package_w)
                };
                // Do not manufacture a complete CPU/GPU display from partial data.
                let Some(m) = metrics else {
                    return false;
                };
                match self.kind() {
                    Kind::Temperature => m.temp_c = value as f32,
                    Kind::Power => {
                        m.watts = n;
                        *watts = c;
                    }
                    Kind::Load => m.usage = value as u8,
                    Kind::Clock => m.mhz = n,
                    _ => return false,
                }
            }
        }
        true
    }
}

#[derive(Default, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SensorConfig {
    pub routes: BTreeMap<Hardware, Source>,
    pub aliases: BTreeMap<String, String>,
    pub bindings: BTreeMap<Target, String>,
}

impl SensorConfig {
    pub(super) fn valid(&self) -> bool {
        let valid_id =
            |id: &str| !id.is_empty() && id.len() <= 128 && !id.chars().any(char::is_control);
        self.routes.iter().all(|(&h, &s)| h.supports(s))
            && self.aliases.iter().all(|(id, alias)| {
                valid_id(id)
                    && !alias.trim().is_empty()
                    && alias.chars().count() <= 30
                    && !alias.chars().any(char::is_control)
            })
            && self.bindings.values().all(|id| valid_id(id))
    }

    pub fn name<'a>(&'a self, p: &'a Point) -> &'a str {
        self.aliases.get(&p.id).map_or(&p.name, String::as_str)
    }

    pub(crate) fn apply(&self, snap: &mut Snapshot) {
        for (&target, id) in &self.bindings {
            let mut matches = snap.points.iter().filter(|p| &p.id == id);
            let value = matches
                .next()
                .filter(|p| target.accepts(p))
                .map(|p| p.value);
            if matches.next().is_none() && value.is_some_and(|v| target.apply(snap, v)) {
                continue;
            }
            let status = &mut snap.groups[target.hardware() as usize];
            status.note = Some(format!("{}的绑定不可用，已恢复自动匹配", target.label()));
        }
    }
}

impl Settings {
    pub fn display_group(&self) -> Hardware {
        if self.mode == super::Mode::Gpu {
            Hardware::Gpu
        } else {
            Hardware::Cpu
        }
    }
    pub fn source_for(&self, h: Hardware) -> Source {
        self.sensors.routes.get(&h).copied().unwrap_or(self.source)
    }

    pub fn login_source(&self) -> Source {
        Hardware::ALL
            .into_iter()
            .filter(|h| *h != Hardware::Gpu)
            .map(|h| self.source_for(h))
            .find(|s| matches!(s, Source::PawnIo | Source::Auto))
            .unwrap_or_else(|| self.source_for(Hardware::Cpu))
    }
}

impl Snapshot {
    pub fn group(&self, h: Hardware) -> &GroupStatus {
        &self.groups[h as usize]
    }
    pub fn points_for(&self, h: Hardware) -> impl Iterator<Item = &Point> {
        self.points.iter().filter(move |p| p.hardware == h)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn legacy_settings_follow_the_global_source_and_overrides_round_trip() {
        let mut s = Settings::decode(br#"{"source":"deepcool","fan":"CPU"}"#).unwrap();
        for h in Hardware::ALL {
            assert_eq!(s.source_for(h), Source::DeepCool);
        }
        assert_eq!(s.login_source(), Source::DeepCool);
        s.sensors.routes.insert(Hardware::Gpu, Source::Nvml);
        s.sensors.routes.insert(Hardware::Board, Source::Auto);
        s.sensors
            .aliases
            .insert("Nvml/Gpu/example".into(), "整卡功耗".into());
        s.sensors
            .bindings
            .insert(Target::GpuPower, "Nvml/Gpu/example".into());
        let s = Settings::decode(&serde_json::to_vec(&s).unwrap()).unwrap();
        assert_eq!(s.source_for(Hardware::Cpu), Source::DeepCool);
        assert_eq!(s.source_for(Hardware::Board), Source::Auto);
        assert_eq!(s.source_for(Hardware::Gpu), Source::Nvml);
        assert_eq!(s.sensors.aliases["Nvml/Gpu/example"], "整卡功耗");
        assert_eq!(s.sensors.bindings[&Target::GpuPower], "Nvml/Gpu/example");
        assert_eq!(s.login_source(), Source::Auto);
    }

    #[test]
    fn invalid_or_unsupported_settings_do_not_survive_load() {
        for json in [
            r#"{"source":"nvml"}"#,
            r#"{"sensors":{"routes":{"cpu":"nvml"}}}"#,
            r#"{"sensors":{"routes":{"board":"deepcool"}}}"#,
            r#"{"sensors":{"aliases":{"a":" "}}}"#,
            r#"{"sensors":{"bindings":{"gpu_temp":""}}}"#,
        ] {
            assert!(Settings::decode(json.as_bytes()).is_err(), "{json}");
        }
    }

    #[test]
    fn gpu_only_pawnio_does_not_request_a_privileged_login() {
        let mut s = Settings {
            source: Source::Hwinfo,
            ..Default::default()
        };
        s.sensors.routes.insert(Hardware::Gpu, Source::PawnIo);
        assert_eq!(s.login_source(), Source::Hwinfo);
        s.sensors.routes.insert(Hardware::Fans, Source::PawnIo);
        assert_eq!(s.login_source(), Source::PawnIo);
    }
}
