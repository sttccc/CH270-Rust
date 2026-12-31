//! A manually opened, self-contained dialog. No commands go through the polling
//! collector, whose shutdown timeout can force it to exit during a device read.
use std::{
    io,
    os::windows::process::CommandExt,
    path::Path,
    process::{Command, Stdio},
};
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FanSession {
    Demo,
    Supervised,
}

impl FanSession {
    pub fn argument(self) -> &'static str {
        match self {
            Self::Demo => "--fan-demo",
            Self::Supervised => "--fan-test",
        }
    }

    fn authorize(self, elevated: bool) -> io::Result<()> {
        if self == Self::Supervised && !elevated {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "单路验证需要管理员权限。可用 ch270.exe --fan-demo 模拟试转。",
            ));
        }
        Ok(())
    }

    fn command(self, dir: &Path) -> Command {
        let mut cmd = Command::new(dir.join("ch270-sensors.exe"));
        cmd.current_dir(dir)
            .arg(self.argument())
            .creation_flags(CREATE_NO_WINDOW)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        cmd
    }

    /// The helper owns the session mutex, user confirmation, timer and recovery.
    /// Waiting does not tie the helper's lifetime to the main window.
    pub fn run(self) -> io::Result<()> {
        self.authorize(crate::win::elevated())?;
        let status = self.command(&crate::runtime::collector_dir()?).status()?;
        if !status.success() {
            return Err(io::Error::other(match self {
                Self::Demo => "模拟试转窗口异常退出",
                Self::Supervised => "单路验证窗口异常退出，请检查风扇控制状态",
            }));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fan_dialog_requires_elevation_for_real_mode_and_has_one_fixed_argument() {
        let dir = Path::new(r"C:\Example Path\sensors");
        assert_eq!(
            FanSession::Supervised.authorize(false).unwrap_err().kind(),
            io::ErrorKind::PermissionDenied
        );
        for (mode, admin, expected) in [
            (FanSession::Demo, false, "--fan-demo"),
            (FanSession::Demo, true, "--fan-demo"),
            (FanSession::Supervised, true, "--fan-test"),
        ] {
            mode.authorize(admin).unwrap();
            let cmd = mode.command(dir);
            assert_eq!(Path::new(cmd.get_program()), dir.join("ch270-sensors.exe"));
            assert_eq!(cmd.get_current_dir(), Some(dir));
            assert!(cmd.get_args().eq([std::ffi::OsStr::new(expected)]));
        }
    }
}
