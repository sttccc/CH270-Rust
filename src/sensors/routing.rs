use super::*;
use crate::model::{GroupStatus, Hardware, MemoryDetail, Target};
use windows_sys::Win32::Foundation::ERROR_PIPE_BUSY;

fn service_error(source: Source, error: &io::Error) -> String {
    match (source, error.kind()) {
        (Source::DeepCool, io::ErrorKind::NotFound) => "未找到 DeepCool 传感器服务".into(),
        (Source::DeepCool, io::ErrorKind::TimedOut) => "DeepCool 传感器服务响应超时".into(),
        (
            Source::DeepCool,
            io::ErrorKind::BrokenPipe | io::ErrorKind::UnexpectedEof | io::ErrorKind::NotConnected,
        ) => "DeepCool 传感器服务已断开".into(),
        (_, io::ErrorKind::PermissionDenied) => format!("没有权限读取 {} 数据", source.label()),
        _ => error.to_string(),
    }
}

// Resolve against the chosen source's unaliased points once, never on a
// rendering tick. Do not manufacture complete USB metrics from a temperature.
fn curve_temperature(snap: &Snapshot, settings: &Settings, target: Target) -> Option<f32> {
    let hardware = target.hardware();
    if let Some(id) = settings.sensors.bindings.get(&target) {
        // Display bindings may fall back to automatic matching on failure.
        // Preview must instead go blank if the requested point cannot be found.
        let mut matches = snap.points_for(hardware).filter(|p| &p.id == id);
        let p = matches.next()?;
        return (matches.next().is_none() && target.accepts(p) && p.value != 0.)
            .then_some(p.value as f32);
    }
    let (complete, labels) = match target {
        Target::CpuTemp if snap.group(hardware).source == Some(Source::DeepCool) => {
            (snap.cpu, &["CPU Temperature"][..])
        }
        Target::CpuTemp => (snap.cpu, metrics::CPU_TEMPERATURES),
        Target::GpuTemp => (snap.gpu, metrics::GPU_TEMPERATURES),
        _ => return None,
    };
    for &label in labels {
        // Individual core extrema are not a substitute for package temperature.
        if label == "Core Max" {
            continue;
        }
        let mut matches = snap
            .points_for(hardware)
            .filter(|p| p.kind == target.kind() && p.name.eq_ignore_ascii_case(label));
        if let Some(p) = matches.next() {
            // Do not skip an ambiguous preferred channel in favour of another.
            return (matches.next().is_none() && target.accepts(p) && p.value != 0.)
                .then_some(p.value as f32);
        }
    }
    // Some providers expose primary metrics without individual points.
    // Avoid bypassing the ambiguity and zero checks above on a full frame.
    complete.filter(|m| m.temp_c != 0.).map(|m| m.temp_c)
}

fn point_prefix(source: Source, group: Hardware) -> String {
    format!("{source:?}/{group:?}/")
}

// A valid custom clock on this very provider can complete the frequency
// page. Check before auto fallback or re-enumeration discards the group.
pub(super) fn cpu_ready(settings: &Settings, frame: &Snapshot, source: Source) -> bool {
    let Some(cpu) = frame.cpu else {
        return false;
    };
    if settings.page() != Page::CpuClock || cpu.mhz > 0 {
        return true;
    }
    let Some(id) = settings
        .sensors
        .bindings
        .get(&Target::CpuClock)
        .and_then(|id| id.strip_prefix(&point_prefix(source, Hardware::Cpu)))
    else {
        return false;
    };
    let mut matches = frame.points_for(Hardware::Cpu).filter(|p| p.id == id);
    matches.next().is_some_and(|p| Target::CpuClock.accepts(p)) && matches.next().is_none()
}

pub(super) fn fans_ready(settings: &Settings, frame: &Snapshot) -> bool {
    if settings.page() == Page::CpuFan {
        frame.fans.contains_key(&settings.fan)
    } else {
        !frame.fans.is_empty()
    }
}

