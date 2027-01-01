//! CH270 DIGITAL only. Field offsets match the public CH series gen 2 map.
//! The 42-byte application frame is zero-padded to the actual HID report size.
//! CH270 sends u16 and IEEE-754 f32 most-significant byte first. This differs
//! from the little-endian DCS2 pipe framing used for sensor acquisition.
use crate::{
    model::{Page, Settings, Snapshot, Unit},
    win::{Port, from_wide, vendor_running},
};
use std::{
    ffi::OsString,
    fs::{File, OpenOptions},
    io::{self, Write},
    os::windows::{ffi::OsStringExt, fs::OpenOptionsExt, io::AsRawHandle},
    ptr::null,
};
use windows_sys::{
    Win32::{
        Devices::{DeviceAndDriverInstallation::*, HumanInterfaceDevice::*},
        Foundation::GENERIC_WRITE,
        Storage::FileSystem::FILE_FLAG_OVERLAPPED,
    },
    core::GUID,
};

const VID: u16 = 0x3633;
const PID: u16 = 0x0016;
const REPORT: u8 = 0x10;
const LEN: usize = 42;

#[derive(Debug, PartialEq, Eq)]
pub struct Frame([u8; LEN]);

impl Frame {
    pub fn bytes(&self) -> &[u8] {
        &self.0
    }

    pub fn off() -> Self {
        Self::encode(Page::Off, &Settings::default(), &Snapshot::default())
    }

    pub fn encode(page: Page, s: &Settings, snap: &Snapshot) -> Self {
        let mut b = [0u8; LEN];
        b[..7].copy_from_slice(&[REPORT, 0x68, 1, 6, 0x23, 1, page as u8]);
        if page != Page::Off {
            b[9] = u8::from(s.unit == Unit::F);
            if let Some(cpu) = snap.cpu {
                b[7..9].copy_from_slice(&cpu.watts.to_be_bytes());
                b[10..14].copy_from_slice(&s.unit.convert(cpu.temp_c).to_be_bytes());
                b[14] = cpu.usage.min(100);
                b[15..17].copy_from_slice(&cpu.mhz.to_be_bytes());
                let fan = snap.fans.get(&s.fan).copied().unwrap_or(0);
                b[17..19].copy_from_slice(&fan.to_be_bytes());
            }
            if let Some(gpu) = snap.gpu {
                b[19..21].copy_from_slice(&gpu.watts.to_be_bytes());
                b[21..25].copy_from_slice(&s.unit.convert(gpu.temp_c).to_be_bytes());
                b[25] = gpu.usage.min(100);
                b[26..28].copy_from_slice(&gpu.mhz.to_be_bytes());
            }
            // 1.2.13 has no PSU telemetry. Keep bytes 28..39 reserved/zero.
        }
        b[40] = b[1..40].iter().fold(0u8, |a, &v| a.wrapping_add(v));
        b[41] = 0x16;
        Self(b)
    }
}

#[derive(Debug)]
pub struct DeviceInfo {
    pub product: String,
    pub firmware: u16,
    pub report_len: usize,
}

fn candidate(path: &str) -> bool {
    let path = path.to_ascii_lowercase();
    path.strip_prefix(r"\\?\hid#vid_3633&pid_0016")
        .is_some_and(|tail| tail.starts_with('#') || tail.starts_with('&'))
}

fn paths() -> io::Result<Vec<OsString>> {
    let mut guid = GUID::from_u128(0);
    let mut len = 0;
    unsafe {
        HidD_GetHidGuid(&mut guid);
        for _ in 0..3 {
            let rc = CM_Get_Device_Interface_List_SizeW(
                &mut len,
                &guid,
                null(),
                CM_GET_DEVICE_INTERFACE_LIST_PRESENT,
            );
            if rc != CR_SUCCESS {
                return Err(io::Error::other(format!("枚举 HID 失败 ({rc})")));
            }
            let mut buf = vec![0u16; len as usize];
            let rc = CM_Get_Device_Interface_ListW(
                &guid,
                null(),
                buf.as_mut_ptr(),
                len,
                CM_GET_DEVICE_INTERFACE_LIST_PRESENT,
            );
            if rc == CR_BUFFER_SMALL {
                continue;
            }
            if rc != CR_SUCCESS {
                return Err(io::Error::other(format!("读取 HID 列表失败 ({rc})")));
            }
            return Ok(buf
                .split(|&c| c == 0)
                .filter(|s| candidate(&String::from_utf16_lossy(s)))
                .map(OsString::from_wide)
                .collect());
        }
    }
    Err(io::Error::other("USB 设备列表正在变化"))
}

