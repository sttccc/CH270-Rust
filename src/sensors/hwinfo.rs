//! HWiNFO Sensors Shared Memory v2, packed header and variable record strides.
//! https://www.hwinfo.com/forum/threads/shared-memory-interface-v2.1032/
use super::metrics::{Device, snapshot};
use crate::{model::Snapshot, win::wide};
use std::{
    io,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    time::{SystemTime, UNIX_EPOCH},
};
use windows_sys::Win32::{
    Foundation::{ERROR_FILE_NOT_FOUND, WAIT_ABANDONED, WAIT_OBJECT_0},
    System::{Memory::*, Threading::*},
};

const HEADER: usize = 44;
const LIMIT: usize = 16 * 1024 * 1024;
fn invalid() -> io::Error {
    io::Error::other("HWiNFO 数据格式无效或已停止更新")
}

fn u32_at(b: &[u8], pos: usize) -> usize {
    u32::from_le_bytes(b[pos..pos + 4].try_into().unwrap()) as usize
}

#[derive(PartialEq)]
struct Layout {
    sensors: usize,
    sensor_size: usize,
    count: usize,
    readings: usize,
    reading_size: usize,
    total: usize,
    len: usize,
}
impl Layout {
    fn parse(b: &[u8]) -> io::Result<Self> {
        if b.len() < HEADER
            || !matches!(&b[..4], b"SiWH" | b"HWiS")
            || !matches!(u32_at(b, 4), 1 | 2)
        {
            return Err(invalid());
        }
        let sensors = u32_at(b, 20);
        let sensor_size = u32_at(b, 24);
        let count = u32_at(b, 28);
        let readings = u32_at(b, 32);
        let reading_size = u32_at(b, 36);
        let total = u32_at(b, 40);
        if sensors < HEADER
            || count == 0
            || count > 4096
            || total == 0
            || total > 32768
            || sensor_size < 264
            || reading_size < 316
        {
            return Err(invalid());
        }
        let end_of = |pos: usize, stride: usize, n: usize| {
            stride
                .checked_mul(n)
                .and_then(|size| pos.checked_add(size))
                .filter(|end| *end <= LIMIT)
                .ok_or_else(invalid)
        };
        if end_of(sensors, sensor_size, count)? > readings {
            return Err(invalid());
        }
        let len = end_of(readings, reading_size, total)?;
        Ok(Self {
            sensors,
            sensor_size,
            count,
            readings,
            reading_size,
            total,
            len,
        })
    }
}

fn string(b: &[u8]) -> String {
    String::from_utf8_lossy(b.split(|&v| v == 0).next().unwrap_or_default())
        .trim()
        .to_owned()
}

fn drive_name(group: &str) -> Option<&str> {
    group
        .strip_prefix("S.M.A.R.T.: ")
        .or_else(|| group.strip_prefix("Drive: "))
        .map(str::trim)
}

