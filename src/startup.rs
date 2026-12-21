//! Only access the current user's Run settings. Never edit the DeepCool entry.
use std::{env, io, os::windows::ffi::OsStrExt, ptr::null_mut};
use windows_sys::{
    Win32::{Foundation::*, System::Registry::*},
    core::{PCWSTR, w},
};

const KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const NAME: PCWSTR = w!("CH270-Rust");

fn exists(value: PCWSTR) -> bool {
    let mut size = 0;
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            KEY,
            value,
            RRF_RT_REG_SZ,
            null_mut(),
            null_mut(),
            &mut size,
        ) == ERROR_SUCCESS
            && size > 2
    }
}
pub fn enabled() -> bool {
    exists(NAME)
}
pub fn vendor_enabled() -> bool {
    exists(w!("DeepCool"))
}

pub fn set(enable: bool) -> io::Result<()> {
    let code = if enable {
        let mut entry = vec![b'"' as u16];
        entry.extend(env::current_exe()?.as_os_str().encode_wide());
        entry.extend("\" --tray\0".encode_utf16());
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
