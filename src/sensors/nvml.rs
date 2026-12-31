//! Optional GPU-only reader. No helper process, control calls or bundled NVIDIA binaries.
//! The ABI is defined in NVIDIA's nvml.h and the NVML Device Queries reference.
use super::metrics::{self, Device};
use crate::model::Snapshot;
use std::{
    ffi::{CStr, c_char, c_void},
    io,
    ptr::null_mut,
    time::{Duration, Instant},
};
use windows_sys::{
    Win32::{
        Foundation::{FreeLibrary, HMODULE},
        System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW},
    },
    core::w,
};

type Gpu = *mut c_void;

#[derive(Default)]
#[repr(C)]
struct Utilization {
    gpu: u32,
    memory: u32,
}

#[derive(Default)]
#[repr(C)]
struct Memory {
    total: u64,
    free: u64,
    used: u64,
}

#[repr(C)]
struct FanSpeed {
    version: u32,
    fan: u32,
    speed: u32,
}

// Keep the exact nvml.h signature beside each export. All pointers are used
// synchronously while the corresponding session owns the System32 module.
macro_rules! symbol {
    ($module:expr, $name:ident($($arg:ty),*)) => {{
        let name = concat!(stringify!($name), "\0");
        GetProcAddress($module, name.as_ptr()).map(|p| {
            std::mem::transmute::<unsafe extern "system" fn() -> isize,
                unsafe extern "C" fn($($arg),*) -> i32>(p)
        })
    }};
}

fn check(code: i32, item: &str) -> io::Result<()> {
    if code == 0 {
        Ok(())
    } else {
        Err(io::Error::other(format!("NVML {item}失败（{code}）")))
    }
}

struct Session {
    module: HMODULE,
    shutdown: Option<unsafe extern "C" fn() -> i32>,
    gpu: Gpu,
    name: String,
}

impl Drop for Session {
    fn drop(&mut self) {
        // An unsuccessful init must not decrement another caller's refcount.
        unsafe {
            if let Some(shutdown) = self.shutdown {
                shutdown();
            }
            FreeLibrary(self.module);
        }
    }
}