fn decode(b: &[u8], now: u64, after: u64) -> io::Result<Snapshot> {
    let l = Layout::parse(b)?;
    if l.len > b.len() {
        return Err(invalid());
    }
    let poll = u64::from_le_bytes(b[12..20].try_into().unwrap());
    let timeout = if u32_at(b, 8) >= 1 && l.sensors >= 48 {
        (u32_at(b, 44) as u64 * 3 / 1000).clamp(15, 120)
    } else {
        15
    };
    // The producer timestamps in whole seconds. A poll in the same second
    // as resume may still belong to the suspended session. After a clock
    // rollback, never treat a future sample as new either.
    if poll > now || now - poll > timeout {
        return Err(invalid());
    }
    if poll <= after {
        return Err(io::Error::other("等待 HWiNFO 更新传感器读数"));
    }

    // HWiNFO splits a given CPU's package metrics, clocks and total load
    // across several groups. Join by the original CPU/GPU number only.
    let mut devices = Vec::<Device>::new();
    let mut groups = Vec::with_capacity(l.count);
    let mut indices = std::collections::BTreeMap::new();
    // One S.M.A.R.T. group can complement one Drive group. Two groups
    // with the same full name must not be joined or bound to a single slot.
    let mut seen = std::collections::BTreeSet::new();
    let mut ambiguous = std::collections::BTreeSet::new();
    let names: Vec<_> = (0..l.count)
        .map(|i| {
            let at = l.sensors + i * l.sensor_size;
            let mut name = string(&b[at + 8..at + 136]);
            // HWiNFO can suffix the system statistics group with the PC name.
            if name.starts_with("System:") {
                name.truncate("System".len());
            }
            if let Some(drive) = drive_name(&name)
                && !seen.insert(name.clone())
            {
                ambiguous.insert(drive.to_owned());
            }
            name
        })
        .collect();
    for (i, name) in names.into_iter().enumerate() {
        let drive = drive_name(&name);
        let prefix = name.split_once(']').map(|(p, _)| p).unwrap_or(&name);
        let kind = if prefix.starts_with("CPU [#") || prefix == "CPU" {
            "Cpu"
        } else if prefix.starts_with("GPU [#") || prefix == "GPU" {
            "Gpu"
        } else if drive.is_some() {
            "Storage"
        } else if name.starts_with("DIMM ") || name == "Memory" {
            "Memory"
        } else {
            "Motherboard"
        };
        let key = match kind {
            "Motherboard" | "Memory" => format!("device{i}"),
            // Unnumbered processors/adapters have no reliable join key.
            "Cpu" | "Gpu" if name == prefix => format!("device{i}"),
            // Require an exact drive name including any physical drive suffix.
            "Storage" => match drive {
                Some(id) if !ambiguous.contains(id) => format!("disk/{id}"),
                _ => format!("device{i}"),
            },
            _ => prefix.to_string(),
        };
        let name = if matches!(kind, "Cpu" | "Gpu") {
            // "CPU [#0]: Model: Enhanced" and "CPU [#0]: Model"
            // must have the same identity regardless of enumeration order.
            if let Some((_, model)) = name.split_once("]: ")
                && let Some((_, suffix)) = model.split_once(": ")
            {
                name[..name.len() - suffix.len() - 2].to_owned()
            } else {
                name
            }
        } else {
            drive.map(str::to_owned).unwrap_or(name)
        };
        let index = *indices.entry(key).or_insert_with(|| {
            devices.push(Device {
                kind: kind.into(),
                name,
                ..Default::default()
            });
            devices.len() - 1
        });
        groups.push(index);
    }
    for i in 0..l.total {
        let at = l.readings + i * l.reading_size;
        let row = &b[at..at + 316];
        let Some(&index) = groups.get(u32_at(row, 4)) else {
            return Err(invalid());
        };
        let device = &mut devices[index];
        let kind = match u32_at(row, 0) {
            1 => "Temperature",
            2 => "Voltage",
            3 => "Fan",
            5 => "Power",
            6 => "Clock",
            7 => "Load",
            8 => "Other",
            _ => continue,
        };
        // The original English fields are stable even when the user has renamed
        // sensors in a localized UI. Value is the first double, not min/max/avg.
        let label = string(&row[12..140]);
        let unit = string(&row[268..284]).to_ascii_lowercase();
        let value = f64::from_le_bytes(row[284..292].try_into().unwrap());
        if !value.is_finite() {
            continue;
        }
        // System RAM statistics can be in the system group. Normalize those
        // exact labels only (virtual/committed memory has a different meaning).
        if matches!(device.kind.as_str(), "Motherboard" | "Memory") {
            let ram = match (label.as_str(), unit.as_str()) {
                ("Physical Memory Used", "mb") => Some(("Data", "Memory Used", value / 1024.)),
                ("Physical Memory Available", "mb") => {
                    Some(("Data", "Memory Available", value / 1024.))
                }
                ("Physical Memory Load", "%") => Some(("Load", "Memory", value)),
                _ => None,
            };
            if let Some((k, n, v)) = ram {
                device.readings.push((k.into(), n.into(), v));
                continue;
            }
        }
        let (kind, value) = match (kind, unit.as_str()) {
            ("Temperature", u) if u.ends_with('f') => (kind, (value - 32.0) / 1.8),
            ("Temperature", u) if u.ends_with('c') => (kind, value),
            ("Voltage", "v") | ("Power", "w") | ("Clock", "mhz") | ("Fan", "rpm") => (kind, value),
            ("Voltage", "mv") | ("Power", "mw") => (kind, value / 1000.),
            ("Clock", "ghz") => (kind, value * 1000.),
            ("Other" | "Load", "%")
                if device.kind == "Storage"
                    && matches!(
                        label.as_str(),
                        "Drive Remaining Life"
                            | "Drive Health"
                            | "Remaining Life"
                            | "SSD Life Left"
                    ) =>
            {
                ("Health", value)
            }
            ("Load", "%") => (kind, value),
            ("Other", "mb/s") => ("Throughput", value * 1_000_000.),
            ("Other", "gb/s") => ("Throughput", value * 1_000_000_000.),
            ("Other", "kb/s") => ("Throughput", value * 1000.),
            ("Other", "b/s") => ("Throughput", value),
            ("Other", "mb" | "mib") if device.kind == "Gpu" => ("SmallData", value),
            ("Other", "gb" | "gib") if device.kind == "Gpu" => ("SmallData", value * 1024.),
            ("Other", "gb" | "gib") if device.kind == "Memory" => ("Data", value),
            ("Other", "mb" | "mib") if device.kind == "Memory" => ("Data", value / 1024.),
            ("Other", "gb") if device.kind == "Storage" => ("Data", value),
            _ => continue,
        };
        device.readings.push((kind.to_string(), label, value));
    }
    let mut result = snapshot(&devices);
    for disk in &mut result.disks {
        if ambiguous.contains(&disk.name) {
            disk.key = None;
        }
    }
    for point in &mut result.points {
        if point.hardware == crate::model::Hardware::Storage && ambiguous.contains(&point.device) {
            point.id.clear();
        }
    }
    Ok(result)
}

