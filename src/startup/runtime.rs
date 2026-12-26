//! Never run an elevated logon task out of Downloads or another writable
//! portable folder. The build embeds the expected hashes of its runtime.
use std::{
    collections::BTreeMap,
    env, fs,
    io::{self, Write},
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Security::Cryptography::{BCRYPT_SHA256_ALG_HANDLE, BCryptHash},
    Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT,
    UI::Shell::{CSIDL_PROGRAM_FILES, SHGetFolderPathW},
};

fn program_files() -> io::Result<PathBuf> {
    let mut path = [0u16; 260];
    let hr = unsafe {
        SHGetFolderPathW(
            null_mut(),
            CSIDL_PROGRAM_FILES as i32,
            null_mut(),
            0,
            path.as_mut_ptr(),
        )
    };
    let dir = PathBuf::from(crate::win::from_wide(&path));
    if hr != 0 || !dir.is_absolute() {
        return Err(io::Error::other("找不到 Windows 程序安装目录"));
    }
    Ok(dir)
}

pub(super) fn directory(sid: &str) -> io::Result<PathBuf> {
    Ok(program_files()?
        .join("CH270 Rust")
        .join(sid)
        .join(env!("CARGO_PKG_VERSION")))
}

fn check_dir(path: &Path) -> io::Result<()> {
    let metadata = fs::symlink_metadata(path)?;
    if !metadata.is_dir() || metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(io::Error::other("自启动目录不是普通文件夹"));
    }
    Ok(())
}

fn create_dir(path: &Path) -> io::Result<()> {
    match fs::create_dir(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => check_dir(path),
        Err(e) => Err(e),
    }
}

fn sha256(bytes: &[u8]) -> io::Result<String> {
    let mut digest = [0u8; 32];
    let len = bytes.len().try_into().map_err(io::Error::other)?;
    let status = unsafe {
        BCryptHash(
            BCRYPT_SHA256_ALG_HANDLE,
            null(),
            0,
            bytes.as_ptr(),
            len,
            digest.as_mut_ptr(),
            digest.len() as u32,
        )
    };
    if status < 0 {
        return Err(io::Error::other("无法计算采集模块校验值"));
    }
    Ok(digest.iter().map(|b| format!("{b:02X}")).collect())
}

// Create only. Do not overwrite a running binary, or follow an existing link.
fn place(path: &Path, bytes: &[u8]) -> io::Result<()> {
    match fs::File::create_new(path) {
        Ok(mut file) => {
            file.write_all(bytes)?;
            file.sync_all()
        }
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
            let meta = fs::symlink_metadata(path)?;
            if meta.is_file()
                && meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0
                && fs::read(path)? == bytes
            {
                return Ok(());
            }
            Err(io::Error::other(format!(
                "自启动文件不匹配，请核对 {}",
                path.display()
            )))
        }
        Err(e) => Err(e),
    }
}

pub(super) fn install(sid: &str) -> io::Result<PathBuf> {
    let hashes: BTreeMap<String, String> =
        serde_json::from_str(option_env!("CH270_SENSOR_HASHES").ok_or_else(|| {
            io::Error::other("缺少采集模块校验清单，请使用完整发布包或 build.ps1 构建")
        })?)?;
    if !hashes.contains_key("ch270-sensors.exe")
        || !hashes.contains_key("LibreHardwareMonitorLib.dll")
    {
        return Err(io::Error::other("采集模块校验清单不完整"));
    }
    let exe = env::current_exe()?;
    let mut payload = Vec::new();
    for (file, digest) in hashes {
        if !file
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".-_".contains(&b))
            || !(file.ends_with(".dll") || file == "ch270-sensors.exe")
        {
            return Err(io::Error::other("无效的采集模块文件名"));
        }
        let bytes = fs::read(exe.with_file_name("sensors").join(&file))
            .map_err(|_| io::Error::other(format!("无法读取 sensors\\{file}，请完整解压")))?;
        if sha256(&bytes)? != digest {
            return Err(io::Error::other(format!(
                "采集模块 {file} 与本版不匹配，请重新解压"
            )));
        }
        payload.push((file, bytes));
    }
    let root = program_files()?;
    check_dir(&root)?;
    let app = root.join("CH270 Rust");
    create_dir(&app)?;
    create_dir(&app.join(sid))?;
    let dir = directory(sid)?;
    create_dir(&dir)?;
    let sensors = dir.join("sensors");
    create_dir(&sensors)?;
    for (file, bytes) in payload {
        place(&sensors.join(file), &bytes)?;
    }
    let target = dir.join("ch270.exe");
    place(&target, &fs::read(exe)?)?;
    Ok(target)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn package_verification_uses_windows_sha256() {
        assert_eq!(
            sha256(b"abc").unwrap(),
            "BA7816BF8F01CFEA414140DE5DAE2223B00361A396177A9CB410FF61F20015AD"
        );
    }
}
