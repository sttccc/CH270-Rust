//! Translate original sensor labels, never display aliases or historical peaks.
use crate::model::{
    CpuDetail, DiskDetail, DiskKey, FanControlInfo, GpuDetail, Hardware, Metrics, Snapshot,
    four_digits,
};
use serde::Deserialize;

#[path = "points.rs"]
mod points;
pub(crate) use points::Points;

pub(super) const CPU_TEMPERATURES: &[&str] = &[
    "CPU (Tctl/Tdie)",
    "Core (Tctl/Tdie)",
    "CPU Package",
    "Core (Tdie)",
    "CPU (Tdie)",
    "CPU Die (average)",
    "Core Max",
    "Core (Tctl)",
];
pub(super) const GPU_TEMPERATURES: &[&str] =
    &["GPU Temperature", "GPU Core", "GPU Temperature (Edge)"];

#[derive(Default, Deserialize)]
pub(super) struct Device {
    pub kind: String,
    pub name: String,
    #[serde(default)]
    pub instance: Option<String>,
    pub readings: Vec<(String, String, f64)>,
    #[serde(default)]
    pub controls: Vec<FanControlInfo>,
}

impl Device {
    fn value(&self, kind: &str, labels: &[&str]) -> Option<f64> {
        labels.iter().find_map(|label| {
            self.readings.iter().find_map(|(k, n, value)| {
                (k == kind && n.eq_ignore_ascii_case(label) && value.is_finite()).then_some(*value)
            })
        })
    }

    fn temperature(&self, names: &[&str]) -> Option<f32> {
        self.value("Temperature", names)
            .filter(|c| (-50.0..=150.0).contains(c))
            .map(|v| v as f32)
    }

    fn percent(&self, names: &[&str]) -> Option<f32> {
        self.value("Load", names)
            .filter(|v| (0.0..=100.0).contains(v))
            .map(|v| v as f32)
    }

    fn amount(&self, kind: &str, name: &str) -> Option<f32> {
        self.value(kind, &[name])
            .filter(|v| (0.0..1e15).contains(v))
            .map(|v| v as f32)
    }

