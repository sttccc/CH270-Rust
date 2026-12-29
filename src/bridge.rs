//! Read-only client of the locally installed JZFS Sensor Bridge v2.
//! Pull snapshots on demand. No SET_GPU, fan service, or persistent subscription.
use crate::{
    model::{DiskDetail, Hardware, Kind, Metrics, Snapshot, four_digits},
    sensors::metrics::Points,
    win::Port,
};
use serde_json::Value;
use std::{
    fs::OpenOptions,
    io::{self, Read, Write},
    os::windows::fs::OpenOptionsExt,
};
use windows_sys::Win32::Storage::FileSystem::{FILE_FLAG_OVERLAPPED, SECURITY_IDENTIFICATION};

const PIPE: &str = r"\\.\pipe\jzfs_sensor_bridge_v2";
const MAX_BODY: usize = 1024 * 1024;
const HELLO: &str = "HELLO";
const SNAPSHOT: &str = "GET_SENSOR_SNAPSHOT";

fn bad(msg: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg)
}

fn frame(kind: u8, seq: u32, payload: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(20 + payload.len());
    bytes.extend_from_slice(b"DCS2");
    bytes.extend([2, kind, 0, 0]);
    bytes.extend((payload.len() as u32).to_le_bytes());
    bytes.extend(seq.to_le_bytes());
    bytes.extend(crc32fast::hash(payload).to_le_bytes());
    bytes.extend(payload);
    bytes
}

fn response(reader: &mut impl Read, expected_seq: u32, op: &str) -> io::Result<Value> {
    let mut header = [0u8; 20];
    reader.read_exact(&mut header)?;
    let word = |i| u32::from_le_bytes(header[i..i + 4].try_into().unwrap());
    let size = word(8) as usize;
    if &header[..8] != b"DCS2\x02\x02\0\0" || size > MAX_BODY || word(12) != expected_seq {
        return Err(bad("传感器响应头无效"));
    }
    let mut payload = vec![0; size];
    reader.read_exact(&mut payload)?;
    if crc32fast::hash(&payload) != word(16) {
        return Err(bad("传感器响应校验失败"));
    }
    let mut reply: Value = serde_json::from_slice(&payload)?;
    if reply["op"] != op || reply["ok"] != true || reply["body"].is_null() {
        return Err(bad("传感器服务暂时没有可用数据"));
    }
    Ok(reply["body"].take())
}

fn parse(body: &Value) -> io::Result<Snapshot> {
    let metric = |name: &str| body[name]["Value"].as_f64().filter(|x| x.is_finite());
    let mut points = Points::default();
    let mut group = |hw, names: [&str; 4]| -> Option<Metrics> {
        let values = names.map(metric);
        for ((label, value), kind) in names.into_iter().zip(values).zip([
            Kind::Temperature,
            Kind::Power,
            Kind::Load,
            Kind::Clock,
        ]) {
            if let Some(value) = value {
                points.vendor(hw, kind, label, value);
            }
        }
        Metrics::from_sensor(
            hw == Hardware::Cpu,
            values[0]?,
            values[1]?,
            values[2]?,
            values[3],
        )
    };
    let cpu = group(
        Hardware::Cpu,
        ["CPU Temperature", "CPU Power", "CPU Usage", "CPU Clock"],
    );
    let gpu = group(
        Hardware::Gpu,
        ["Gpu temperature", "Gpu power", "Gpu usage", "Gpu clock"],
    );
    let fans = body["Fan list"]
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(k, v)| {
            let n = four_digits(v.as_f64()?)?;
            if k.trim().is_empty()
                || k != k.trim()
                || k.chars().count() > 100
                || k.chars().any(char::is_control)
                || k.contains('\\')
            {
                return None;
            }
            points.vendor(Hardware::Fans, Kind::Fan, k, n.into());
            Some((k.clone(), n))
        })
        .collect();
    let mut result = Snapshot {
        cpu,
        gpu,
        fans,
        ..Default::default()
    };
    let mut measure = |hw, name: &str, kind| {
        let (unit, max) = match kind {
            Kind::Temperature => ("C", 150.),
            Kind::Clock => ("MHz", 50_000.),
            Kind::SmallData | Kind::Data => ("MB", 1e9),
            Kind::Load => ("%", 100.),
            Kind::Throughput => ("MB/s", 1e7),
            _ => return None,
        };
        let raw = metric(name).filter(|v| body[name]["Unit"] == unit && (0.0..=max).contains(v))?;
        let value = if kind == Kind::Data { raw / 1024. } else { raw };
        points.vendor(hw, kind, name, value);
        Some(value as f32)
    };
    if cpu.is_some() {
        result.cpu_detail.package_w = metric("CPU Power").map(|w| w as f32);
    }
    let vram = measure(Hardware::Gpu, "Gpu memory clock", Kind::Clock);
    let used = measure(Hardware::Gpu, "Gpu memory usage", Kind::SmallData);
    if gpu.is_some() {
        let d = &mut result.gpu_detail;
        d.package_w = metric("Gpu power").map(|w| w as f32);
        d.vram_mhz = vram.map(|n| n as u32);
        d.used_mib = used;
    }
    let ram = &mut result.memory;
    ram.load = measure(Hardware::Memory, "Memory Load", Kind::Load);
    ram.used_gib = measure(Hardware::Memory, "Memory Used", Kind::Data);
    ram.available_gib = measure(Hardware::Memory, "Memory Available", Kind::Data);
    ram.clock_mhz = measure(Hardware::Memory, "Memory Clock", Kind::Clock).map(|v| v as u32);
    if let Some(c) = measure(Hardware::Memory, "Memory Temp", Kind::Temperature) {
        ram.temps_c.push(c);
    }
    // The bridge exposes a single disk group without a physical device ID.
    let disk = DiskDetail {
        name: "DeepCool 磁盘读数".into(),
        temp_c: measure(Hardware::Storage, "Disk Temperature", Kind::Temperature),
        read_mb_s: measure(Hardware::Storage, "Disk Read Rate", Kind::Throughput),
        write_mb_s: measure(Hardware::Storage, "Disk Write Rate", Kind::Throughput),
        ..Default::default()
    };
    if disk.temp_c.is_some() || disk.read_mb_s.is_some() || disk.write_mb_s.is_some() {
        result.disks.push(disk);
    }
    result.points = points.finish();
    if result.points.is_empty() && cpu.is_none() && gpu.is_none() {
        return Err(bad("没有可用的传感器读数"));
    }
    Ok(result)
}

