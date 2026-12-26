//! Translate original sensor labels, never display aliases or historical peaks.
use crate::model::{Metrics, Snapshot, package_watts};
use serde::Deserialize;

#[derive(Default, Deserialize)]
pub(super) struct Device {
    pub kind: String,
    pub name: String,
    pub readings: Vec<(String, String, f64)>,
}

impl Device {
    fn value(&self, kind: &str, labels: &[&str]) -> Option<f64> {
        labels.iter().find_map(|label| {
            self.readings.iter().find_map(|(k, n, value)| {
                (k == kind && n.eq_ignore_ascii_case(label) && value.is_finite()).then_some(*value)
            })
        })
    }

    fn cpu_clock(&self) -> Option<f64> {
        let peak = self
            .readings
            .iter()
            .filter_map(|(kind, name, v)| {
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
                .any(|prefix| {
                    core.strip_prefix(prefix)
                        .and_then(|num| num.trim_start_matches('#').parse::<u16>().ok())
                        .is_some()
                })
                .then_some(*v)
            })
            .reduce(f64::max);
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

    fn metrics(&self, cpu: bool) -> Option<Metrics> {
        let (temp, watts, usage, clock) = if cpu {
            (
                self.value(
                    "Temperature",
                    &[
                        "CPU (Tctl/Tdie)",
                        "Core (Tctl/Tdie)",
                        "CPU Package",
                        "Core (Tdie)",
                        "CPU (Tdie)",
                        "CPU Die (average)",
                        "Core Max",
                        "Core (Tctl)",
                    ],
                )?,
                self.value(
                    "Power",
                    &[
                        "CPU Package Power",
                        "CPU Package",
                        "Package",
                        "CPU Package Power (SMU)",
                        "CPU PPT",
                    ],
                )?,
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
                self.cpu_clock().unwrap_or_default(),
            )
        } else {
            (
                self.value(
                    "Temperature",
                    &["GPU Temperature", "GPU Core", "GPU Temperature (Edge)"],
                )?,
                self.value(
                    "Power",
                    &[
                        "GPU Power",
                        "GPU Package",
                        "GPU Total Board Power",
                        "GPU Board Power",
                        "GPU ASIC Power",
                        "GPU PPT",
                        "GPU Core",
                    ],
                )?,
                self.value(
                    "Load",
                    &[
                        "GPU Core Load",
                        "GPU Core",
                        "GPU Utilization",
                        "GPU D3D Usage",
                    ],
                )?,
                self.value("Clock", &["GPU Clock", "GPU Core", "GPU Core Clock"])?,
            )
        };
        // When driver access is denied some LHM backends return all-zero counters.
        // Zero load and a stopped fan, on the other hand, are valid readings.
        if !(-50.0..=150.0).contains(&temp)
            || !(0.0..=9999.0).contains(&clock)
            || usage < 0.0
            || (cpu && (temp == 0.0 || watts == 0.0))
            || (temp == 0.0 && watts == 0.0)
        {
            return None;
        }
        Some(Metrics {
            temp_c: temp as f32,
            watts: package_watts(watts)?,
            usage: usage.min(100.0) as u8,
            mhz: clock as u16,
        })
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
    let mut discrete = false;
    for d in devices {
        match d.kind.as_str() {
            "Cpu" if out.cpu.is_none() => out.cpu = d.metrics(true),
            "GpuNvidia" | "GpuAmd" | "GpuIntel" | "Gpu" => {
                if (out.gpu.is_none() || (!discrete && d.discrete()))
                    && let Some(m) = d.metrics(false)
                {
                    out.gpu = Some(m);
                    discrete = d.discrete();
                }
            }
            "Motherboard" | "SuperIO" | "EmbeddedController" => {
                for (k, n, rpm) in &d.readings {
                    if k != "Fan"
                        || !(0.0..=65535.0).contains(rpm)
                        || n.trim().is_empty()
                        || n.chars().count() > 90
                        || n.chars().any(char::is_control)
                    {
                        continue;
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
                    out.fans.insert(key, *rpm as u16);
                }
            }
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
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
        assert_eq!(s.fans["System 1"], 968);
        assert!(!s.fans.contains_key("GPU Fan 1"));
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
          {"kind":"GpuAmd","name":"Radeon Graphics","readings":[["Load","GPU Core",0],["Clock","GPU Core",600],["Power","GPU Package",4],["Temperature","GPU Core",42]]},
          {"kind":"GpuNvidia","name":"RTX","readings":[["Load","GPU Power",16],["Load","GPU Core",3],["Clock","GPU Core",2670],["Power","GPU Package",28.2],["Temperature","GPU Core",50.5]]},
          {"kind":"SuperIO","name":"Nuvoton","readings":[["Fan","CPU Fan",1105],["Fan","System Fan #1",0],["Fan","CPU Fan",800]]}
        ]"#;
        let devices = serde_json::from_str::<Vec<Device>>(data).unwrap();
        let s = snapshot(&devices);
        assert!(s.cpu.is_none());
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