    fn cores(&self) -> impl Iterator<Item = (u16, f64)> + '_ {
        self.readings.iter().filter_map(|(kind, name, v)| {
            if kind != "Clock" || !(1.0..=9999.0).contains(v) {
                return None;
            }
            let lower = name.to_ascii_lowercase();
            let core = lower.strip_suffix(" clock").unwrap_or(&lower);
            [
                "cpu core ",
                "core ",
                "p-core ",
                "e-core ",
                "cpu p-core ",
                "cpu e-core ",
            ]
            .iter()
            .find_map(|prefix| {
                core.strip_prefix(prefix)
                    .and_then(|num| num.trim_start_matches('#').parse::<u16>().ok())
            })
            .map(|num| (num, *v))
        })
    }

    fn cpu_clock(&self) -> Option<f64> {
        let peak = self.cores().map(|(_, v)| v).reduce(f64::max);
        peak.or_else(|| {
            self.value(
                "Clock",
                &[
                    "Core Clocks",
                    "Cores (Average)",
                    "CPU Clock",
                    "CPU Core",
                    "Core Clock",
                ],
            )
        })
    }

    fn watts(&self, cpu: bool) -> Option<f64> {
        let names: &[&str] = if cpu {
            &[
                "CPU Package Power",
                "CPU Package",
                "Package",
                "CPU Package Power (SMU)",
                "CPU PPT",
            ]
        } else {
            &[
                "GPU Power",
                "GPU Package",
                "GPU Total Board Power",
                "GPU Board Power",
                "GPU ASIC Power",
                "GPU PPT",
                "GPU Core",
            ]
        };
        self.value("Power", names)
    }

    fn metrics(&self, cpu: bool) -> Option<Metrics> {
        let (temp, watts, usage, clock) = if cpu {
            (
                self.value("Temperature", CPU_TEMPERATURES)?,
                self.watts(true)?,
                self.value(
                    "Load",
                    &[
                        "Total CPU Usage",
                        "CPU Total",
                        "Total CPU Utility",
                        "CPU Usage",
                    ],
                )?,
                // Frequency isn't needed when the user selected fan RPM.
                self.cpu_clock(),
            )
        } else {
            (
                self.value("Temperature", GPU_TEMPERATURES)?,
                self.watts(false)?,
                self.value(
                    "Load",
                    &[
                        "GPU Core Load",
                        "GPU Core",
                        "GPU Utilization",
                        "GPU D3D Usage",
                    ],
                )?,
                self.value("Clock", &["GPU Clock", "GPU Core", "GPU Core Clock"]),
            )
        };
        Metrics::from_sensor(cpu, temp, watts, usage, clock)
    }

    fn name(&self) -> String {
        self.name
            .chars()
            .filter(|c| !c.is_control())
            .take(128)
            .collect()
    }

    fn gpu_detail(&self) -> GpuDetail {
        let mut rpm = [None; 3];
        // Preserve the header number even if a channel disappears or the
        // driver changes enumeration order. A duty cycle is never an RPM.
        for (kind, name, value) in &self.readings {
            if kind != "Fan" {
                continue;
            }
            let label = name.trim().to_ascii_lowercase();
            let Some(suffix) = label
                .strip_prefix("gpu fan")
                .or_else(|| label.strip_prefix("fan"))
            else {
                continue;
            };
            let slot = match suffix.trim().trim_start_matches('#').trim() {
                "" | "1" => 0,
                "2" => 1,
                "3" => 2,
                _ => continue,
            };
            rpm[slot] = rpm[slot].or_else(|| four_digits(*value));
        }
        GpuDetail {
            name: self.name(),
            rpm,
            hotspot_c: self.temperature(&[
                "GPU Hot Spot",
                "GPU Hot Spot Temperature",
                "GPU Hotspot",
            ]),
            vram_c: self.temperature(&[
                "GPU Memory Junction",
                "GPU Memory Junction Temperature",
                "GPU Memory Temperature",
                "GPU Memory",
            ]),
            vram_mhz: self
                .value("Clock", &["GPU Memory Clock", "GPU Memory"])
                .filter(|v| (0.0..=100_000.0).contains(v))
                .map(|v| v as u32),
            vram_load: self.percent(&["GPU Memory Usage", "GPU Memory", "GPU Memory Allocated"]),
            used_mib: self
                .amount("SmallData", "GPU Memory Used")
                .or_else(|| self.amount("SmallData", "GPU Memory Allocated")),
            total_mib: self
                .amount("SmallData", "GPU Memory Total")
                .filter(|v| *v > 0.),
            package_w: self.watts(false).map(|w| w as f32),
            controller_load: self.percent(&["GPU Memory Controller", "GPU Memory Controller Load"]),
            video_load: self.percent(&["GPU Video Engine", "GPU Video Engine Load"]),
            bus_load: self.percent(&["GPU Bus", "GPU Bus Load"]),
        }
    }

    fn disk(&self) -> DiskDetail {
        let rate = |name| self.amount("Throughput", name).map(|v| v / 1_000_000.);
        let name = self.name();
        let key = DiskKey {
            name: name.trim().to_string(),
            instance: self.instance.clone(),
        };
        DiskDetail {
            name,
            key: Some(key),
            // Never substitute warning or critical thresholds for a missing measurement.
            temp_c: self.temperature(&[
                "Temperature",
                "Drive Temperature",
                "Composite Temperature",
                "Temperature #1",
            ]),
            // The bundled LHM reports disk space in decimal GB and RAM in GiB.
            size_gb: self.amount("Data", "Total Space").filter(|v| *v > 0.),
            load: self.percent(&["Used Space"]),
            read_mb_s: rate("Read Rate"),
            write_mb_s: rate("Write Rate"),
        }
    }

    fn discrete(&self) -> bool {
        let name = self.name.to_ascii_lowercase();
        self.kind == "GpuNvidia"
            || [
                "geforce",
                "quadro",
                "radeon rx",
                "radeon pro",
                "arc a",
                "arc b",
            ]
            .iter()
            .any(|tag| name.contains(tag))
    }
}