// A read-only view is kept only while copying. Reopening on the next tick
// lets the producer resize or remove the mapping on stop / sensors change.
fn copy(file: &OwnedHandle, len: usize) -> io::Result<Vec<u8>> {
    unsafe {
        let view = MapViewOfFile(file.as_raw_handle(), FILE_MAP_READ, 0, 0, len);
        if view.Value.is_null() {
            return Err(io::Error::last_os_error());
        }
        let mut bytes = vec![0u8; len];
        std::ptr::copy_nonoverlapping(view.Value.cast::<u8>(), bytes.as_mut_ptr(), len);
        UnmapViewOfFile(view);
        Ok(bytes)
    }
}

struct Guard(OwnedHandle);
impl Drop for Guard {
    fn drop(&mut self) {
        unsafe {
            ReleaseMutex(self.0.as_raw_handle());
        }
    }
}
fn read_map(name: &str, mutex: &str) -> io::Result<Vec<u8>> {
    let file = unsafe {
        let h = OpenFileMappingW(FILE_MAP_READ, 0, wide(name).as_ptr());
        if h.is_null() {
            return Err(io::Error::last_os_error());
        }
        OwnedHandle::from_raw_handle(h)
    };
    let _guard = unsafe {
        let raw = OpenMutexW(
            SYNCHRONIZATION_SYNCHRONIZE | MUTEX_MODIFY_STATE,
            0,
            wide(mutex).as_ptr(),
        );
        if raw.is_null() {
            let e = io::Error::last_os_error();
            if e.raw_os_error() != Some(ERROR_FILE_NOT_FOUND as i32) {
                return Err(e);
            }
            None
        } else {
            let h = OwnedHandle::from_raw_handle(raw);
            match WaitForSingleObject(raw, 100) {
                WAIT_OBJECT_0 => Some(Guard(h)),
                WAIT_ABANDONED => {
                    // We now own the mutex, but the producer may have
                    // exited between the header and individual readings.
                    drop(Guard(h));
                    return Err(invalid());
                }
                _ => return Err(io::Error::other("HWiNFO 正忙")),
            }
        }
    };
    let header = copy(&file, HEADER)?;
    let l = Layout::parse(&header)?;
    let bytes = copy(&file, l.len)?;
    if bytes[..HEADER] != header[..] || copy(&file, HEADER)? != header {
        return Err(invalid());
    }
    Ok(bytes)
}