fn info(file: &File) -> io::Result<DeviceInfo> {
    let h = file.as_raw_handle();
    unsafe {
        let mut attrs = HIDD_ATTRIBUTES {
            Size: size_of::<HIDD_ATTRIBUTES>() as u32,
            ..Default::default()
        };
        if !HidD_GetAttributes(h, &mut attrs) {
            return Err(io::Error::last_os_error());
        }
        if (attrs.VendorID, attrs.ProductID) != (VID, PID) {
            return Err(io::Error::other("非 CH270 DIGITAL 设备"));
        }
        let mut name = [0u16; 128];
        HidD_GetProductString(h, name.as_mut_ptr().cast(), size_of_val(&name) as u32);
        let mut data = 0;
        if !HidD_GetPreparsedData(h, &mut data) {
            return Err(io::Error::last_os_error());
        }
        let mut caps = HIDP_CAPS::default();
        let rc = HidP_GetCaps(data, &mut caps);
        let len = caps.OutputReportByteLength as usize;
        let mut report = vec![0u8; len];
        let valid = rc == HIDP_STATUS_SUCCESS
            && (LEN..=1024).contains(&len)
            && HidP_InitializeReportForID(
                HidP_Output,
                REPORT,
                data,
                report.as_mut_ptr(),
                len as u32,
            ) == HIDP_STATUS_SUCCESS;
        HidD_FreePreparsedData(data);
        if !valid {
            return Err(io::Error::other(format!(
                "不匹配的 HID 输出报告，长度 {len}"
            )));
        }
        Ok(DeviceInfo {
            product: from_wide(&name),
            firmware: attrs.VersionNumber,
            report_len: len,
        })
    }
}

fn open(write: bool) -> io::Result<(File, DeviceInfo)> {
    let mut list = paths()?;
    if list.len() > 1 {
        return Err(io::Error::other("检测到多个 CH270 接口，请只连接一个底座"));
    }
    let path = list
        .pop()
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "未连接 CH270 DIGITAL"))?;
    let access = if write { GENERIC_WRITE } else { 0 };
    let file = OpenOptions::new()
        .access_mode(access)
        .custom_flags(FILE_FLAG_OVERLAPPED)
        .open(path)?;
    let details = info(&file)?;
    Ok((file, details))
}

pub fn probe() -> io::Result<DeviceInfo> {
    open(false).map(|(_, i)| i)
}

pub struct Screen {
    port: Port,
    report: Vec<u8>,
}

