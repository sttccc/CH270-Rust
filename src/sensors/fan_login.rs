//! The installation's opt-in is deliberately separate from the user's
//! editable profiles. Only the exact saved 4-lane profile can run unattended.
use super::manual_link::Profiles;
use crate::{model::Settings, runtime, startup, win};
use std::{
    env, fs,
    io::{self, Read, Write},
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
};
use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;

pub(crate) const MARKER: &str = "fan-login-v1.sha256";

#[derive(Debug, PartialEq, Eq, Clone, Copy, Default)]
pub enum FanLogin {
    #[default]
    Unavailable,
    Off,
    On,
    Changed,
}

fn location() -> io::Result<(PathBuf, PathBuf)> {
    if !win::elevated() || startup::state().login != startup::Login::PawnIo {
        return Err(io::Error::other("需要当前版本的 PawnIO 管理员登录任务。"));
    }
    let dir = runtime::directory(&startup::user_sid()?)?;
    if env::current_exe()? != dir.join("ch270.exe") {
        return Err(io::Error::other("请从已安装的 CH270 托盘中设置登录接管。"));
    }
    for p in dir.ancestors().take(4) {
        runtime::check_dir(p)?;
    }
    Ok((
        dir.join(MARKER),
        Settings::path()?.with_file_name("fan-control.json"),
    ))
}

fn read_regular(path: &Path, limit: u64) -> io::Result<Vec<u8>> {
    let meta = fs::symlink_metadata(path)?;
    if !meta.is_file()
        || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
        || meta.len() > limit
    {
        return Err(io::Error::other("登录调速文件类型或长度不符。"));
    }
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(limit + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 != meta.len() {
        return Err(io::Error::other("配置正在更改，请稍后再试。"));
    }
    Ok(bytes)
}

fn read_plan(path: &Path) -> io::Result<(Profiles, String)> {
    let bytes =
        read_regular(path, 16384).map_err(|_| io::Error::other("请先在 F7 保存四路自动曲线。"))?;
    let plans = Profiles::approved(&bytes)?;
    Ok((plans, runtime::sha256(&bytes)?))
}

fn verified(marker: &Path, path: &Path) -> io::Result<Profiles> {
    let pin = read_regular(marker, 64)?;
    let (plans, digest) = read_plan(path)?;
    if pin != digest.as_bytes() {
        return Err(io::Error::other(
            "已保存的曲线已更改。请在 F7 重新确认登录接管。",
        ));
    }
    Ok(plans)
}

/// An upgrade may preserve the original pin byte-for-byte. A missing pin
/// means "off", even if the saved profile itself would be valid.
pub(crate) fn upgrade_pin(dir: &Path, profile: &Path) -> io::Result<Option<Vec<u8>>> {
    let marker = dir.join(MARKER);
    let pin = match read_regular(&marker, 64) {
        Ok(pin) => pin,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    if pin != read_plan(profile)?.1.as_bytes() {
        return Err(io::Error::other(
            "登录曲线已变化，请先在旧版 F7 确认或关闭登录接管。",
        ));
    }
    Ok(Some(pin))
}

pub(super) fn approved() -> io::Result<Profiles> {
    let (marker, path) = location()?;
    verified(&marker, &path)
}

fn state(marker: &Path, path: &Path) -> FanLogin {
    match fs::symlink_metadata(marker) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => FanLogin::Off,
        Ok(_) if verified(marker, path).is_ok() => FanLogin::On,
        _ => FanLogin::Changed,
    }
}

fn set(marker: &Path, path: &Path, approved: Option<&Profiles>) -> io::Result<()> {
    let Some(approved) = approved else {
        return match fs::remove_file(marker) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            other => other,
        };
    };
    let (plans, digest) = read_plan(path)?;
    if &plans != approved {
        return Err(io::Error::other(
            "保存的曲线与本次确认内容不同，请重新核对后再启用登录接管。",
        ));
    }
    let tmp = marker.with_extension(format!("{}.tmp", std::process::id()));
    let mut f = fs::File::create_new(&tmp)?;
    let result = f.write_all(digest.as_bytes()).and_then(|()| f.sync_all());
    drop(f);
    if let Err(err) = result.and_then(|()| fs::rename(&tmp, marker)) {
        let _ = fs::remove_file(tmp);
        return Err(err);
    }
    verified(marker, path).map(|_| ())
}

