//! Manually opened dialogs. No commands go through the polling
//! collector, whose shutdown timeout can force it to exit during a device read.
use super::FanFrame;
use crate::{curves::Curves, model::Settings};
use std::{
    io,
    os::windows::process::CommandExt,
    path::Path,
    process::{Command, Stdio},
};
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicU32, Ordering},
    },
    time::{Duration, Instant},
};
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

/// One-way, best-effort observation of a single dialog. Dropping a frame
/// must always be preferable to delaying a control response for the UI.
#[derive(Default)]
struct Observed {
    pid: AtomicU32,
    frame: Mutex<Option<(Instant, FanFrame)>>,
}

#[derive(Clone, Default)]
pub struct FanMonitor(Arc<Observed>);

pub(super) struct Attached<'a>(&'a FanMonitor);

impl Drop for Attached<'_> {
    fn drop(&mut self) {
        self.0.0.pid.store(0, Ordering::Release);
        self.0.update(None);
    }
}

impl FanMonitor {
    pub(super) fn attach(&self, pid: u32) -> Attached<'_> {
        self.0.pid.store(pid, Ordering::Release);
        Attached(self)
    }
    pub fn pid(&self) -> u32 {
        self.0.pid.load(Ordering::Acquire)
    }
    pub(super) fn update(&self, frame: Option<FanFrame>) {
        if let Ok(mut current) = self.0.frame.try_lock() {
            *current = frame.map(|v| (Instant::now(), v));
        }
    }
    pub fn frame(&self) -> Option<FanFrame> {
        let (at, frame) = (*self.0.frame.try_lock().ok()?)?;
        (self.pid() != 0 && at.elapsed() < Duration::from_secs(3)).then_some(frame)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FanSession {
    Demo,
    Supervised,
    CurveDemo,
    Curve,
    ManualDemo,
    Manual,
    AutoDemo,
    Auto,
}

// Only an absent profile is eligible for the explicitly labelled, one-off
// preset. Never substitute it for an invalid or partly populated saved profile.
fn disk_profile(bytes: &[u8]) -> io::Result<Option<Curves>> {
    let saved = Settings::decode(bytes)?.curves;
    let root = serde_json::from_slice::<serde_json::Value>(bytes)?;
    if !root.is_object() {
        return Err(io::Error::other("配置格式错误。"));
    }
    let Some(raw) = root.get("curves") else {
        return Ok(None);
    };
    if *raw != serde_json::to_value(&saved)? {
        return Err(io::Error::other("曲线配置不完整，请先在 F7 核对并保存。"));
    }
    Ok(Some(saved))
}

fn saved_profile() -> io::Result<Option<Curves>> {
    match std::fs::read(Settings::path()?) {
        Ok(bytes) => disk_profile(&bytes),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

impl FanSession {
    pub const ALL: [Self; 8] = [
        Self::Demo,
        Self::Supervised,
        Self::CurveDemo,
        Self::Curve,
        Self::ManualDemo,
        Self::Manual,
        Self::AutoDemo,
        Self::Auto,
    ];

    pub fn argument(self) -> &'static str {
        match self {
            Self::Demo => "--fan-demo",
            Self::Supervised => "--fan-test",
            Self::CurveDemo => "--fan-curve-demo",
            Self::Curve => "--fan-curve",
            Self::ManualDemo => "--fan-manual-demo",
            Self::Manual => "--fan-manual",
            Self::AutoDemo => "--fan-auto-demo",
            Self::Auto => "--fan-auto",
        }
    }

    fn uses_curve(self) -> bool {
        matches!(self, Self::CurveDemo | Self::Curve)
    }

    fn multi(self) -> bool {
        matches!(
            self,
            Self::ManualDemo | Self::Manual | Self::AutoDemo | Self::Auto
        )
    }

    fn authorize(self, elevated: bool) -> io::Result<()> {
        if matches!(
            self,
            Self::Supervised | Self::Curve | Self::Manual | Self::Auto
        ) && !elevated
        {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                if self == Self::Auto {
                    "自动调速需要管理员权限。可用 ch270.exe --fan-auto-demo 离线演练。"
                } else if self.multi() {
                    "手动调速需要管理员权限。可用 ch270.exe --fan-manual-demo 离线演练。"
                } else if self.uses_curve() {
                    "风扇接管需要管理员权限。可用 ch270.exe --fan-curve-demo 模拟接管。"
                } else {
                    "单路验证需要管理员权限。可用 ch270.exe --fan-demo 模拟试转。"
                },
            ));
        }
        Ok(())
    }

    fn validate(self, profile: Option<&Curves>) -> io::Result<()> {
        if self.uses_curve() != profile.is_some() || profile.is_some_and(|c| !c.valid()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "曲线无效或与验证模式不匹配，请检查温度节点和百分比。",
            ));
        }
        Ok(())
    }

    fn command(self, dir: &Path) -> Command {
        let mut cmd = Command::new(dir.join("ch270-sensors.exe"));
        cmd.current_dir(dir)
            .arg(self.argument())
            .creation_flags(CREATE_NO_WINDOW)
            .stderr(Stdio::null());
        if self.uses_curve() || self.multi() {
            cmd.stdin(Stdio::piped()).stdout(Stdio::piped());
        } else {
            cmd.stdin(Stdio::null()).stdout(Stdio::null());
        }
        cmd
    }

    /// Background control is confined to a verified installation and exact
    /// approved curves. The separate simulation route can only start a demo.
    pub fn run_login(self, monitor: &FanMonitor) -> io::Result<()> {
        let demo = self == Self::AutoDemo;
        if self != Self::Auto && !demo {
            return Err(io::Error::other("登录调速只支持自动曲线。"));
        }
        self.authorize(crate::win::elevated())?;
        let plans = if demo {
            super::manual_link::Profiles::default()
        } else {
            super::fan_login::approved()?
        };
        let cmd = self.command(&crate::runtime::collector_dir()?);
        super::manual_link::run(cmd, demo, monitor, Some(plans))
    }

    /// A standalone session never starts a controller, USB worker or tray.
    pub fn run(self) -> io::Result<()> {
        self.authorize(crate::win::elevated())?;
        let monitor = FanMonitor::default();
        if !self.uses_curve() {
            return self.launch(None, false, &monitor);
        }
        match saved_profile().map_err(|e| io::Error::other(format!("读取曲线失败。{e}")))? {
            Some(profile) => self.launch(Some(&profile), false, &monitor),
            None => self.launch(Some(&Curves::default()), true, &monitor),
        }
    }

    /// F7 real sessions only accept a complete, saved editor snapshot.
    pub fn run_with_profile(
        self,
        profile: Option<&Curves>,
        monitor: &FanMonitor,
    ) -> io::Result<()> {
        self.authorize(crate::win::elevated())?;
        if self == Self::Curve && saved_profile()?.as_ref() != profile {
            return Err(io::Error::other(
                "曲线未保存或已变更，请在 F7 核对并保存后再接管。",
            ));
        }
        self.launch(profile, false, monitor)
    }

    fn launch(
        self,
        profile: Option<&Curves>,
        builtin: bool,
        monitor: &FanMonitor,
    ) -> io::Result<()> {
        self.validate(profile)?;
        let mut cmd = self.command(&crate::runtime::collector_dir()?);
        if self.multi() {
            return super::manual_link::run(
                cmd,
                matches!(self, Self::ManualDemo | Self::AutoDemo),
                monitor,
                None,
            );
        }
        if let Some(curves) = profile {
            return super::curve_link::run(cmd, self == Self::CurveDemo, curves, builtin, monitor);
        }
        let mut child = cmd.spawn()?;
        let _attached = monitor.attach(child.id());
        let status = child.wait()?;
        if !status.success() {
            return Err(io::Error::other(if self == Self::Demo {
                "模拟试转窗口异常退出"
            } else {
                "单路验证窗口异常退出，请检查风扇控制状态"
            }));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn observer_expires_and_never_delays_the_session() {
        let m = FanMonitor::default();
        let frame = FanFrame {
            cpu: 450,
            gpu: None,
            lanes: [None; 4],
        };
        {
            let _attached = m.attach(37);
            assert_eq!(m.pid(), 37);
            let held = m.0.frame.lock().unwrap();
            m.update(Some(frame)); // GUI holds a lock, skip this notification
            drop(held);
            assert_eq!(m.frame(), None);
            m.update(Some(frame));
            assert_eq!(m.frame(), Some(frame));
            *m.0.frame.lock().unwrap() = Some((Instant::now() - Duration::from_secs(4), frame));
            assert_eq!(m.frame(), None);
            m.update(Some(frame));
        }
        assert_eq!(m.pid(), 0);
        assert_eq!(m.frame(), None);
    }

    #[test]
    fn fan_dialog_requires_elevation_for_real_mode_and_has_one_fixed_argument() {
        let dir = Path::new(r"C:\Example Path\sensors");
        for mode in [
            FanSession::Supervised,
            FanSession::Curve,
            FanSession::Manual,
            FanSession::Auto,
        ] {
            assert_eq!(
                mode.authorize(false).unwrap_err().kind(),
                io::ErrorKind::PermissionDenied
            );
        }
        for (mode, admin, expected) in [
            (FanSession::Demo, false, "--fan-demo"),
            (FanSession::Demo, true, "--fan-demo"),
            (FanSession::Supervised, true, "--fan-test"),
            (FanSession::CurveDemo, false, "--fan-curve-demo"),
            (FanSession::CurveDemo, true, "--fan-curve-demo"),
            (FanSession::Curve, true, "--fan-curve"),
            (FanSession::ManualDemo, false, "--fan-manual-demo"),
            (FanSession::ManualDemo, true, "--fan-manual-demo"),
            (FanSession::Manual, true, "--fan-manual"),
            (FanSession::AutoDemo, false, "--fan-auto-demo"),
            (FanSession::AutoDemo, true, "--fan-auto-demo"),
            (FanSession::Auto, true, "--fan-auto"),
        ] {
            mode.authorize(admin).unwrap();
            let cmd = mode.command(dir);
            assert_eq!(Path::new(cmd.get_program()), dir.join("ch270-sensors.exe"));
            assert_eq!(cmd.get_current_dir(), Some(dir));
            assert!(cmd.get_args().eq([std::ffi::OsStr::new(expected)]));
        }
    }

    #[test]
    fn only_absent_profiles_can_offer_the_one_off_preset() {
        assert!(disk_profile(br#"{}"#).unwrap().is_none());
        assert!(disk_profile(br#"{"fan":"System 2"}"#).unwrap().is_none());
        for broken in [
            r#"{"curves":{"mode":"mix"}}"#,
            r#"{"curves":null}"#,
            "[]",
            "",
        ] {
            assert!(disk_profile(broken.as_bytes()).is_err(), "{broken}");
        }
        let mut s = Settings::default();
        s.curves.fixed = 72;
        let bytes = serde_json::to_vec(&s).unwrap();
        assert_eq!(disk_profile(&bytes).unwrap(), Some(s.curves));
    }

    #[test]
    fn curve_modes_require_a_valid_profile_and_pulse_modes_accept_none() {
        let valid = Curves::default();
        let mut invalid = valid.clone();
        invalid.cpu.clear();
        for mode in [FanSession::Curve, FanSession::CurveDemo] {
            assert!(mode.validate(None).is_err());
            assert!(mode.validate(Some(&invalid)).is_err());
            mode.validate(Some(&valid)).unwrap();
        }
        for mode in [
            FanSession::Demo,
            FanSession::Supervised,
            FanSession::ManualDemo,
            FanSession::AutoDemo,
            FanSession::Manual,
            FanSession::Auto,
        ] {
            mode.validate(None).unwrap();
            assert!(mode.validate(Some(&valid)).is_err());
        }
    }
}
