//! One visible interactive logon task per Windows user, no password or service.
mod upgrade;
use crate::runtime;
use std::{
    io,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    path::Path,
    ptr::null_mut,
};
pub use upgrade::{Upgrade, upgrade_available};
use windows::{
    Win32::System::{Com::*, TaskScheduler::*, Variant::VARIANT},
    core::BSTR,
};
use windows_sys::Win32::{
    Foundation::LocalFree,
    Security::{
        Authorization::ConvertSidToStringSidW, GetTokenInformation, TOKEN_QUERY, TOKEN_USER,
        TokenUser,
    },
    System::Threading::{GetCurrentProcess, OpenProcessToken},
};

pub fn user_sid() -> io::Result<String> {
    unsafe {
        let mut token = null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return Err(io::Error::last_os_error());
        }
        let token = OwnedHandle::from_raw_handle(token);
        let mut data = [0usize; 64];
        let mut size = 0;
        if GetTokenInformation(
            token.as_raw_handle(),
            TokenUser,
            data.as_mut_ptr().cast(),
            size_of_val(&data) as u32,
            &mut size,
        ) == 0
        {
            return Err(io::Error::last_os_error());
        }
        let user = &*data.as_ptr().cast::<TOKEN_USER>();
        let mut raw = null_mut();
        if ConvertSidToStringSidW(user.User.Sid, &mut raw) == 0 {
            return Err(io::Error::last_os_error());
        }
        let sid = windows::core::PCWSTR(raw).to_string();
        LocalFree(raw.cast());
        sid.map_err(io::Error::other)
    }
}

const OWNER: &str = "CH270-Rust.PawnIO.Logon";

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn xml(sid: &str, exe: &Path) -> String {
    let path = escape(&exe.to_string_lossy());
    let dir = escape(&exe.parent().unwrap().to_string_lossy());
    format!(
        r#"<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo>
    <Author>CH270 Rust</Author>
    <Description>CH270 DIGITAL 数显底座 · PawnIO 登录启动。可在 CH270 中取消登录时自动启动。</Description>
    <Source>{OWNER}</Source>
  </RegistrationInfo>
  <Triggers><LogonTrigger><UserId>{sid}</UserId><Delay>PT5S</Delay></LogonTrigger></Triggers>
  <Principals><Principal id="User"><UserId>{sid}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>HighestAvailable</RunLevel></Principal></Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <StartWhenAvailable>true</StartWhenAvailable>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
  </Settings>
  <Actions Context="User"><Exec><Command>{path}</Command><Arguments>--tray</Arguments><WorkingDirectory>{dir}</WorkingDirectory></Exec></Actions>
</Task>"#
    )
}

fn com_error(err: windows::core::Error) -> io::Error {
    io::Error::other(format!("Windows 任务计划程序错误 {err}"))
}

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}

struct Scheduler {
    root: ITaskFolder,
    name: BSTR,
    // Release COM objects before decrementing the apartment count.
    _apartment: Apartment,
}