pub struct Bridge {
    pipe: Port,
    seq: u32,
}
impl Bridge {
    pub fn connect() -> io::Result<Self> {
        let f = OpenOptions::new()
            .read(true)
            .write(true)
            .share_mode(0)
            .security_qos_flags(SECURITY_IDENTIFICATION)
            .custom_flags(FILE_FLAG_OVERLAPPED)
            .open(PIPE)?;
        let mut conn = Self {
            pipe: Port(f),
            seq: 0,
        };
        let hello = conn.request(HELLO)?;
        if hello["version"] != 2 || hello["server"] != "SensorBridge" {
            return Err(bad("仅支持 SensorBridge v2"));
        }
        Ok(conn)
    }

    fn request(&mut self, op: &str) -> io::Result<Value> {
        self.seq = self.seq.wrapping_add(1).max(1);
        let body = serde_json::to_vec(&serde_json::json!({"op":op,"body":{}}))?;
        self.pipe.write_all(&frame(1, self.seq, &body))?;
        response(&mut self.pipe, self.seq, op)
    }

    pub fn snapshot(&mut self) -> io::Result<Snapshot> {
        parse(&self.request(SNAPSHOT)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn accepts_real_hello_header() {
        let data=br#"{"body":{"gitSha":"b1017708d6a1","productVersion":"2.0.0","server":"SensorBridge","version":2},"ok":true,"op":"HELLO"}"#;
        let packet = frame(2, 1, data);
        assert_eq!(
            &packet[..20],
            b"DCS2\x02\x02\0\0\x76\0\0\0\x01\0\0\0\xd7\x16\x97\xa8"
        );
        assert_eq!(
            response(&mut packet.as_slice(), 1, HELLO).unwrap()["version"],
            2
        );
    }

    #[test]
    fn rejects_corruption_mismatch_and_oversize() {
        let frame = frame(2, 1, br#"{"ok":true,"op":"HELLO","body":{}}"#);
        assert!(response(&mut frame.as_slice(), 2, HELLO).is_err());
        assert!(response(&mut frame.as_slice(), 1, SNAPSHOT).is_err());
        for i in [0, 5, 6, 11, 13, 16, 22] {
            let mut packet = frame.clone();
            packet[i] ^= 1;
            assert!(response(&mut packet.as_slice(), 1, HELLO).is_err());
        }
        assert!(response(&mut &frame[..21], 1, HELLO).is_err());
    }

    #[test]
    fn invalid_clock_and_fan_do_not_turn_into_maximum_readings() {
        let mut data = json!({
            "CPU Temperature":{"Value":44}, "CPU Usage":{"Value":2},
            "CPU Clock":{"Value":65535}, "CPU Power":{"Value":36},
            "Fan list":{"CPU":1105,"Stopped":0,"Disconnected":65535},
            "Gpu temperature":{"Value":50}, "Gpu power":{"Value":32},
            "Gpu usage":{"Value":5},"Gpu clock":{"Value":-1}
        });
        let result = parse(&data).unwrap();
        assert!(result.gpu.is_none());
        assert_eq!(result.cpu.unwrap().mhz, 0);
        assert_eq!(result.fans["CPU"], 1105);
        assert_eq!(result.fans["Stopped"], 0);
        assert!(!result.fans.contains_key("Disconnected"));
        data["CPU Temperature"]["Value"] = json!(255);
        let partial = parse(&data).unwrap();
        assert!(partial.cpu.is_none() && partial.gpu.is_none());
        assert!(
            partial
                .points
                .iter()
                .all(|p| p.name != "CPU Temperature" && p.kind != Kind::Clock)
        );
        assert!(
            partial
                .points
                .iter()
                .any(|p| p.name == "CPU" && p.value == 1105.)
        );
        data["CPU Temperature"]["Value"] = json!(44);
        data["CPU Clock"]["Value"] = json!(5110);
        assert_eq!(parse(&data).unwrap().cpu.unwrap().mhz, 5110);
    }
    #[test]
    fn discards_impossible_power_only_for_affected_device() {
        let mut data = json!({
            "CPU Temperature":{"Value":44}, "CPU Usage":{"Value":2},
            "CPU Clock":{"Value":5030}, "CPU Power":{"Value":3157},
            "Gpu temperature":{"Value":50.25},"Gpu power":{"Value":320.0},
            "Gpu usage":{"Value":2.0}, "Gpu clock":{"Value":2670.0}
        });
        let snap = parse(&data).unwrap();
        assert!(snap.cpu.is_none());
        assert_eq!(snap.gpu.unwrap().watts, 320);
        data["Gpu power"]["Value"] = json!(4096.0);
        let partial = parse(&data).unwrap();
        assert!(partial.cpu.is_none() && partial.gpu.is_none());
        assert!(partial.points.iter().all(|p| p.kind != Kind::Power));
        data["CPU Power"]["Value"] = json!(36.9);
        assert_eq!(parse(&data).unwrap().cpu.unwrap().watts, 36);
    }
    #[test]
    fn reads_vendor_metric_names_and_preserves_stopped_fan() {
        let mut body = json!({
            "CPU Temperature":{"Value":46.5}, "CPU Usage":{"Value":103.1},
            "CPU Clock":{"Value":5675.0}, "CPU Power":{"Value":41.76},
            "Gpu temperature":{"Value":50.25},"Gpu power":{"Value":29.254},
            "Gpu usage":{"Value":2.0}, "Gpu clock":{"Value":2670.0},
            "Fan list":{"CPU":1117.0,"System 1":0.0,"bad":-1},
            "Memory Used":{"Unit":"MB","Value":14336},
            "Memory Available":{"Unit":"MB","Value":17408},
            "Memory Temp":{"Unit":"C","Value":32.75},
            "Gpu memory usage":{"Unit":"MB","Value":1662.2},
            "Gpu memory clock":{"Unit":"MHz","Value":2333.5},
            "Disk Temperature":{"Unit":"C","Value":48},
            "Disk Read Rate":{"Unit":"MB/s","Value":0.201},
            "Disk Write Rate":{"Unit":"%","Value":20}
        });
        let s = parse(&body).unwrap();
        assert_eq!(
            s.cpu,
            Some(Metrics {
                temp_c: 46.5,
                watts: 41,
                usage: 100,
                mhz: 5675
            })
        );
        assert_eq!(s.gpu.unwrap().mhz, 2670);
        assert_eq!(s.gpu_detail.used_mib, Some(1662.2));
        assert_eq!(s.gpu_detail.vram_load, None);
        assert_eq!(s.gpu_detail.rpm, [None; 3]);
        assert_eq!(s.memory.used_gib, Some(14.));
        assert_eq!(s.memory.temps_c, vec![32.75]);
        assert_eq!(s.disks[0].temp_c, Some(48.));
        assert_eq!(s.disks[0].write_mb_s, None);
        assert_eq!(s.disks[0].read_mb_s, Some(0.201));
        assert_eq!(s.fans.len(), 2);
        assert_eq!(s.fans["System 1"], 0);
        assert!(
            s.points
                .iter()
                .any(|p| p.name == "Memory Used" && p.value == 14.)
        );
        assert!(
            s.points
                .iter()
                .any(|p| p.name == "System 1" && p.value == 0.)
        );
        assert!(s.points.iter().all(|p| p.name != "Disk Write Rate"));
        body["CPU Power"]["Value"] = Value::Null;
        assert_eq!(parse(&body).unwrap().cpu, None);
        assert!(parse(&json!({})).is_err());
    }
}