// A provider is read at most once per tick. Coherence is per group: e.g.
// a card's VRAM and power must come from the same driver and device.
pub(super) fn resolve(
    settings: &Settings,
    storage: bool,
    pawn_restriction: Option<&str>,
    mut read: impl FnMut(Source) -> io::Result<Snapshot>,
) -> Snapshot {
    let mut result = Snapshot::default();
    let mut best = [0; 6];
    let mut failures: [Option<String>; 6] = Default::default();
    let mut rows: [Vec<crate::model::Point>; 6] = Default::default();
    for source in [
        Source::PawnIo,
        Source::Hwinfo,
        Source::DeepCool,
        Source::Nvml,
    ] {
        let mut wanted = Hardware::ALL.map(|h| {
            let requested = settings.source_for(h);
            best[h as usize] < 3
                && (h != Hardware::Storage || storage)
                && h.supports(source)
                && (requested == source || requested == Source::Auto)
        });
        if source == Source::PawnIo
            && let Some(issue) = pawn_restriction
        {
            for h in PRIVILEGED_GROUPS {
                let i = h as usize;
                if wanted[i] {
                    failures[i] = Some(issue.into());
                    wanted[i] = false;
                }
            }
        }
        if !wanted.contains(&true) {
            continue;
        }
        let mut frame = match read(source) {
            Ok(frame) => frame,
            Err(error) => {
                let busy = source == Source::DeepCool
                    && error.raw_os_error() == Some(ERROR_PIPE_BUSY as i32);
                for (i, need) in wanted.into_iter().enumerate() {
                    if !need {
                        continue;
                    }
                    // On Auto, an occupied bridge can be freed without
                    // installing another provider or elevating the app.
                    if busy {
                        failures[i] = Some("DeepCool 连接已满，请退出多余的预览".into());
                    } else {
                        failures[i].get_or_insert_with(|| service_error(source, &error));
                    }
                }
                continue;
            }
        };
        let mut selected: [Option<String>; 6] = Default::default();
        for h in Hardware::ALL {
            let i = h as usize;
            if !wanted[i] {
                continue;
            }
            let ready = match h {
                Hardware::Cpu => cpu_ready(settings, &frame, source),
                Hardware::Gpu => frame.gpu.is_some(),
                Hardware::Board => {
                    let b = &frame.board;
                    [b.system_c, b.cpu_c, b.vrm_c, b.chipset_c]
                        .iter()
                        .any(Option::is_some)
                }
                Hardware::Storage => !frame.disks.is_empty(),
                Hardware::Memory => frame.memory != MemoryDetail::default(),
                Hardware::Fans => fans_ready(settings, &frame),
            };
            let score = if ready {
                3
            } else if (h == Hardware::Cpu && frame.cpu.is_some())
                || (h == Hardware::Fans && !frame.fans.is_empty())
                || frame.points_for(h).next().is_some()
            {
                2
            } else if h == Hardware::Fans && source == Source::PawnIo && !frame.controls.is_empty()
            {
                // Inventory alone never outranks a usable RPM observation,
                // even when the selected CPU header is missing.
                1
            } else {
                0
            };
            let missing = || match h {
                Hardware::Cpu if frame.cpu.is_some() => "缺少 CPU 频率，可切换到转速页".into(),
                Hardware::Fans if !frame.fans.is_empty() => format!("未找到 {} 接口", settings.fan),
                _ => format!("{} 未提供完整的{}读数", source.label(), h.label()),
            };
            if score == 0 {
                failures[i].get_or_insert_with(missing);
            }
            if score <= best[i] {
                continue;
            }
            let issue = (!ready).then(missing);
            result.groups[i] = GroupStatus {
                source: Some(source),
                issue,
                note: failures[i].clone(),
                ..Default::default()
            };
            best[i] = score;
            rows[i].clear();
            selected[i] = Some(point_prefix(source, h));
            match h {
                Hardware::Cpu => {
                    result.cpu = frame.cpu;
                    result.cpu_detail = std::mem::take(&mut frame.cpu_detail);
                }
                Hardware::Gpu => {
                    result.gpu = frame.gpu;
                    result.gpu_detail = std::mem::take(&mut frame.gpu_detail);
                }
                Hardware::Memory => result.memory = std::mem::take(&mut frame.memory),
                Hardware::Board => result.board = std::mem::take(&mut frame.board),
                Hardware::Fans => {
                    result.fans = std::mem::take(&mut frame.fans);
                    result.controls = if source == Source::PawnIo {
                        std::mem::take(&mut frame.controls)
                    } else {
                        Vec::new()
                    };
                }
                Hardware::Storage => result.disks = std::mem::take(&mut frame.disks),
            }
        }
        // Move the chosen rows in one pass. Groups replaced by a more
        // complete provider cannot retain stale rows from the first one.
        for mut point in frame.points {
            let i = point.hardware as usize;
            if let Some(prefix) = &selected[i] {
                if !point.id.is_empty() {
                    point.id.insert_str(0, prefix);
                }
                rows[i].push(point);
            }
        }
    }
    for (i, group) in result.groups.iter_mut().enumerate() {
        if group.source.is_none() {
            let hardware = Hardware::ALL[i];
            let requested = settings.source_for(hardware);
            group.issue = if !hardware.supports(requested) && requested != Source::Nvml {
                Some(format!(
                    "{} 不支持{}，可为本组指定其他来源",
                    requested.label(),
                    hardware.label()
                ))
            } else {
                failures[i].take()
            };
        }
    }
    result.points = rows.into_iter().flatten().collect();
    result.points.sort_by(|a, b| {
        (a.hardware, &a.device, a.kind, &a.name, &a.id)
            .cmp(&(b.hardware, &b.device, b.kind, &b.name, &b.id))
    });
    settings.sensors.apply(&mut result);
    result.curve_inputs = Some((
        curve_temperature(&result, settings, Target::CpuTemp),
        curve_temperature(&result, settings, Target::GpuTemp),
    ));
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{CpuField, DiskDetail, Kind, Metrics};

    fn cpu(watts: f64) -> metrics::Device {
        metrics::Device {
            kind: "Cpu".into(),
            name: "Test CPU".into(),
            readings: vec![
                ("Temperature".into(), "CPU Package".into(), 44.),
                ("Power".into(), "CPU Package".into(), watts),
                ("Power".into(), "Core Power".into(), 18.5),
                ("Load".into(), "CPU Total".into(), 2.),
            ],
            ..Default::default()
        }
    }

    #[test]
    fn curve_temperatures_use_selected_package_and_gpu_points_without_filling_usb_fields() {
        let settings = Settings {
            source: Source::PawnIo,
            ..Default::default()
        };
        let mut devices: Vec<metrics::Device> = serde_json::from_str(
            r#"[
              {"name":"CPU","kind":"Cpu","readings":[
                  ["Temperature","CPU Package",42],["Temperature","Core (Tctl/Tdie)",44.5],
                  ["Temperature","Core Max",71],["Temperature","Core 1",65]]},
              {"name":"GPU","kind":"Gpu","readings":[
                  ["Temperature","GPU Hot Spot",94],["Temperature","GPU Core",61.25],
                  ["Temperature","GPU Memory Junction Temperature",75]]},
              {"name":"Board","kind":"SuperIO","readings":[["Temperature","CPU",54]]}
            ]"#,
        )
        .unwrap();
        let sample = |devices: &[metrics::Device]| {
            resolve(&settings, false, None, |_| Ok(metrics::snapshot(devices)))
        };
        let snap = sample(&devices);
        assert_eq!(snap.curve_temperatures(), (Some(44.5), Some(61.25)));
        assert!(snap.cpu.is_none() && snap.gpu.is_none());
        assert_eq!(Page::select(&settings, &snap), Page::Off);
        assert!(snap.group(Hardware::Gpu).issue.is_some());
        devices[0].readings.drain(..2);
        devices[1].readings.remove(1);
        let snap = sample(&devices);
        assert_eq!(snap.board.cpu_c, Some(54.));
        assert_eq!(snap.curve_temperatures(), (None, None));
    }

    #[test]
    fn curve_temperatures_reject_ambiguous_preferred_labels_and_invalid_zeroes() {
        let settings = Settings {
            source: Source::PawnIo,
            ..Default::default()
        };
        let mut partial = cpu(3100.);
        for duplicate in ["CPU Package", "cpu package"] {
            partial
                .readings
                .push(("Temperature".into(), duplicate.into(), 51.));
            let snap = resolve(&settings, false, None, |_| {
                Ok(metrics::snapshot(std::slice::from_ref(&partial)))
            });
            assert_eq!(snap.curve_temperatures().0, None);
            partial.readings.pop();
        }
        partial.readings[0].2 = 0.;
        let snap = resolve(&settings, false, None, |_| {
            Ok(metrics::snapshot(std::slice::from_ref(&partial)))
        });
        assert_eq!(snap.curve_temperatures().0, None);
    }

    #[test]
    fn full_frames_do_not_override_ambiguous_or_zero_curve_inputs() {
        let mut settings = Settings {
            source: Source::PawnIo,
            ..Default::default()
        };
        let mut duplicate = cpu(36.);
        duplicate
            .readings
            .push(("Temperature".into(), "cpu package".into(), 51.));
        let gpu: metrics::Device = serde_json::from_str(
            r#"{"kind":"Gpu","name":"GPU","readings":[
                ["Temperature","GPU Core",0],["Power","GPU Power",22],
                ["Load","GPU Core Load",3],["Clock","GPU Clock",2090]
            ]}"#,
        )
        .unwrap();
        let frame = metrics::snapshot(&[duplicate, gpu]);
        let sample = |s: &Settings| resolve(s, false, None, |_| Ok(frame.clone()));
        let snap = sample(&settings);
        assert!(snap.cpu.is_some() && snap.gpu.is_some());
        assert_eq!(snap.curve_temperatures(), (None, None));
        let temp = snap
            .points_for(Hardware::Gpu)
            .find(|p| p.kind == Kind::Temperature)
            .unwrap();
        settings
            .sensors
            .bindings
            .insert(Target::GpuTemp, temp.id.clone());
        assert_eq!(sample(&settings).curve_temperatures(), (None, None));
    }

    #[test]
    fn curve_temperature_bindings_stay_strict_even_when_the_display_falls_back() {
        let mut settings = Settings {
            source: Source::PawnIo,
            ..Default::default()
        };
        let sample = |s: &Settings, watts, copies| {
            resolve(s, false, None, |_| {
                let mut d = cpu(watts);
                for _ in 0..copies {
                    d.readings
                        .push(("Temperature".into(), "Custom Die".into(), 63.25));
                }
                Ok(metrics::snapshot(&[d]))
            })
        };
        let first = sample(&settings, 36., 1);
        assert_eq!(first.curve_temperatures().0, Some(44.));
        let id = first
            .points
            .iter()
            .find(|p| p.name == "Custom Die")
            .unwrap()
            .id
            .clone();
        settings.sensors.bindings.insert(Target::CpuTemp, id);
        let partial = sample(&settings, 3100., 1);
        assert!(partial.cpu.is_none());
        assert_eq!(partial.curve_temperatures().0, Some(63.25));
        let complete = sample(&settings, 36., 1);
        assert_eq!(complete.cpu.unwrap().temp_c, 63.25);
        assert_eq!(complete.curve_temperatures().0, Some(63.25));
        for copies in [0, 2] {
            let snap = sample(&settings, 36., copies);
            assert_eq!(snap.cpu.unwrap().temp_c, 44.);
            assert_eq!(snap.curve_temperatures().0, None);
        }
        settings.source = Source::Hwinfo;
        let other = sample(&settings, 36., 1);
        assert_eq!(other.cpu.unwrap().temp_c, 44.);
        assert_eq!(other.curve_temperatures().0, None);
    }

    #[test]
    fn board_controls_stay_with_the_selected_pawnio_fan_group() {
        let inventory = || Snapshot {
            controls: vec![crate::model::FanControlInfo {
                id: "/lpc/test/0/control/1".into(),
                name: "CPU".into(),
                percent: None,
            }],
            ..Default::default()
        };
        let mut settings = Settings {
            source: Source::PawnIo,
            ..Default::default()
        };
        let snap = resolve(&settings, false, None, |_| Ok(inventory()));
        assert!(snap.fans.is_empty());
        assert_eq!(snap.controls.len(), 1);
        assert!(snap.group(Hardware::Fans).issue.is_some());

        settings.sensors.routes.insert(Hardware::Fans, Source::Auto);
        for (pawn_rpm, other_rpm) in [(None, "System 1"), (Some("System 1"), "CPU")] {
            let snap = resolve(&settings, false, None, |source| {
                let mut frame = inventory();
                match source {
                    Source::PawnIo => {
                        if let Some(fan) = pawn_rpm {
                            frame.fans.insert(fan.into(), 700);
                        }
                    }
                    Source::Hwinfo => {
                        frame.fans.insert(other_rpm.into(), 800);
                    }
                    _ => return Ok(Snapshot::default()),
                }
                Ok(frame)
            });
            assert_eq!(snap.group(Hardware::Fans).source, Some(Source::Hwinfo));
            assert!(snap.controls.is_empty());
        }

        let snap = resolve(&settings, false, None, |source| {
            assert_eq!(source, Source::PawnIo);
            let mut frame = inventory();
            frame.fans.insert("CPU".into(), 0);
            Ok(frame)
        });
        assert_eq!(snap.group(Hardware::Fans).source, Some(Source::PawnIo));
        assert_eq!(snap.controls, inventory().controls);
    }

    #[test]
    fn auto_reads_once_per_source_and_keeps_whole_groups() {
        let mut calls = vec![];
        let sample = resolve(&Settings::default(), true, None, |source| {
            calls.push(source);
            let mut s = Snapshot::default();
            match source {
                Source::PawnIo => {
                    s = metrics::snapshot(&[cpu(36.)]);
                    s.fans.insert("System 1".into(), 800);
                    s.memory.load = Some(40.);
                    s.gpu_detail.vram_c = Some(70.);
                }
                Source::Hwinfo => {
                    s = metrics::snapshot(&[cpu(80.)]);
                    s.board.vrm_c = Some(55.);
                    s.memory.clock_mhz = Some(3000);
                    s.fans.insert("CPU".into(), 0);
                }
                Source::DeepCool => s.disks.push(DiskDetail::default()),
                Source::Nvml => s.gpu = Some(Metrics::default()),
                Source::Auto => unreachable!(),
            }
            Ok(s)
        });
        assert_eq!(
            calls,
            [
                Source::PawnIo,
                Source::Hwinfo,
                Source::DeepCool,
                Source::Nvml
            ]
        );
        assert_eq!(sample.cpu.unwrap().watts, 36);
        assert_eq!(sample.cpu_detail.package_w, Some(36.));
        assert_eq!(sample.points_for(Hardware::Cpu).count(), 4);
        assert_eq!(sample.board.vrm_c, Some(55.));
        assert_eq!(sample.memory.load, Some(40.));
        assert_eq!(sample.memory.clock_mhz, None);
        assert_eq!(sample.group(Hardware::Fans).source, Some(Source::Hwinfo));
        assert_eq!(sample.fans.len(), 1);
        assert_eq!(sample.fans["CPU"], 0);
        assert_eq!(sample.group(Hardware::Gpu).source, Some(Source::Nvml));
        assert_eq!(sample.gpu_detail.vram_c, None);
        assert_eq!(
            sample.group(Hardware::Storage).source,
            Some(Source::DeepCool)
        );
    }

    #[test]
    fn unsupported_inherited_source_can_be_overridden_without_changing_other_groups() {
        let mut s = Settings {
            source: Source::DeepCool,
            ..Default::default()
        };
        let sample = resolve(&s, false, None, |source| {
            assert_eq!(source, Source::DeepCool);
            Ok(metrics::snapshot(&[cpu(36.)]))
        });
        assert!(
            sample
                .group(Hardware::Board)
                .issue
                .as_ref()
                .unwrap()
                .contains("不支持")
        );
        s.sensors.routes.insert(Hardware::Board, Source::Hwinfo);
        let sample = resolve(&s, false, None, |source| {
            let mut snap = metrics::snapshot(&[cpu(36.)]);
            if source == Source::Hwinfo {
                snap.board.vrm_c = Some(43.);
            }
            Ok(snap)
        });
        assert_eq!(sample.group(Hardware::Board).source, Some(Source::Hwinfo));
        assert_eq!(sample.group(Hardware::Cpu).source, Some(Source::DeepCool));
    }

    #[test]
    fn pinned_failure_is_local_and_storage_is_on_demand() {
        let mut s = Settings {
            source: Source::Hwinfo,
            ..Default::default()
        };
        s.sensors.routes.insert(Hardware::Gpu, Source::Nvml);
        s.sensors.routes.insert(Hardware::Storage, Source::PawnIo);
        for storage in [false, true] {
            let mut queried = false;
            let snap = resolve(&s, storage, None, |source| match source {
                Source::Hwinfo => Ok(Snapshot {
                    gpu: Some(Metrics::default()),
                    ..metrics::snapshot(&[cpu(36.)])
                }),
                Source::Nvml => Err(io::Error::other("offline")),
                Source::PawnIo => {
                    queried = true;
                    Ok(Snapshot {
                        disks: vec![DiskDetail::default()],
                        ..Default::default()
                    })
                }
                _ => panic!("unexpected source {source:?}"),
            });
            assert!(snap.cpu.is_some());
            assert!(snap.gpu.is_none());
            assert_eq!(snap.group(Hardware::Gpu).issue.as_deref(), Some("offline"));
            assert_eq!(queried, storage);
            assert_eq!(snap.disks.len(), usize::from(storage));
        }
    }

    #[test]
    fn an_occupied_bridge_is_reported_without_hiding_other_groups_or_blocking_recovery() {
        let mut settings = Settings::default();
        settings.sensors.routes.insert(Hardware::Gpu, Source::Nvml);
        let permission = "PawnIO 需要管理员权限";
        for busy in [true, false] {
            let snap = resolve(&settings, false, Some(permission), |source| match source {
                Source::PawnIo => Ok(metrics::snapshot(&[cpu(999.)])),
                Source::Hwinfo => Err(io::Error::other("没有共享内存")),
                Source::DeepCool if busy => {
                    Err(io::Error::from_raw_os_error(ERROR_PIPE_BUSY as i32))
                }
                Source::DeepCool => Ok(metrics::snapshot(&[cpu(36.)])),
                Source::Nvml => Ok(Snapshot {
                    gpu: Some(Metrics::default()),
                    ..Default::default()
                }),
                Source::Auto => unreachable!(),
            });
            let group = snap.group(Hardware::Cpu);
            if busy {
                assert!(snap.cpu.is_none());
                assert!(group.issue.as_deref().unwrap().contains("连接已满"));
            } else {
                assert_eq!(snap.cpu.unwrap().watts, 36);
                assert_eq!(group.source, Some(Source::DeepCool));
                assert!(group.issue.is_none());
            }
            assert_eq!(
                snap.group(Hardware::Board).issue.as_deref(),
                Some(permission)
            );
            assert_eq!(snap.group(Hardware::Gpu).source, Some(Source::Nvml));
            assert!(snap.gpu.is_some());
        }
    }

    #[test]
    fn disconnected_service_permission_failure_and_missing_measurements_differ() {
        let s = Settings {
            source: Source::DeepCool,
            ..Default::default()
        };
        for (kind, expected) in [
            (io::ErrorKind::PermissionDenied, "权限"),
            (io::ErrorKind::NotFound, "未找到"),
            (io::ErrorKind::BrokenPipe, "断开"),
            (io::ErrorKind::TimedOut, "超时"),
        ] {
            let snap = resolve(&s, false, None, |_| Err(kind.into()));
            let issue = snap.group(Hardware::Cpu).issue.as_deref().unwrap();
            assert!(issue.contains("DeepCool") && issue.contains(expected));
        }
        let snap = resolve(&s, false, None, |_| Ok(Snapshot::default()));
        assert!(
            snap.group(Hardware::Cpu)
                .issue
                .as_deref()
                .unwrap()
                .contains("未提供完整")
        );
    }

    #[test]
    fn automatic_cpu_recovers_after_invalid_wake_power() {
        let mut s = Settings {
            source: Source::PawnIo,
            ..Default::default()
        };
        s.sensors.routes.insert(Hardware::Cpu, Source::Auto);
        for watts in [3100., f64::NAN, 0., 36.] {
            let snap = resolve(&s, false, None, |source| {
                let w = match source {
                    Source::PawnIo => watts,
                    Source::Hwinfo => 42.,
                    _ => panic!("unexpected source {source:?}"),
                };
                Ok(metrics::snapshot(&[cpu(w)]))
            });
            let (expected, provider) = if watts == 36. {
                (36, Source::PawnIo)
            } else {
                (42, Source::Hwinfo)
            };
            assert_eq!(snap.group(Hardware::Cpu).source, Some(provider));
            assert_eq!(snap.cpu.unwrap().watts, expected);
            assert_eq!(snap.cpu_detail.package_w, Some(f32::from(expected)));
        }
    }

    #[test]
    fn aliases_and_bindings_follow_channel_identity_across_reordering_and_source_changes() {
        let mut s = Settings {
            source: Source::PawnIo,
            ..Default::default()
        };
        let sample = |s: &Settings, v: f64| {
            resolve(s, false, None, |_| {
                let mut d = cpu(36.);
                d.readings[2].2 = v;
                if v != 18.5 {
                    d.readings.reverse();
                }
                Ok(metrics::snapshot(&[d]))
            })
        };
        let first = sample(&s, 18.5);
        let alt = first
            .points
            .iter()
            .find(|p| p.name == "Core Power")
            .unwrap();
        s.sensors.bindings.insert(Target::CpuPower, alt.id.clone());
        s.sensors.aliases.insert(alt.id.clone(), "核心功耗".into());
        s.source = Source::Hwinfo;
        let other = sample(&s, 20.);
        assert_eq!(other.cpu.unwrap().watts, 36);
        assert!(other.group(Hardware::Cpu).note.is_some());
        assert!(other.points.iter().all(|p| s.sensors.name(p) == p.name));
        s.source = Source::PawnIo;
        let recovered = sample(&s, 21.5);
        assert_eq!(recovered.cpu.unwrap().watts, 21);
        assert_eq!(recovered.cpu_detail.package_w, Some(21.5));
        assert!(recovered.group(Hardware::Cpu).note.is_none());
        assert!(
            recovered
                .points
                .iter()
                .any(|p| s.sensors.name(p) == "核心功耗")
        );
        let missing = sample(&s, 3000.);
        assert_eq!(missing.cpu.unwrap().watts, 36);
        assert!(missing.group(Hardware::Cpu).note.is_some());
    }

    #[test]
    fn duplicate_or_incompatible_channels_cannot_override_the_display() {
        let s = Settings {
            source: Source::PawnIo,
            ..Default::default()
        };
        let snap = resolve(&s, false, None, |_| {
            let mut d = cpu(36.);
            d.readings.extend([
                ("Power".into(), "Core Power".into(), 22.),
                ("Temperature".into(), "Thermal Limit".into(), 95.),
                ("Voltage".into(), "CPU Voltage".into(), f64::NAN),
            ]);
            Ok(metrics::snapshot(&[d]))
        });
        assert_eq!(snap.points.len(), 5);
        let mut duplicates = 0;
        for p in &snap.points {
            if p.name == "Core Power" {
                duplicates += 1;
                assert!(p.id.is_empty());
                assert!(!Target::CpuPower.accepts(p));
            }
            assert!(!Target::GpuPower.accepts(p));
            if p.kind != Kind::Power {
                assert!(!Target::CpuPower.accepts(p));
            }
        }
        assert_eq!(duplicates, 2);
    }

    #[test]
    fn bound_cpu_clock_prevents_unnecessary_fallback_and_reenumeration() {
        let mut s = Settings {
            cpu_field: CpuField::Clock,
            ..Default::default()
        };
        let mut d = cpu(36.);
        d.readings
            .push(("Clock".into(), "Custom Clock".into(), 4321.));
        let mut primary = metrics::snapshot(&[d]);
        primary.gpu = Some(Metrics::default());
        primary.fans.insert("CPU".into(), 1110);
        primary.memory.load = Some(33.);
        primary.board.cpu_c = Some(43.);
        let clock = primary
            .points
            .iter()
            .find(|p| p.kind == Kind::Clock)
            .unwrap();
        s.sensors
            .bindings
            .insert(Target::CpuClock, format!("PawnIo/Cpu/{}", clock.id));
        assert!(!cpu_ready(&s, &primary, Source::Hwinfo));
        let mut health = CollectorHealth::default();
        for _ in 0..4 {
            assert!(!health.restart(&s, &primary, Instant::now()));
        }
        let snap = resolve(&s, false, None, |source| {
            assert_eq!(source, Source::PawnIo);
            Ok(primary.clone())
        });
        assert_eq!(snap.cpu.unwrap().mhz, 4321);
        assert!(snap.group(Hardware::Cpu).issue.is_none());
        assert!(snap.group(Hardware::Cpu).note.is_none());

        primary.points.clear();
        let mut backup = cpu(42.);
        backup
            .readings
            .push(("Clock".into(), "CPU Clock".into(), 4500.));
        let snap = resolve(&s, false, None, |source| match source {
            Source::PawnIo => Ok(primary.clone()),
            Source::Hwinfo => Ok(metrics::snapshot(std::slice::from_ref(&backup))),
            _ => panic!(),
        });
        assert_eq!(snap.cpu.unwrap().mhz, 4500);
        assert_eq!(snap.group(Hardware::Cpu).source, Some(Source::Hwinfo));
        assert!(snap.group(Hardware::Cpu).note.is_some());
    }

    #[test]
    fn bound_clock_can_fill_a_missing_frequency_but_cannot_rescue_invalid_power() {
        let mut s = Settings {
            source: Source::PawnIo,
            cpu_field: CpuField::Clock,
            ..Default::default()
        };
        let sample = |s: &Settings, watts, mhz| {
            resolve(s, false, None, |_| {
                let mut d = cpu(watts);
                d.readings.push(("Clock".into(), "Other Clock".into(), mhz));
                Ok(metrics::snapshot(&[d]))
            })
        };
        let initial = sample(&s, 36., 4200.);
        assert_eq!(Page::select(&s, &initial), Page::Off);
        let clock = initial
            .points
            .iter()
            .find(|p| p.kind == Kind::Clock)
            .unwrap();
        s.sensors
            .bindings
            .insert(Target::CpuClock, clock.id.clone());
        let ok = sample(&s, 36., 4299.);
        assert_eq!(Page::select(&s, &ok), Page::CpuClock);
        assert_eq!(ok.cpu.unwrap().mhz, 4299);
        assert!(ok.group(Hardware::Cpu).issue.is_none());
        for (w, f) in [(36., 10000.), (36., 0.), (3100., 4200.)] {
            let invalid = sample(&s, w, f);
            assert_eq!(Page::select(&s, &invalid), Page::Off);
            assert!(invalid.group(Hardware::Cpu).note.is_some());
        }
    }
}