pub(super) fn read(after: Option<SystemTime>) -> io::Result<Snapshot> {
    let seconds = |t: SystemTime| t.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
    for prefix in [r"Global\", r"Local\"] {
        match read_map(
            &format!("{prefix}HWiNFO_SENS_SM2"),
            &format!("{prefix}HWiNFO_SM2_MUTEX"),
        ) {
            Ok(bytes) => {
                return decode(&bytes, seconds(SystemTime::now()), after.map_or(0, seconds));
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::NotFound,
        "请运行 HWiNFO 并开启共享内存",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn put(b: &mut [u8], at: usize, s: &str) {
        b[at..at + s.len()].copy_from_slice(s.as_bytes());
    }
    fn word(b: &mut [u8], at: usize, n: usize) {
        b[at..at + 4].copy_from_slice(&(n as u32).to_le_bytes());
    }
    fn fixture() -> Vec<u8> {
        let groups = [
            "CPU [#0]: Ryzen 9",
            "CPU [#0]: Ryzen 9: Enhanced",
            "MSI B850",
            "GPU [#0]: NVIDIA RTX",
            "S.M.A.R.T.: SSD 0",
            "Drive: SSD 0",
            "DIMM [#1]",
        ];
        let rows = [
            (0, 7, "Total CPU Usage", "%", 2f64),
            (0, 6, "Core 0 Clock", "MHz", 5030.),
            (1, 1, "CPU (Tctl/Tdie)", "°F", 111.2),
            (1, 5, "CPU Package Power", "W", 36.),
            (2, 3, "CPU", "RPM", 1105.),
            (3, 1, "GPU Temperature", "°C", 50.),
            (3, 6, "GPU Clock", "MHz", 2670.),
            (3, 5, "GPU Power", "W", 28.),
            (3, 7, "GPU Core Load", "%", 3.),
            (3, 3, "GPU Fan duty", "%", 42.),
            (3, 3, "GPU Fan", "RPM", 1275.),
            (3, 3, "GPU Fan #3", "RPM", 0.),
            (3, 1, "GPU Memory Junction Temperature", "°F", 140.),
            (3, 6, "GPU Memory Clock", "MHz", 14_001.),
            (3, 8, "GPU Memory Allocated", "MB", 2012.),
            (2, 1, "VR MOS", "°C", 34.5),
            (2, 1, "Chipset", "°C", 38.),
            (2, 8, "Physical Memory Used", "MB", 14336.),
            (2, 8, "Physical Memory Available", "MB", 18432.),
            (2, 7, "Physical Memory Load", "%", 43.75),
            (4, 1, "Drive Temperature", "°C", 47.),
            (5, 8, "Read Rate", "MB/s", 4.5),
            (6, 1, "SPD Hub Temperature", "°C", 35.),
            (1, 2, "CPU Core Voltage", "mV", 1215.),
            (4, 8, "Drive Remaining Life", "%", 93.),
            (4, 8, "Percentage Used", "%", 7.),
            (1, 5, "CPU Power Limit", "W", 155.),
        ];
        let start = 48 + 392 * groups.len();
        let mut b = vec![0u8; start + 460 * rows.len()];
        put(&mut b, 0, "SiWH");
        for (at, n) in [
            (4, 2),
            (8, 1),
            (12, 1000),
            (20, 48),
            (24, 392),
            (28, groups.len()),
            (32, start),
            (36, 460),
            (40, rows.len()),
            (44, 2000),
        ] {
            word(&mut b, at, n);
        }
        for (i, g) in groups.iter().enumerate() {
            put(&mut b, 48 + i * 392 + 8, g);
        }
        for (i, (g, k, label, unit, v)) in rows.iter().enumerate() {
            let at = start + 460 * i;
            word(&mut b, at, *k);
            word(&mut b, at + 4, *g);
            put(&mut b, at + 12, label);
            put(&mut b, at + 140, "user alias");
            put(&mut b, at + 268, unit);
            b[at + 284..at + 292].copy_from_slice(&v.to_le_bytes());
        }
        b
    }
    #[test]
    fn resume_requires_a_subsequent_poll_even_for_a_long_polling_interval() {
        let mut b = fixture();
        word(&mut b, 44, 40_000);
        assert!(decode(&b, 1020, 0).is_ok());
        assert!(decode(&b, 1020, 1012).is_err());
        word(&mut b, 12, 1012);
        assert!(decode(&b, 1020, 1012).is_err());
        word(&mut b, 12, 1021);
        assert!(decode(&b, 1020, 1012).is_err());
        assert_eq!(decode(&b, 1021, 1012).unwrap().cpu.unwrap().watts, 36);
        assert!(decode(&b, 1142, 1012).is_err());
    }
    #[test]
    fn ignores_post_resume_wattage_spikes_without_losing_the_other_page() {
        let mut b = fixture();
        let start = u32_at(&b, 32);
        let size = u32_at(&b, 36);
        let cpu = start + 3 * size + 284;
        let gpu = start + 7 * size + 284;
        b[cpu..cpu + 8].copy_from_slice(&3176f64.to_le_bytes());
        let sample = decode(&b, 1001, 0).unwrap();
        assert!(sample.cpu.is_none());
        assert_eq!(sample.gpu.unwrap().watts, 28);
        b[cpu..cpu + 8].copy_from_slice(&36f64.to_le_bytes());
        b[gpu..gpu + 8].copy_from_slice(&3512f64.to_le_bytes());
        let recovered = decode(&b, 1002, 0).unwrap();
        assert_eq!(recovered.cpu.unwrap().watts, 36);
        assert!(recovered.gpu.is_none());
        assert_eq!(recovered.gpu_detail.rpm, [None; 3]);
    }
    #[test]
    fn decodes_extended_records_and_combines_cpu_groups() {
        let s = decode(&fixture(), 1001, 0).unwrap();
        let cpu = s.cpu.unwrap();
        assert_eq!(
            (cpu.temp_c, cpu.watts, cpu.usage, cpu.mhz),
            (44., 36, 2, 5030)
        );
        assert_eq!(s.fans["CPU"], 1105);
        assert_eq!(s.gpu.unwrap().mhz, 2670);
        assert_eq!(s.gpu_detail.rpm, [Some(1275), None, Some(0)]);
        assert_eq!(s.gpu_detail.vram_c, Some(60.));
        assert_eq!(s.gpu_detail.vram_mhz, Some(14_001));
        assert_eq!(s.gpu_detail.used_mib, Some(2012.));
        assert_eq!(s.board.vrm_c, Some(34.5));
        assert_eq!(s.board.chipset_c, Some(38.));
        assert_eq!(s.memory.used_gib, Some(14.));
        assert_eq!(s.memory.available_gib, Some(18.));
        assert_eq!(s.memory.load, Some(43.75));
        assert_eq!(s.memory.temps_c, vec![35.]);
        assert_eq!(s.disks.len(), 1);
        assert_eq!(s.disk_key(0).unwrap().name, "SSD 0");
        assert_eq!(s.disks[0].temp_c, Some(47.));
        assert_eq!(s.disks[0].read_mb_s, Some(4.5));
        assert!(!s.fans.contains_key("GPU Fan"));
        use crate::model::{Hardware, Kind};
        let reading = |hw, kind, name: &str| {
            s.points
                .iter()
                .find(|p| p.hardware == hw && p.kind == kind && p.name == name && !p.id.is_empty())
                .unwrap()
                .value
        };
        assert_eq!(
            reading(Hardware::Cpu, Kind::Voltage, "CPU Core Voltage"),
            1.215
        );
        assert_eq!(
            reading(Hardware::Storage, Kind::Health, "Drive Remaining Life"),
            93.
        );
        assert_eq!(
            reading(Hardware::Storage, Kind::Throughput, "Read Rate"),
            4.5
        );
        assert_eq!(reading(Hardware::Memory, Kind::Data, "Memory Used"), 14.);
        assert_eq!(
            reading(Hardware::Gpu, Kind::SmallData, "GPU Memory Allocated"),
            2012.
        );
        assert_eq!(reading(Hardware::Fans, Kind::Fan, "CPU"), 1105.);
        assert!(s.points.iter().all(|p| !matches!(
            p.name.as_str(),
            "CPU Power Limit" | "GPU Fan duty" | "user alias" | "Percentage Used"
        )));
    }

    #[test]
    fn cpu_id_ignores_group_order_and_system_points_omit_host_name() {
        let mut b = fixture();
        let first = decode(&b, 1001, 0).unwrap();
        put(&mut b, 48 + 8, "CPU [#0]: Ryzen 9: Enhanced");
        put(&mut b, 48 + 392 + 8, "CPU [#0]: Ryzen 9\0");
        put(&mut b, 48 + 2 * 392 + 8, "System: test-pc");
        let second = decode(&b, 1001, 0).unwrap();
        for point in first
            .points
            .iter()
            .filter(|p| p.hardware == crate::model::Hardware::Cpu)
        {
            assert!(second.points.contains(point));
        }
        assert!(second.points.iter().all(|p| !p.device.contains("test-pc")));
    }

    #[test]
    fn two_identically_named_smart_groups_cannot_claim_a_slot() {
        let mut b = fixture();
        let at = 48 + 5 * 392 + 8;
        put(&mut b, at, "S.M.A.R.T.: SSD 0");
        let s = decode(&b, 1001, 0).unwrap();
        assert!(s.disks.iter().all(|d| d.key.is_none()));
        assert_eq!(s.disks.len(), 2);
        assert!(s.disks[0].read_mb_s.is_none());
        assert!(s.disks[1].temp_c.is_none());
        assert!(
            s.points
                .iter()
                .filter(|p| p.hardware == crate::model::Hardware::Storage)
                .all(|p| p.id.is_empty())
        );
    }
    #[test]
    fn reads_private_windows_mapping_then_releases_all_handles() {
        use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
        let name = format!(r"Local\CH270-{}-fixture", std::process::id());
        let mutex = format!("{name}-mutex");
        let b = fixture();
        unsafe {
            let raw = CreateFileMappingW(
                INVALID_HANDLE_VALUE,
                std::ptr::null(),
                PAGE_READWRITE,
                0,
                b.len() as u32,
                wide(&name).as_ptr(),
            );
            assert!(!raw.is_null());
            let file = OwnedHandle::from_raw_handle(raw);
            let raw_lock = CreateMutexW(std::ptr::null(), 0, wide(&mutex).as_ptr());
            assert!(!raw_lock.is_null());
            let lock = OwnedHandle::from_raw_handle(raw_lock);
            let view = MapViewOfFile(file.as_raw_handle(), FILE_MAP_WRITE, 0, 0, b.len());
            assert!(!view.Value.is_null());
            std::ptr::copy_nonoverlapping(b.as_ptr(), view.Value.cast::<u8>(), b.len());
            UnmapViewOfFile(view);
            // Simulate the producer exiting in the middle of an update.
            // The first reader must reject the frame and release ownership.
            std::thread::scope(|scope| {
                scope.spawn(|| {
                    assert_eq!(
                        WaitForSingleObject(lock.as_raw_handle(), 100),
                        WAIT_OBJECT_0
                    );
                });
            });
            assert!(read_map(&name, &mutex).is_err());
            let data = std::thread::scope(|scope| {
                scope
                    .spawn(|| read_map(&name, &mutex))
                    .join()
                    .unwrap()
                    .unwrap()
            });
            assert_eq!(decode(&data, 1000, 0).unwrap().fans["CPU"], 1105);
        }
        assert_eq!(
            read_map(&name, &mutex).unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
    }
    #[test]
    fn rejects_stale_wrong_signature_bad_indices_and_short_records() {
        let b = fixture();
        assert!(decode(&b, 1030, 0).is_err());
        for n in [0, 43, 44, b.len() - 1] {
            assert!(decode(&b[..n], 1000, 0).is_err());
        }
        for (at, n) in [
            (0, 0),
            (24, 0),
            (28, u32::MAX as usize),
            (32, 45),
            (36, 315),
            (40, 99999),
            (u32_at(&b, 32) + 4, u32_at(&b, 28)),
        ] {
            let mut bad = b.clone();
            word(&mut bad, at, n);
            assert!(decode(&bad, 1000, 0).is_err());
        }
    }
}
