//! Keep one login mechanism per user. Never edit the DeepCool entry.
mod task;
use crate::model::Source;
use std::{env, io, os::windows::ffi::OsStrExt, ptr::null_mut};
pub use task::{Upgrade, start_registered, upgrade_available, user_sid};
use windows_sys::{
    Win32::{Foundation::*, System::Registry::*},
    core::{PCWSTR, w},
};

const KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const NAME: PCWSTR = w!("CH270-Rust");

fn command() -> io::Result<Vec<u16>> {
    let mut entry = vec![b'"' as u16];
    entry.extend(env::current_exe()?.as_os_str().encode_wide());
    entry.extend("\" --tray\0".encode_utf16());
    Ok(entry)
}

fn entry(value: PCWSTR) -> Option<Vec<u16>> {
    let mut size = 0;
    unsafe {
        if RegGetValueW(
            HKEY_CURRENT_USER,
            KEY,
            value,
            RRF_RT_REG_SZ,
            null_mut(),
            null_mut(),
            &mut size,
        ) != ERROR_SUCCESS
            || !(4..=65536).contains(&size)
            || size % 2 != 0
        {
            return None;
        }
        let mut data = vec![0u16; size as usize / 2];
        if RegGetValueW(
            HKEY_CURRENT_USER,
            KEY,
            value,
            RRF_RT_REG_SZ,
            null_mut(),
            data.as_mut_ptr().cast(),
            &mut size,
        ) != ERROR_SUCCESS
        {
            return None;
        }
        data.truncate(size as usize / 2);
        Some(data)
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Login {
    #[default]
    Off,
    Standard,
    PawnIo,
}

#[derive(Default, Clone, Copy)]
pub struct State {
    pub login: Login,
    pub other: bool,
    pub vendor: bool,
}

impl State {
    pub fn enabled(self) -> bool {
        self.login != Login::Off
    }
}

pub fn preferred(source: Source, installed: bool) -> Login {
    if installed && matches!(source, Source::PawnIo | Source::Auto) {
        Login::PawnIo
    } else {
        Login::Standard
    }
}

pub fn state() -> State {
    let found = entry(NAME);
    let current = command().is_ok_and(|cmd| found.as_ref() == Some(&cmd));
    let task = task::state().unwrap_or(task::State::None);
    let login = if task == task::State::Current {
        Login::PawnIo
    } else if current {
        Login::Standard
    } else {
        Login::Off
    };
    State {
        login,
        other: (found.is_some() && !current) || task == task::State::Other,
        vendor: vendor_enabled(),
    }
}

pub fn needs_admin(next: Login) -> io::Result<bool> {
    Ok(next == Login::PawnIo || task::state()? != task::State::None)
}

pub fn vendor_enabled() -> bool {
    entry(w!("DeepCool")).is_some()
}

fn set_run(enable: bool) -> io::Result<()> {
    let code = if enable {
        let entry = command()?;
        unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                KEY,
                NAME,
                REG_SZ,
                entry.as_ptr().cast(),
                (entry.len() * 2) as u32,
            )
        }
    } else {
        unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, KEY, NAME) }
    };
    if code == ERROR_SUCCESS || (!enable && code == ERROR_FILE_NOT_FOUND) {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(code as i32))
    }
}

pub fn set(next: Login) -> io::Result<()> {
    let privileged = needs_admin(next)?;
    if privileged && !crate::win::elevated() {
        return Err(io::Error::other("更改 PawnIO 登录启动需要管理员授权"));
    }
    if next == Login::PawnIo {
        // Keep the working Run entry until Windows confirms the new task.
        task::enable()?;
        if task::state()? != task::State::Current {
            return Err(io::Error::other("无法确认管理员登录任务，已保留原启动项"));
        }
        set_run(false)?;
    } else {
        set_run(next == Login::Standard)?;
        if privileged {
            task::disable()?;
        }
    }
    if state().login != next {
        return Err(io::Error::other(
            "无法确认登录启动状态，请检查 Windows 任务计划程序",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn elevate_only_for_active_pawnio_installations() {
        for source in [Source::Auto, Source::PawnIo] {
            assert_eq!(preferred(source, true), Login::PawnIo);
            assert_eq!(preferred(source, false), Login::Standard);
        }
        for source in [Source::Hwinfo, Source::DeepCool] {
            assert_eq!(preferred(source, true), Login::Standard);
        }
    }
}
