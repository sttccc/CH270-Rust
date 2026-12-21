//! Only access the current user's Run settings. Never edit the DeepCool entry.
use std::{env, io, os::windows::ffi::OsStrExt, ptr::null_mut};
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
pub fn enabled() -> bool {
    command().is_ok_and(|cmd| entry(NAME).as_ref() == Some(&cmd))
}
pub fn other_copy_enabled() -> bool {
    entry(NAME).is_some() && !enabled()
}
pub fn vendor_enabled() -> bool {
    entry(w!("DeepCool")).is_some()
}

pub fn set(enable: bool) -> io::Result<()> {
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