impl Screen {
    pub fn connect() -> io::Result<Self> {
        let (file, info) = open(true)?;
        Ok(Self {
            port: Port(file),
            report: vec![0; info.report_len],
        })
    }
    pub fn send(&mut self, frame: &Frame) -> io::Result<()> {
        self.send_if(frame, || true).map(|_| ())
    }
    /// Recheck the sample after potentially blocking device enumeration
    /// and the vendor process scan, just before the USB write.
    pub(crate) fn send_if(
        &mut self,
        frame: &Frame,
        valid: impl FnOnce() -> bool,
    ) -> io::Result<bool> {
        if vendor_running()? {
            return Err(io::Error::new(
                io::ErrorKind::ResourceBusy,
                "原厂 DeepCool 正在运行",
            ));
        }
        if !valid() {
            return Ok(false);
        }
        self.report[..LEN].copy_from_slice(frame.bytes());
        if self.port.write(&self.report)? != self.report.len() {
            return Err(io::Error::other("底座写入不完整"));
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Metrics;
    fn sample() -> Snapshot {
        Snapshot {
            cpu: Some(Metrics {
                temp_c: 46.5,
                watts: 41,
                usage: 3,
                mhz: 5675,
            }),
            gpu: Some(Metrics {
                temp_c: 50.25,
                watts: 29,
                usage: 2,
                mhz: 2670,
            }),
            fans: [("CPU".to_string(), 1117)].into(),
            ..Default::default()
        }
    }
    #[test]
    fn targets_only_this_case() {
        assert!(candidate(r"\\?\HID#VID_3633&PID_0016#9&abcd"));
        assert!(!candidate(r"\\?\hid#vid_3633&pid_002e#foo"));
        assert!(!candidate(r"\\?\hid#vid_3633&pid_00160#foo"));
        assert!(!candidate(r"\\?\hid#vid_3632&pid_0016#foo"));
    }
    #[test]
    fn complete_clock_frame() {
        let data = Frame::encode(Page::CpuClock, &Settings::default(), &sample());
        assert_eq!(
            data.0,
            [
                16, 104, 1, 6, 35, 1, 2, 0, 41, 0, 66, 58, 0, 0, 3, 22, 43, 4, 93, 0, 29, 66, 73,
                0, 0, 2, 10, 110, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 22
            ]
        );
    }
    #[test]
    fn photo_readings_are_high_byte_first() {
        let mut snap = sample();
        snap.cpu = Some(Metrics {
            temp_c: 44.0,
            watts: 36,
            usage: 2,
            mhz: 5030,
        });
        snap.fans.insert("CPU".into(), 1105);
        let b = Frame::encode(Page::CpuFan, &Settings::default(), &snap).0;
        // A byte swap leaves the additive checksum unchanged. Check the actual
        // wire bytes for 36 W, 44 degrees, 2 %, 5030 MHz and 1105 RPM.
        assert_eq!(
            &b[6..19],
            &[3, 0, 0x24, 0, 0x42, 0x30, 0, 0, 2, 0x13, 0xa6, 0x04, 0x51]
        );
    }
    #[test]
    fn gpu_high_bytes_and_non_cpu_fan() {
        let s = Settings {
            fan: "System 1".into(),
            ..Default::default()
        };
        let mut snap = sample();
        snap.gpu = Some(Metrics {
            temp_c: 65.5,
            watts: 320,
            usage: 94,
            mhz: 2670,
        });
        snap.fans.insert("System 1".into(), 980);
        let b = Frame::encode(Page::Gpu, &s, &snap).0;
        assert_eq!(&b[17..19], &[0x03, 0xd4]);
        assert_eq!(&b[19..28], &[0x01, 0x40, 0x42, 0x83, 0, 0, 94, 0x0a, 0x6e]);
    }
    #[test]
    fn off_clears_all_fields() {
        let report = Frame::encode(
            Page::Off,
            &Settings {
                unit: Unit::F,
                ..Default::default()
            },
            &sample(),
        );
        assert_eq!(report, Frame::off());
        assert_eq!(&report.0[..6], &[16, 104, 1, 6, 35, 1]);
        assert_eq!(&report.0[6..40], &[0; 34]);
        assert_eq!(&report.0[40..], &[0x93, 0x16]);
    }
    #[test]
    fn correct_units_mode_byte_and_reserved_area() {
        let s = Settings {
            unit: Unit::F,
            ..Default::default()
        };
        for (page, code) in [
            (Page::CpuFan, 3),
            (Page::Gpu, 4),
            (Page::PsuFan, 5),
            (Page::PsuPower, 6),
        ] {
            let b = Frame::encode(page, &s, &sample()).0;
            assert_eq!((b[6], b[9]), (code, 1));
            assert!((f32::from_be_bytes(b[10..14].try_into().unwrap()) - 115.7).abs() < 0.001);
            assert!((f32::from_be_bytes(b[21..25].try_into().unwrap()) - 122.45).abs() < 0.001);
            assert_eq!(&b[28..40], &[0; 12]);
        }
    }
}