impl Session {
    fn open() -> io::Result<Self> {
        unsafe {
            let module = LoadLibraryExW(w!("nvml.dll"), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
            if module.is_null() {
                return Err(io::Error::other("未找到 NVIDIA 系统驱动的 nvml.dll"));
            }
            let mut session = Self {
                module,
                shutdown: None,
                gpu: null_mut(),
                name: "NVIDIA GPU 0".into(),
            };
            let missing = || io::Error::other("NVIDIA 驱动缺少 NVML 初始化接口");
            let init = symbol!(module, nvmlInit_v2()).ok_or_else(missing)?;
            let shutdown = symbol!(module, nvmlShutdown()).ok_or_else(missing)?;
            let handle = symbol!(module, nvmlDeviceGetHandleByIndex_v2(u32, *mut Gpu))
                .ok_or_else(missing)?;
            check(init(), "初始化")?;
            session.shutdown = Some(shutdown);
            // Bind a single adapter for the entire session. Never skip to a
            // second GPU to compensate for a missing sensor on the first.
            check(handle(0, &mut session.gpu), "连接显卡 0")?;
            if session.gpu.is_null() {
                return Err(io::Error::other("NVML 未返回显卡 0 句柄"));
            }
            let mut buf = [0u8; 128];
            if let Some(name) = symbol!(module, nvmlDeviceGetName(Gpu, *mut c_char, u32))
                && name(session.gpu, buf.as_mut_ptr().cast(), buf.len() as u32) == 0
                && let Ok(value) = CStr::from_bytes_until_nul(&buf)
                && !value.is_empty()
            {
                session.name = value.to_string_lossy().into_owned();
            }
            Ok(session)
        }
    }

    // Fan control uses just this sensor, with no fallback to old readings.
    fn temperature(&self) -> io::Result<u32> {
        unsafe {
            let read = symbol!(self.module, nvmlDeviceGetTemperature(Gpu, u32, *mut u32))
                .ok_or_else(|| io::Error::other("NVIDIA 驱动缺少 NVML 温度接口"))?;
            let mut value = 0;
            check(read(self.gpu, 0, &mut value), "读取核心温度")?;
            Ok(value)
        }
    }

    fn sample(&self) -> io::Result<Snapshot> {
        let (m, gpu) = (self.module, self.gpu);
        let mut device = Device {
            kind: "GpuNvidia".into(),
            name: self.name.clone(),
            ..Default::default()
        };
        let mut add = |kind: &str, key: &str, value: f64| {
            device.readings.push((kind.into(), key.into(), value));
        };
        // Each out parameter has the layout of the exact API version called.
        // Optional measurements are omitted whenever their individual call fails.
        unsafe {
            let missing = || io::Error::other("NVIDIA 驱动缺少 NVML 采集接口");
            let power = symbol!(m, nvmlDeviceGetPowerUsage(Gpu, *mut u32)).ok_or_else(missing)?;
            let utilization = symbol!(m, nvmlDeviceGetUtilizationRates(Gpu, *mut Utilization))
                .ok_or_else(missing)?;
            let clock =
                symbol!(m, nvmlDeviceGetClockInfo(Gpu, u32, *mut u32)).ok_or_else(missing)?;
            let (mut mw, mut mhz) = (0, 0);
            let mut load = Utilization::default();
            let temp = self.temperature()?;
            check(power(gpu, &mut mw), "读取整卡功耗")?;
            check(utilization(gpu, &mut load), "读取占用率")?;
            check(clock(gpu, 0, &mut mhz), "读取核心频率")?;
            if load.gpu > 100 {
                return Err(io::Error::other("NVML 显卡占用率无效"));
            }
            add("Temperature", "GPU Temperature", temp.into());
            add("Power", "GPU Power", mw as f64 / 1000.);
            add("Load", "GPU Core Load", load.gpu.into());
            add("Clock", "GPU Clock", mhz.into());
            // NVML's memory utilization measures read/write activity, not capacity.
            if load.memory <= 100 {
                add("Load", "GPU Memory Controller", load.memory.into());
            }
            if clock(gpu, 2, &mut mhz) == 0 && mhz <= 100_000 {
                add("Clock", "GPU Memory Clock", mhz.into());
            }
            let mut mem = Memory::default();
            if let Some(info) = symbol!(m, nvmlDeviceGetMemoryInfo(Gpu, *mut Memory))
                && info(gpu, &mut mem) == 0
                && mem.total > 0
                && mem.used <= mem.total
            {
                add(
                    "SmallData",
                    "GPU Memory Total",
                    mem.total as f64 / 1_048_576.,
                );
                add("SmallData", "GPU Memory Used", mem.used as f64 / 1_048_576.);
            }
            // The older nvmlDeviceGetFanSpeed APIs report percentages, not RPM.
            let mut count = 0;
            if let Some(fans) = symbol!(m, nvmlDeviceGetNumFans(Gpu, *mut u32))
                && let Some(rpm) = symbol!(m, nvmlDeviceGetFanSpeedRPM(Gpu, *mut FanSpeed))
                && fans(gpu, &mut count) == 0
            {
                for fan in 0..count.min(3) {
                    let mut data = FanSpeed {
                        version: (1 << 24) | size_of::<FanSpeed>() as u32,
                        fan,
                        speed: 0,
                    };
                    if rpm(gpu, &mut data) == 0 && data.speed < 10_000 {
                        add("Fan", &format!("GPU Fan #{}", fan + 1), data.speed.into());
                    }
                }
            }
        }
        let snapshot = metrics::snapshot(&[device]);
        if snapshot.gpu.is_none() {
            return Err(io::Error::other("NVML 返回了无效的显卡读数"));
        }
        Ok(snapshot)
    }
}

#[derive(Default)]
pub(super) struct Nvml {
    session: Option<Session>,
    retry: Option<(Instant, String)>,
}

impl Nvml {
    pub(super) fn read(&mut self) -> io::Result<Snapshot> {
        self.with_session(Session::sample)
    }

    pub(super) fn temperature_tenths(&mut self) -> Option<u16> {
        let t = self.with_session(Session::temperature).ok()?;
        (5..=110).contains(&t).then(|| (t * 10) as u16)
    }

    fn with_session<T>(&mut self, sample: impl FnOnce(&Session) -> io::Result<T>) -> io::Result<T> {
        if let Some((when, reason)) = &self.retry
            && Instant::now() < *when
        {
            return Err(io::Error::other(reason.clone()));
        }
        self.retry = None;
        let result = (|| {
            if self.session.is_none() {
                self.session = Some(Session::open()?);
            }
            sample(self.session.as_ref().unwrap())
        })();
        if let Err(e) = &result {
            self.session = None;
            self.retry = Some((Instant::now() + Duration::from_secs(5), e.to_string()));
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versioned_layouts_match_nvml_headers() {
        assert_eq!(size_of::<Memory>(), 24);
        assert_eq!(size_of::<Utilization>(), 8);
        assert_eq!(size_of::<FanSpeed>(), 12);
    }

    #[test]
    #[ignore = "requires an NVIDIA adapter supporting the four primary measurements"]
    fn read_nvidia_driver_without_admin() {
        let mut reader = Nvml::default();
        for _ in 0..2 {
            let temp = reader
                .temperature_tenths()
                .expect("direct NVML temperature");
            assert!((50..=1100).contains(&temp));
            println!("Direct GPU sensor {} tenths C", temp);
            let data = reader.read().unwrap();
            assert!(data.cpu.is_none() && data.fans.is_empty());
            println!("NVML {:?} {:?}", data.gpu.unwrap(), data.gpu_detail);
        }
    }
}