impl Scheduler {
    fn connect(sid: &str) -> io::Result<Self> {
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED)
                .ok()
                .map_err(com_error)?;
            let apartment = Apartment;
            let service: ITaskService =
                CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER).map_err(com_error)?;
            let empty = VARIANT::default();
            service
                .Connect(&empty, &empty, &empty, &empty)
                .map_err(com_error)?;
            let root = service.GetFolder(&BSTR::from("\\")).map_err(com_error)?;
            Ok(Self {
                root,
                name: BSTR::from(format!("CH270-Rust-{sid}").as_str()),
                _apartment: apartment,
            })
        }
    }

    fn existing(&self) -> io::Result<Option<(String, bool)>> {
        unsafe {
            let task = match self.root.GetTask(&self.name) {
                Ok(task) => task,
                Err(e) if e.code().0 as u32 == 0x80070002 => return Ok(None),
                Err(e) => return Err(com_error(e)),
            };
            let text = task.Xml().map_err(com_error)?.to_string();
            if !text.contains(&format!("<Source>{OWNER}</Source>")) {
                return Err(io::Error::other(
                    "登录任务名称被其他程序占用，未修改已有任务",
                ));
            }
            Ok(Some((text, task.Enabled().map_err(com_error)?.0 != 0)))
        }
    }

    fn register(&self, task: &str, flags: i32) -> io::Result<()> {
        let empty = VARIANT::default();
        unsafe {
            match self.root.RegisterTask(
                &self.name,
                &BSTR::from(task),
                flags,
                &empty,
                &empty,
                TASK_LOGON_INTERACTIVE_TOKEN,
                &empty,
            ) {
                Ok(_) => {}
                // Validation returns S_OK with a null IRegisteredTask. The
                // generated binding reports that null object as Error(S_OK).
                Err(e) if flags == TASK_VALIDATE_ONLY.0 && e.code().0 == 0 => {}
                Err(e) => return Err(com_error(e)),
            }
        }
        Ok(())
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum State {
    None,
    Current,
    Other,
}

pub(super) fn state() -> io::Result<State> {
    let sid = user_sid()?;
    let scheduler = Scheduler::connect(&sid)?;
    let Some((text, enabled)) = scheduler.existing()? else {
        return Ok(State::None);
    };
    let exe = runtime::directory(&sid)?.join("ch270.exe");
    let cmd = format!("<Command>{}</Command>", escape(&exe.to_string_lossy()));
    Ok(
        if enabled
            && text.contains(&cmd)
            && exe.is_file()
            && text.contains("<Arguments>--tray</Arguments>")
            && text.contains("<RunLevel>HighestAvailable</RunLevel>")
        {
            State::Current
        } else {
            State::Other
        },
    )
}

pub(super) fn enable() -> io::Result<()> {
    let sid = user_sid()?;
    let scheduler = Scheduler::connect(&sid)?;
    let flags = if scheduler.existing()?.is_some() {
        TASK_UPDATE
    } else {
        TASK_CREATE
    };
    let path = runtime::install(&sid)?;
    scheduler.register(&xml(&sid, &path), flags.0)
}

/// Start the same protected copy that will be used on subsequent logins.
pub fn start_registered() -> io::Result<()> {
    if !crate::win::elevated() || state()? != State::Current {
        return Err(io::Error::other("请先启用当前版本的 PawnIO 登录任务"));
    }
    let scheduler = Scheduler::connect(&user_sid()?)?;
    unsafe {
        let task = scheduler.root.GetTask(&scheduler.name).map_err(com_error)?;
        task.Run(&VARIANT::default()).map_err(com_error)?;
    }
    Ok(())
}

pub(super) fn disable() -> io::Result<()> {
    let sid = user_sid()?;
    let scheduler = Scheduler::connect(&sid)?;
    if scheduler.existing()?.is_some() {
        unsafe {
            scheduler
                .root
                .DeleteTask(&scheduler.name, 0)
                .map_err(com_error)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn login_xml_is_interactive_scoped_and_uses_only_tray_argument() {
        let task = xml(
            "S-1-5-21-111-112-113-1001",
            Path::new(r"C:\Program Files\A&B\ch270.exe"),
        );
        assert_eq!(
            task.matches("<UserId>S-1-5-21-111-112-113-1001</UserId>")
                .count(),
            2
        );
        assert!(task.contains(r"<Command>C:\Program Files\A&amp;B\ch270.exe</Command>"));
        assert!(task.contains("<LogonType>InteractiveToken</LogonType>"));
        assert!(task.contains("<RunLevel>HighestAvailable</RunLevel>"));
        assert!(task.contains("<Arguments>--tray</Arguments>"));
        assert!(task.contains("<ExecutionTimeLimit>PT0S</ExecutionTimeLimit>"));
    }

    #[test]
    #[ignore = "read-only Task Scheduler schema validation on Windows"]
    fn validate_task_without_registration() {
        let sid = user_sid().unwrap();
        let scheduler = Scheduler::connect(&sid).unwrap();
        let original = scheduler.existing().unwrap();
        let path = runtime::directory(&sid).unwrap().join("ch270.exe");
        scheduler
            .register(&xml(&sid, &path), TASK_VALIDATE_ONLY.0)
            .unwrap();
        assert_eq!(scheduler.existing().unwrap(), original);
    }
}
