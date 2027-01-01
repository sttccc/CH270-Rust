//! Materialize the embedded collector on demand. Elevated collection and
//! logon use Program Files, never a portable or per-user writable directory.
use std::{
    env, fs,
    io::{self, Write},
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Security::Cryptography::{BCRYPT_SHA256_ALG_HANDLE, BCryptHash},
    Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT,
    UI::Shell::{CSIDL_LOCAL_APPDATA, CSIDL_PROGRAM_FILES, SHGetFolderPathW},
};

fn folder(kind: u32) -> io::Result<PathBuf> {
    let mut path = [0u16; 260];
    let hr = unsafe { SHGetFolderPathW(null_mut(), kind as i32, null_mut(), 0, path.as_mut_ptr()) };
    let dir = PathBuf::from(crate::win::from_wide(&path));
    if hr != 0 || !dir.is_absolute() {
        return Err(io::Error::other("找不到 Windows 程序安装目录"));
    }
    Ok(dir)
}

pub(super) fn directory(sid: &str) -> io::Result<PathBuf> {
    Ok(folder(CSIDL_PROGRAM_FILES)?
        .join("CH270 Rust")
        .join(sid)
        .join(env!("CARGO_PKG_VERSION")))
}

pub(crate) fn check_dir(path: &Path) -> io::Result<()> {
    let metadata = fs::symlink_metadata(path)?;
    if !metadata.is_dir() || metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(io::Error::other("运行目录不是普通文件夹"));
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

pub fn sha256(bytes: &[u8]) -> io::Result<String> {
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
    use std::fmt::Write as _;
    let mut hex = String::with_capacity(64);
    for byte in digest {
        write!(&mut hex, "{byte:02X}").expect("writing to a String cannot fail");
    }
    Ok(hex)
}

// Create only. Do not overwrite a running binary, or follow an existing link.
pub(crate) fn place(path: &Path, bytes: &[u8]) -> io::Result<bool> {
    match fs::File::create_new(path) {
        Ok(mut file) => {
            let result = file.write_all(bytes).and_then(|()| file.sync_all());
            drop(file);
            if let Err(e) = result {
                let _ = fs::remove_file(path);
                return Err(e);
            }
            Ok(true)
        }
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
            let meta = fs::symlink_metadata(path)?;
            if meta.is_file()
                && meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0
                && meta.len() == bytes.len() as u64
                && fs::read(path)? == bytes
            {
                return Ok(false);
            }
            Err(io::Error::other(format!(
                "程序文件不匹配，请核对 {}",
                path.display()
            )))
        }
        Err(e) => Err(e),
    }
}

type Module = (&'static str, &'static str, &'static [u8]);
const MODULES: &[Module] = include!(concat!(env!("OUT_DIR"), "/collector.rs"));

/// Verify the resources without launching the collector or touching the device.
pub fn verify_bundle() -> io::Result<()> {
    if MODULES.is_empty() {
        return Err(io::Error::other(
            "缺少内置采集模块，请使用发布版或 build.ps1 构建",
        ));
    }
    for &(name, expected, bytes) in MODULES {
        if bytes.is_empty() || sha256(bytes)? != expected {
            return Err(io::Error::other(format!(
                "内置模块 {name} 校验失败，请重新下载"
            )));
        }
    }
    Ok(())
}

// A separate directory for each build keeps a running collector intact when
// a preview or a second build of this version is started concurrently.
fn deploy(parent: &Path) -> io::Result<PathBuf> {
    verify_bundle()?;
    let key = sha256(
        option_env!("CH270_SENSOR_HASHES")
            .unwrap_or_default()
            .as_bytes(),
    )?;
    let dir = parent.join(format!("sensors-{}", &key[..16]));
    create_dir(&dir)?;
    for entry in fs::read_dir(&dir)? {
        let name = entry?.file_name();
        if !MODULES.iter().any(|m| name == m.0) {
            return Err(io::Error::other("采集目录包含额外文件，已停止启动模块"));
        }
    }
    for &(name, _, bytes) in MODULES {
        place(&dir.join(name), bytes)?;
    }
    Ok(dir)
}

fn protected_dir(sid: &str) -> io::Result<PathBuf> {
    let root = folder(CSIDL_PROGRAM_FILES)?;
    check_dir(&root)?;
    let app = root.join("CH270 Rust");
    create_dir(&app)?;
    create_dir(&app.join(sid))?;
    let dir = directory(sid)?;
    create_dir(&dir)?;
    Ok(dir)
}

pub(crate) fn collector_dir() -> io::Result<PathBuf> {
    let parent = if crate::win::elevated() {
        protected_dir(&crate::startup::user_sid()?)?
    } else {
        let local = folder(CSIDL_LOCAL_APPDATA)?;
        check_dir(&local)?;
        let app = local.join("CH270-Rust");
        create_dir(&app)?;
        let dir = app.join(env!("CARGO_PKG_VERSION"));
        create_dir(&dir)?;
        dir
    };
    deploy(&parent)
}

pub(super) fn install(sid: &str) -> io::Result<PathBuf> {
    install_image(sid, &fs::read(env::current_exe()?)?)
}

pub(super) fn install_image(sid: &str, image: &[u8]) -> io::Result<PathBuf> {
    let dir = protected_dir(sid)?;
    deploy(&dir)?;
    let target = dir.join("ch270.exe");
    place(&target, image)?;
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

    #[test]
    fn deployed_modules_match_the_bundle_and_reject_unexpected_files() {
        if MODULES.is_empty() {
            // Plain cargo builds have no collector and must fail closed.
            assert!(verify_bundle().is_err());
            return;
        }
        let root = env::temp_dir().join(format!(
            "ch270-runtime-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&root).unwrap();
        let dir = deploy(&root).unwrap();
        assert_eq!(fs::read_dir(&dir).unwrap().count(), MODULES.len());
        for &(name, digest, _) in MODULES {
            assert_eq!(sha256(&fs::read(dir.join(name)).unwrap()).unwrap(), digest);
        }
        assert_eq!(deploy(&root).unwrap(), dir);
        let extra = dir.join("unexpected.txt");
        fs::write(&extra, b"unexpected").unwrap();
        assert!(deploy(&root).is_err());
        fs::remove_file(extra).unwrap();
        let helper = dir.join("ch270-sensors.exe");
        fs::write(&helper, b"modified").unwrap();
        assert!(deploy(&root).is_err());
        assert_eq!(fs::read(&helper).unwrap(), b"modified");
        fs::remove_file(&helper).unwrap();
        assert_eq!(deploy(&root).unwrap(), dir);
        for &(name, _, _) in MODULES {
            fs::remove_file(dir.join(name)).unwrap();
        }
        fs::remove_dir(dir).unwrap();
        fs::remove_dir(root).unwrap();
    }
}