impl FanLogin {
    pub fn current() -> Self {
        match location() {
            Ok((marker, path)) => state(&marker, &path),
            Err(_) => Self::Unavailable,
        }
    }
    pub fn set(enabled: bool) -> io::Result<()> {
        if enabled {
            return Err(io::Error::other("请核对四路自动曲线并确认登录接管。"));
        }
        let (marker, path) = location()?;
        set(&marker, &path, None)
    }
    pub fn approve(plans: &Profiles) -> io::Result<()> {
        let (marker, path) = location()?;
        set(&marker, &path, Some(plans))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn require_separate_opt_in_and_exact_saved_auto_profile() {
        let dir = env::temp_dir().join(format!(
            "ch270-login-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&dir).unwrap();
        let marker = dir.join(MARKER);
        let profile = dir.join("fan-control.json");
        let plans = Profiles::default();
        let bytes = serde_json::to_vec(&plans).unwrap();
        fs::write(dir.join("manual-curves.json"), &bytes).unwrap();
        assert!(set(&marker, &profile, Some(&plans)).is_err());
        fs::write(&profile, &bytes).unwrap();
        assert_eq!(state(&marker, &profile), FanLogin::Off);
        assert_eq!(upgrade_pin(&dir, &profile).unwrap(), None);
        assert!(verified(&marker, &profile).is_err());
        let mut different = plans.clone();
        different.response[0].window = 7;
        assert!(set(&marker, &profile, Some(&different)).is_err());
        different.response = plans.response;
        different.source[3] = super::super::FanInput::Cpu;
        assert!(set(&marker, &profile, Some(&different)).is_err());
        assert!(!marker.exists());
        set(&marker, &profile, Some(&plans)).unwrap();
        assert_eq!(state(&marker, &profile), FanLogin::On);
        assert_eq!(verified(&marker, &profile).unwrap(), Profiles::default());
        assert_eq!(
            upgrade_pin(&dir, &profile).unwrap(),
            Some(fs::read(&marker).unwrap())
        );
        let mut data: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        // Opening a pinned pre-response file must not rewrite its bytes. An
        // explicit response edit, just like a point edit, invalidates the pin.
        let mut legacy = data.clone();
        legacy.as_object_mut().unwrap().remove("response");
        let old_bytes = serde_json::to_vec(&legacy).unwrap();
        fs::write(&profile, &old_bytes).unwrap();
        set(&marker, &profile, Some(&plans)).unwrap();
        assert_eq!(verified(&marker, &profile).unwrap(), plans);
        assert_eq!(fs::read(&profile).unwrap(), old_bytes);
        fs::write(&profile, &bytes).unwrap();
        set(&marker, &profile, Some(&plans)).unwrap();
        let mut changed = data.clone();
        changed["response"][2]["band"] = serde_json::json!(1);
        fs::write(&profile, serde_json::to_vec(&changed).unwrap()).unwrap();
        assert!(upgrade_pin(&dir, &profile).is_err());
        assert_eq!(state(&marker, &profile), FanLogin::Changed);
        data["minimum"][0] = serde_json::json!(90);
        fs::write(&profile, serde_json::to_vec(&data).unwrap()).unwrap();
        assert_eq!(state(&marker, &profile), FanLogin::Changed);
        assert!(verified(&marker, &profile).is_err());
        let old_marker = fs::read(&marker).unwrap();
        assert!(set(&marker, &profile, Some(&plans)).is_err());
        assert_eq!(fs::read(&marker).unwrap(), old_marker);
        let saved = serde_json::from_value(data.clone()).unwrap();
        set(&marker, &profile, Some(&saved)).unwrap();
        data["sys_fan4"][1]["duty"] = serde_json::json!(1);
        fs::write(&profile, serde_json::to_vec(&data).unwrap()).unwrap();
        assert!(set(&marker, &profile, Some(&saved)).is_err());
        fs::write(&profile, b"{}").unwrap();
        assert!(verified(&marker, &profile).is_err());
        fs::remove_file(&profile).unwrap();
        assert_eq!(state(&marker, &profile), FanLogin::Changed);
        set(&marker, &profile, None).unwrap();
        assert_eq!(state(&marker, &profile), FanLogin::Off);
        fs::remove_file(dir.join("manual-curves.json")).unwrap();
        fs::remove_dir(dir).unwrap();
    }
}