fn fan_name(name: &str) -> String {
    let lower = name.to_ascii_lowercase().replace('_', " ");
    if matches!(
        lower.as_str(),
        "cpu" | "cpu fan" | "cpu fan #1" | "cpu fan 1" | "cpu fan1" | "cpufan" | "cpufan1" | "cpu1"
    ) {
        return "CPU".into();
    }
    for prefix in ["system fan", "sys fan", "system", "sysfan"] {
        if let Some(num) = lower
            .strip_prefix(prefix)
            .and_then(|s| s.trim().trim_start_matches('#').parse::<u16>().ok())
        {
            return format!("System {num}");
        }
    }
    name.into()
}

pub(super) fn snapshot(devices: &[Device]) -> Snapshot {
    let mut out = Snapshot::default();
    let mut controls = std::collections::BTreeMap::new();
    let mut points = Points::default();
    let (mut cpu, mut gpu) = (None, None);
    let mut discrete = false;
    for d in devices {
        if matches!(d.kind.as_str(), "Memory" | "Motherboard")
            && !d.name.to_ascii_lowercase().contains("virtual")
        {
            let mem = &mut out.memory;
            mem.used_gib = mem.used_gib.or_else(|| d.amount("Data", "Memory Used"));
            mem.available_gib = mem
                .available_gib
                .or_else(|| d.amount("Data", "Memory Available"));
            mem.load = mem
                .load
                .or_else(|| d.percent(&["Memory", "Physical Memory Load"]));
            let mut temp = d.temperature(&[
                "DIMM Temperature",
                "Memory Temperature",
                "SPD Hub Temperature",
            ]);
            if d.kind == "Memory" {
                temp = temp.or_else(|| d.temperature(&["Temperature"]));
                mem.clock_mhz = mem.clock_mhz.or_else(|| {
                    d.value("Clock", &["Memory Clock"])
                        .filter(|v| (0.0..100_000.).contains(v))
                        .map(|v| v as u32)
                });
            }
            if let Some(value) = temp {
                mem.temps_c.push(value);
            }
        }
        match d.kind.as_str() {
            "Cpu" if out.cpu.is_none() => {
                out.cpu = d.metrics(true);
                if out.cpu.is_some() {
                    cpu = Some(d);
                    let mut cores: Vec<_> = d.cores().map(|(i, mhz)| (i, mhz as u16)).collect();
                    cores.sort_unstable();
                    out.cpu_detail = CpuDetail {
                        name: d.name(),
                        ccd_c: [
                            d.temperature(&[
                                "CCD1 (Tdie)",
                                "CPU CCD1 (Tdie)",
                                "CCD 1 (Tdie)",
                                "CPU CCD 1 (Tdie)",
                            ]),
                            d.temperature(&[
                                "CCD2 (Tdie)",
                                "CPU CCD2 (Tdie)",
                                "CCD 2 (Tdie)",
                                "CPU CCD 2 (Tdie)",
                            ]),
                        ]
                        .map(|t| t.filter(|c| *c > 0.)),
                        iod_hotspot_c: d
                            .temperature(&[
                                "CPU IOD Hotspot",
                                "IOD Hotspot",
                                "CPU IOD Hotspot (Tdie)",
                            ])
                            .filter(|c| *c > 0.),
                        iod_average_c: d
                            .temperature(&[
                                "CPU IOD Average",
                                "IOD Average",
                                "CPU IOD Average (Tdie)",
                            ])
                            .filter(|c| *c > 0.),
                        package_w: d.watts(true).map(|w| w as f32),
                        cores,
                    };
                }
            }
            "GpuNvidia" | "GpuAmd" | "GpuIntel" | "Gpu" => {
                if (out.gpu.is_none() || (!discrete && d.discrete()))
                    && let Some(m) = d.metrics(false)
                {
                    out.gpu = Some(m);
                    out.gpu_detail = d.gpu_detail();
                    gpu = Some(d);
                    discrete = d.discrete();
                }
            }
            "Memory" => points.device(d, Hardware::Memory, false),
            "Storage" if !d.readings.is_empty() => {
                out.disks.push(d.disk());
                points.device(d, Hardware::Storage, false);
            }
            "Motherboard" | "SuperIO" | "EmbeddedController" => {
                for control in &d.controls {
                    // A duplicate identifier is ambiguous even if labels or
                    // reported values differ. Do not assign a synthetic index.
                    controls
                        .entry(&control.id)
                        .and_modify(|entry| *entry = None)
                        .or_insert(Some(control));
                }
                points.device(d, Hardware::Board, false);
                let board = &mut out.board;
                let cpu = d
                    .temperature(&["CPU Core", "CPU Socket", "CPU", "CPU Temperature"])
                    .filter(|c| *c > 0.);
                let system = d.temperature(&["System", "Motherboard", "System Temperature"]);
                let vrm = d.temperature(&["VRM MOS", "VR MOS", "CPU VRM", "VRM"]);
                let chipset = d.temperature(&["Chipset", "PCH", "PCH Temperature"]);
                if board.name.is_empty()
                    && (system.is_some()
                        || cpu.is_some()
                        || vrm.is_some()
                        || chipset.is_some()
                        || d.kind == "SuperIO")
                {
                    board.name = d.name();
                }
                board.cpu_c = board.cpu_c.or(cpu);
                board.system_c = board.system_c.or(system);
                board.vrm_c = board.vrm_c.or(vrm);
                board.chipset_c = board.chipset_c.or(chipset);
                for (k, n, rpm) in &d.readings {
                    if k != "Fan"
                        || n.trim().is_empty()
                        || n.chars().count() > 90
                        || n.chars().any(char::is_control)
                        || n.contains('\\')
                    {
                        continue;
                    }
                    let Some(speed) = four_digits(*rpm) else {
                        continue;
                    };
                    if points.fans_full(out.fans.len()) {
                        break;
                    }
                    let name = fan_name(n.trim());
                    // Keep identically named headers accessible without replacing the first.
                    let mut key = name.clone();
                    for index in 2..=out.fans.len() + 2 {
                        if !out.fans.contains_key(&key) {
                            break;
                        }
                        key = format!("{name} ({index})");
                    }
                    points.fan(d, n, &key, speed);
                    out.fans.insert(key, speed);
                }
            }
            _ => {}
        }
    }
    // Decide which CPU/GPU owns the entire group before exposing its
    // channels. A lone incomplete device can still be diagnosed.
    for (group, selected) in [(Hardware::Cpu, cpu), (Hardware::Gpu, gpu)] {
        let matches = |d: &&Device| match group {
            Hardware::Cpu => d.kind == "Cpu",
            _ => matches!(d.kind.as_str(), "GpuNvidia" | "GpuAmd" | "GpuIntel" | "Gpu"),
        };
        let mut candidates = devices.iter().filter(matches);
        let unique = candidates.next().filter(|_| candidates.next().is_none());
        if let Some(d) = selected.or(unique) {
            let ambiguous = devices
                .iter()
                .filter(matches)
                .filter(|other| d.name.trim() == other.name.trim())
                .nth(1)
                .is_some();
            points.device(d, group, ambiguous);
        }
    }
    for control in controls.into_values().flatten() {
        if !points::safe_label(&control.id)
            || control.id.trim().is_empty()
            || !points::safe_label(control.name.trim())
        {
            continue;
        }
        out.controls.push(FanControlInfo {
            id: control.id.clone(),
            name: control.name.trim().into(),
            percent: control.percent.filter(|v| (0.0..=100.0).contains(v)),
        });
    }
    out.points = points.finish();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn board_controls_have_independent_identifiers_and_optional_duty() {
        let mut devices: Vec<Device> = serde_json::from_str(
            r#"[
              {"kind":"SuperIO","name":"Board","readings":[["Fan","System Fan #1",980]],
               "controls":[
                  {"id":"/lpc/test/0/control/3","name":"System Fan #1","percent":null},
                  {"id":"/lpc/test/0/control/0","name":"System Fan #1","percent":0},
                  {"id":"/lpc/test/0/control/1","name":"CPU Fan","percent":41.5},
                  {"id":"/lpc/test/0/control/2","name":"Fan","percent":105},
                  {"id":"","name":"Missing ID","percent":80},
                  {"id":"duplicate","name":"A","percent":40}
              ]},
              {"kind":"EmbeddedController","name":"EC","readings":[],
               "controls":[{"id":"duplicate","name":"B","percent":30}]},
              {"kind":"GpuNvidia","name":"GPU","readings":[],
               "controls":[{"id":"gpu","name":"GPU Fan","percent":70}]}
            ]"#,
        )
        .unwrap();
        let snap = snapshot(&devices);
        assert_eq!(snap.fans.len(), 1);
        assert_eq!(snap.fans["System 1"], 980);
        assert_eq!(snap.points_for(Hardware::Fans).count(), 1);
        assert_eq!(snap.controls.len(), 4);
        assert_eq!(snap.controls[0].id, "/lpc/test/0/control/0");
        assert_eq!(snap.controls[0].name, snap.controls[3].name);
        assert_eq!(snap.controls[0].percent, Some(0.));
        assert_eq!(snap.controls[1].percent, Some(41.5));
        assert_eq!(snap.controls[2].percent, None);
        assert_eq!(snap.controls[3].percent, None);
        devices[0].controls.reverse();
        devices.reverse();
        assert_eq!(snapshot(&devices).controls, snap.controls);
    }

    #[test]
    fn ryzen_dual_ccd_and_mainboard_channels_remain_independent() {
        let mut devices: Vec<Device> = serde_json::from_str(
            r#"[
                {"kind":"SuperIO","name":"Nuvoton NCT6687D-R","readings":[
                    ["Temperature","CPU Core",52],["Temperature","System",42],
                    ["Temperature","VRM MOS",37.5],["Temperature","Chipset",40]
                ]},
                {"kind":"Cpu","name":"AMD Ryzen 9 9950X","readings":[
                    ["Load","CPU Total",5],["Power","Package",54.375],
                    ["Temperature","Core (Tctl/Tdie)",52.75],
                    ["Temperature","CCD1 (Tdie)",45.75],["Temperature","CCD2 (Tdie)",34.75],
                    ["Temperature","CCDs Max (Tdie)",45.75],["Temperature","CCDs Average (Tdie)",40.25]
                ]}
            ]"#,
        )
        .unwrap();
        let first = snapshot(&devices);
        assert_eq!(first.cpu.unwrap().temp_c, 52.75);
        assert_eq!(first.cpu_detail.ccd_c, [Some(45.75), Some(34.75)]);
        assert!(
            first.cpu_detail.iod_hotspot_c.is_none() && first.cpu_detail.iod_average_c.is_none()
        );
        let b = first.board;
        assert_eq!(
            [b.cpu_c, b.system_c, b.vrm_c, b.chipset_c],
            [Some(52.), Some(42.), Some(37.5), Some(40.)]
        );
        let rows = &mut devices[1].readings;
        rows.retain(|(_, name, _)| !name.starts_with("CCD"));
        for (name, v) in [
            ("CPU CCD1 (Tdie)", 40.),
            ("CPU CCD2 (Tdie)", 0.),
            ("CPU IOD Hotspot", 48.),
            ("CPU IOD Average", 42.),
        ] {
            rows.push(("Temperature".into(), name.into(), v));
        }
        let second = snapshot(&devices).cpu_detail;
        assert_eq!(second.ccd_c, [Some(40.), None]);
        assert_eq!(second.iod_hotspot_c, Some(48.));
        assert_eq!(second.iod_average_c, Some(42.));
    }
    #[test]
    fn one_adapter_owns_all_gpu_fields_and_preserves_missing_channels() {
        let mut devices: Vec<Device> = serde_json::from_str(r##"[
          {"kind":"GpuAmd","name":"Integrated","readings":[["Fan","GPU Fan 2",789],["Load","GPU Core",0],["Clock","GPU Core",600],["Power","GPU Package",4],["Temperature","GPU Core",42],["Temperature","GPU Hot Spot",55]]},
          {"kind":"GpuNvidia","name":"GeForce RTX","readings":[["Load","GPU Core",7],["Clock","GPU Core",2700],["Power","GPU Package",30.703],["Temperature","GPU Core",52.1],
            ["Fan","GPU Fan 3",1810],["Fan","GPU Fan 1",0],["Fan","GPU Fan 2",65535],["Control","GPU Fan 2",40],["Fan","GPU Fan 4",1300],
            ["Clock","GPU Memory",14001],["Temperature","GPU Memory Junction",62],["Load","GPU Memory",23.1],
            ["SmallData","GPU Memory Used",1874],["SmallData","GPU Memory Total",8151],["Load","GPU Video Engine",0],["Load","GPU Bus",26],["Load","GPU Memory Controller",3]]}
        ]"##).unwrap();
        let snap = snapshot(&devices);
        let d = &snap.gpu_detail;
        assert_eq!(d.name, "GeForce RTX");
        assert_eq!(d.hotspot_c, None);
        assert_eq!(d.rpm, [Some(0), None, Some(1810)]);
        assert_eq!(d.vram_mhz, Some(14001));
        assert_eq!(d.vram_load, Some(23.1));
        assert_eq!((d.total_mib, d.used_mib), (Some(8151.), Some(1874.)));
        assert_eq!(d.vram_c, Some(62.));
        assert_eq!(d.package_w, Some(30.703));
        assert_eq!(snap.gpu.unwrap().watts, 30);
        assert!(snap.fans.is_empty());
        assert!(
            snap.points
                .iter()
                .all(|p| p.device == "GeForce RTX" && p.name != "GPU Fan 2")
        );
        assert!(
            snap.points
                .iter()
                .any(|p| p.name == "GPU Fan 1" && p.value == 0.)
        );
        devices[1].readings.retain(|(k, _, _)| k != "Fan");
        assert_eq!(snapshot(&devices).gpu_detail.rpm, [None; 3]);
    }

    #[test]
    fn physical_ram_and_live_temperatures_exclude_commit_and_thresholds() {
        let data:Vec<Device>=serde_json::from_str(r#"[
          {"kind":"Memory","name":"Virtual Memory","readings":[["Data","Memory Used",30],["Load","Memory",85]]},
          {"kind":"Memory","name":"Total Memory","readings":[["Data","Memory Used",14.5],["Data","Memory Available",17],["Load","Memory",46]]},
          {"kind":"SuperIO","name":"NCT6687D-R","readings":[["Temperature","VRM MOS",34.5],["Temperature","Chipset",38],["Temperature","System",39]]},
          {"kind":"Storage","name":"Disk A","readings":[["Temperature","Warning Temperature",70],["Temperature","Critical Temperature",75],["Data","Total Space",0]]},
          {"kind":"Storage","name":"Disk B","readings":[["Temperature","Temperature",49],["Data","Total Space",256.1],["Load","Used Space",38],["Throughput","Read Rate",12500000],["Throughput","Write Rate",0]]}
        ]"#).unwrap();
        let s = snapshot(&data);
        assert_eq!(s.memory.load, Some(46.));
        assert_eq!(s.memory.used_gib, Some(14.5));
        assert_eq!(s.memory.available_gib, Some(17.));
        assert_eq!(s.board.vrm_c, Some(34.5));
        assert_eq!(s.board.chipset_c, Some(38.));
        assert_eq!(s.board.system_c, Some(39.));
        assert_eq!(s.disks[0].temp_c, None);
        assert_eq!(s.disks[0].size_gb, None);
        assert_eq!(s.disks[1].size_gb, Some(256.1));
        assert_eq!(s.disks[1].read_mb_s, Some(12.5));
        assert_eq!(s.disks[1].write_mb_s, Some(0.));
        assert_eq!(s.disks[1].temp_c, Some(49.));
        assert!(s.points.iter().all(|p| p.device != "Virtual Memory"
            && !p.name.contains("Warning")
            && !p.name.contains("Critical")));
    }
    #[test]
    fn invalid_package_delta_is_not_shown_or_clamped_and_next_sample_recovers() {
        let mut cpu: Device = serde_json::from_str(
            r#"{"kind":"Cpu","name":"Ryzen","readings":[
            ["Power","Package",3299.75],["Temperature","CPU Package",48],["Load","CPU Total",2]
        ]}"#,
        )
        .unwrap();
        for bad in [3299.75, 9999., -1., f64::NAN, f64::INFINITY] {
            cpu.readings[0].2 = bad;
            assert!(snapshot(std::slice::from_ref(&cpu)).cpu.is_none());
        }
        cpu.readings[0].2 = 47.91;
        assert_eq!(snapshot(&[cpu]).cpu.unwrap().watts, 47);
    }

    #[test]
    fn ryzen_and_nuvoton_sample_encodes_the_observed_fan_frame() {
        use crate::{
            display::Frame,
            model::{Page, Settings},
        };
        let devices:Vec<Device>=serde_json::from_str(r##"[
            {"kind":"SuperIO","name":"NCT6687D-R","readings":[["Temperature","CPU Core",45],["Fan","CPU Fan",1097],["Fan","System Fan #1",968],["Fan","Pump Fan #1",0]]},
            {"kind":"Cpu","name":"Ryzen 9 9950X","readings":[["Load","CPU Total",4.49],["Power","Package",47.9318771],["Clock","Cores (Average)",4369],["Clock","Core #1",5630],["Clock","Core #1 (Effective)",758],["Temperature","Core (Tctl/Tdie)",45.7500076]]},
            {"kind":"GpuNvidia","name":"GeForce RTX 5060 Ti","readings":[["Temperature","GPU Core",48.8203125],["Clock","GPU Core",2685],["Fan","GPU Fan 1",0],["Load","GPU Core",4],["Power","GPU Package",28.427]]}
        ]"##).unwrap();
        let s = snapshot(&devices);
        assert_eq!(s.fans["CPU"], 1097);
        assert_eq!(s.cpu_detail.cores, vec![(1, 5630)]);
        assert_eq!(s.cpu_detail.name, "Ryzen 9 9950X");
        assert_eq!(s.fans["System 1"], 968);
        assert!(!s.fans.contains_key("GPU Fan 1"));
        assert_eq!(s.gpu_detail.rpm, [Some(0), None, None]);
        let frame = Frame::encode(Page::CpuFan, &Settings::default(), &s);
        assert_eq!(
            &frame.bytes()[6..19],
            &[3, 0, 47, 0, 0x42, 0x37, 0, 2, 4, 0x15, 0xfe, 4, 0x49]
        );
        assert_eq!(&frame.bytes()[40..], &[0x18, 0x16]);
    }
    #[test]
    fn rejects_privilege_zeros_and_selects_complete_discrete_card() {
        let data = r#"[
          {"kind":"Cpu","name":"AMD Ryzen","readings":[["Load","CPU Total",3],["Power","Package",0],["Clock","Cores (Average)",0],["Temperature","Core (Tctl/Tdie)",0]]},
          {"kind":"GpuAmd","name":"Radeon Graphics","readings":[["Fan","GPU Fan",789],["Load","GPU Core",0],["Clock","GPU Core",600],["Power","GPU Package",4],["Temperature","GPU Core",42]]},
          {"kind":"GpuNvidia","name":"RTX","readings":[["Load","GPU Power",16],["Load","GPU Core",3],["Clock","GPU Core",2670],["Power","GPU Package",28.2],["Temperature","GPU Core",50.5]]},
          {"kind":"SuperIO","name":"Nuvoton","readings":[["Fan","CPU Fan",1105],["Fan","System Fan #1",0],["Fan","CPU Fan",800]]}
        ]"#;
        let devices = serde_json::from_str::<Vec<Device>>(data).unwrap();
        let s = snapshot(&devices);
        assert!(s.cpu.is_none());
        assert_eq!(s.gpu_detail.rpm, [None; 3]);
        assert_eq!(
            s.gpu,
            Some(Metrics {
                temp_c: 50.5,
                watts: 28,
                usage: 3,
                mhz: 2670
            })
        );
        assert_eq!(s.fans["CPU"], 1105);
        assert_eq!(s.fans["CPU (2)"], 800);
        assert_eq!(s.fans["System 1"], 0);
        let headers: Vec<_> = s
            .points
            .iter()
            .filter(|p| p.hardware == Hardware::Fans)
            .collect();
        assert_eq!(headers.len(), 3);
        for header in headers {
            assert_eq!(header.value, f64::from(s.fans[&header.name]));
            assert_eq!(header.id.is_empty(), header.name.starts_with("CPU"));
        }
    }

    #[test]
    fn partial_channels_survive_without_fabricating_a_complete_cpu_or_confusing_duplicates() {
        let mut devices: Vec<Device> = serde_json::from_str(
            r#"[{
            "name":"CPU 1", "kind":"Cpu", "readings":[
                ["Temperature","CPU Package",42],["Voltage","VID",1.123],
                ["Temperature","Core",41],["Temperature","Core",40],
                ["Power","Package",3185],["Temperature","Distance to TjMAX",33]
            ]
        }]"#,
        )
        .unwrap();
        let a = snapshot(&devices);
        assert!(a.cpu.is_none());
        assert_eq!(a.points.len(), 4);
        let id = &a.points[0].id;
        assert_eq!(id.len(), 64);
        assert!(a.points[2..].iter().all(|p| p.id.is_empty()));
        devices[0].readings[0].2 = 48.;
        devices[0].readings.reverse();
        let b = snapshot(&devices);
        assert_eq!(b.points.iter().find(|p| &p.id == id).unwrap().value, 48.);
        devices.push(
            serde_json::from_str(
                r#"{"kind":"Cpu","name":"CPU 2","readings":[
            ["Power","Package",22],["Temperature","CPU Package",39],["Load","CPU Total",3]
        ]}"#,
            )
            .unwrap(),
        );
        let c = snapshot(&devices);
        assert_eq!(c.cpu.unwrap().watts, 22);
        assert!(c.points.iter().all(|p| p.device == "CPU 2" && &p.id != id));
    }

    #[test]
    fn amd_peak_excludes_bus_effective_and_memory() {
        let cpu: Device = serde_json::from_str(
            r##"{"kind":"Cpu","name":"Ryzen","readings":[
            ["Clock","Core #1",4800],["Clock","Core #2",5030],["Clock","Core #2 (Effective)",5300],
            ["Clock","Bus Speed",100],["Clock","Memory",6400],["Power","Package",36.4],
            ["Load","CPU Total",2.9],["Temperature","Core (Tctl/Tdie)",44]]}"##,
        )
        .unwrap();
        assert_eq!(
            snapshot(&[cpu]).cpu,
            Some(Metrics {
                temp_c: 44.,
                watts: 36,
                usage: 2,
                mhz: 5030
            })
        );
    }
}
