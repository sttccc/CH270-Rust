//! Read-only client of the locally installed JZFS Sensor Bridge v2.
//! Pull snapshots on demand. No SET_GPU, fan service, or persistent subscription.
use crate::{
    model::{DiskDetail, Metrics, Snapshot, four_digits},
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
    let group = |cpu, names: [&str; 4]| -> Option<Metrics> {
        Metrics::from_sensor(
            cpu,
            metric(names[0])?,
            metric(names[1])?,
            metric(names[2])?,
            metric(names[3]),
        )
    };
    let cpu = group(
        true,
        ["CPU Temperature", "CPU Power", "CPU Usage", "CPU Clock"],
    );
    let gpu = group(
        false,
        ["Gpu temperature", "Gpu power", "Gpu usage", "Gpu clock"],
    );
    if cpu.is_none() && gpu.is_none() {
        return Err(bad("没有完整的 CPU 或 GPU 读数"));
    }
    let fans = body["Fan list"]
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(k, v)| {
            let n = four_digits(v.as_f64()?)?;
            if k.is_empty() || k.chars().count() > 100 || k.chars().any(char::is_control) {
                return None;
            }
            Some((k.clone(), n))
        })
        .collect();
    let mut result = Snapshot {
        cpu,
        gpu,
        fans,
        ..Default::default()
    };
    let measure = |name: &str, unit: &str, max: f64| {
        metric(name)
            .filter(|v| body[name]["Unit"] == unit && (0.0..=max).contains(v))
            .map(|v| v as f32)
    };
    if cpu.is_some() {
        result.cpu_detail.package_w = metric("CPU Power").map(|w| w as f32);
    }
    if gpu.is_some() {
        let d = &mut result.gpu_detail;
        d.package_w = metric("Gpu power").map(|w| w as f32);
        d.vram_mhz = measure("Gpu memory clock", "MHz", 100_000.).map(|n| n as u32);
        d.used_mib = measure("Gpu memory usage", "MB", 1e9);
    }
    let ram = &mut result.memory;
    ram.load = measure("Memory Load", "%", 100.);
    ram.used_gib = measure("Memory Used", "MB", 1e9).map(|m| m / 1024.);
    ram.available_gib = measure("Memory Available", "MB", 1e9).map(|m| m / 1024.);
    ram.clock_mhz = measure("Memory Clock", "MHz", 100_000.).map(|v| v as u32);
    if let Some(c) = measure("Memory Temp", "C", 150.) {
        ram.temps_c.push(c);
    }
    // The bridge exposes a single disk group without a physical device ID.
    let disk = DiskDetail {
        name: "DeepCool 磁盘读数".into(),
        temp_c: measure("Disk Temperature", "C", 150.),
        read_mb_s: measure("Disk Read Rate", "MB/s", 1e7),
        write_mb_s: measure("Disk Write Rate", "MB/s", 1e7),
        ..Default::default()
    };
    if disk.temp_c.is_some() || disk.read_mb_s.is_some() || disk.write_mb_s.is_some() {
        result.disks.push(disk);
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
        assert!(parse(&data).is_err());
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
        assert!(parse(&data).is_err());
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
        body["CPU Power"]["Value"] = Value::Null;
        assert_eq!(parse(&body).unwrap().cpu, None);
        assert!(parse(&json!({})).is_err());
    }
}
