//! Explicit, side-by-side upgrade of an existing protected login task.
//! Never use a caller-supplied path, arbitrary task XML or a new fan opt-in.
use super::*;
use crate::{model::Settings, sensors::fan_login, win};
use std::{env, fs, os::windows::fs::MetadataExt, path::PathBuf, thread, time::Duration};
use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;

const VERSION: &str = env!("CARGO_PKG_VERSION");

fn number(s: &str) -> Option<[u32; 3]> {
    let mut parts = s.split('.');
    let mut out = [0; 3];
    for n in &mut out {
        let part = parts.next()?;
        *n = part.parse().ok()?;
        if n.to_string() != part {
            return None;
        }
    }
    parts.next().is_none().then_some(out)
}

fn supported(version: &str) -> bool {
    let Some(to) = number(VERSION) else {
        return false;
    };
    if version == "0.6.6-alpha.1" {
        return to >= [0, 6, 6];
    }
    number(version).is_some_and(|v| v >= [0, 6, 4] && v < to)
}

fn account_name() -> Option<String> {
    use windows_sys::Win32::Security::Authentication::Identity::{
        GetUserNameExW, NameSamCompatible,
    };
    let mut buf = [0u16; 512];
    let mut len = buf.len() as u32;
    unsafe { GetUserNameExW(NameSamCompatible, buf.as_mut_ptr(), &mut len) }
        .then(|| win::from_wide(&buf))
}

fn user_matches(text: &str, sid: &str, name: Option<&str>) -> bool {
    // Windows commonly normalizes just the logon trigger to DOMAIN\user.
    let user = |tag: &str| {
        let (_, content) = text.split_once(&format!("<{tag}>"))?;
        let (content, _) = content.split_once(&format!("</{tag}>"))?;
        content
            .split_once("<UserId>")?
            .1
            .split_once("</UserId>")
            .map(|(v, _)| v)
    };
    user("Principals") == Some(sid)
        && user("LogonTrigger").is_some_and(|v| {
            v == sid
                || name
                    .is_some_and(|name| !name.is_empty() && v.eq_ignore_ascii_case(&escape(name)))
        })
}

// The scheduler supplies canonical XML. Match one exact, supported action
// and one user, then reconstruct paths under Program Files independently.
fn protected_action(
    text: &str,
    sid: &str,
    root: &Path,
    account: Option<&str>,
    accepts: fn(&str) -> bool,
) -> Option<PathBuf> {
    let (_, cmd) = text.split_once("<Command>")?;
    let (cmd, _) = cmd.split_once("</Command>")?;
    let version = Path::new(cmd).parent()?.file_name()?.to_str()?;
    if !accepts(version) {
        return None;
    }
    let dir = root.join(version);
    let exe = dir.join("ch270.exe");
    if cmd != escape(&exe.to_string_lossy())
        || !text.contains(&format!(
            "<WorkingDirectory>{}</WorkingDirectory>",
            escape(&dir.to_string_lossy())
        ))
        || !text.contains(&format!("<Source>{OWNER}</Source>"))
        || !text.contains("<LogonType>InteractiveToken</LogonType>")
        || !text.contains("<RunLevel>HighestAvailable</RunLevel>")
        || !text.contains("<Arguments>--tray</Arguments>")
        || !user_matches(text, sid, account)
        || !text.contains("<Delay>PT5S</Delay>")
        || text.matches("Trigger>").count() != 2
        || text.matches("<Principal ").count() != 1
        || text.matches("<UserId>").count() != 2
        || [
            "<Actions",
            "<Exec>",
            "<Arguments>",
            "<Command>",
            "<WorkingDirectory>",
            "<LogonTrigger>",
        ]
        .iter()
        .any(|s| text.matches(s).count() != 1)
        || ["<ComHandler", "<ShowMessage", "<SendEmail"]
            .iter()
            .any(|s| text.contains(s))
    {
        return None;
    }
    Some(exe)
}

fn previous(text: &str, sid: &str, root: &Path, account: Option<&str>) -> Option<PathBuf> {
    protected_action(text, sid, root, account, supported)
}

fn find(scheduler: &Scheduler, sid: &str) -> io::Result<Option<(String, PathBuf)>> {
    if super::super::entry(super::super::NAME).is_some() {
        return Ok(None);
    }
    let Some((text, true)) = scheduler.existing()? else {
        return Ok(None);
    };
    let root = runtime::directory(sid)?;
    Ok(previous(
        &text,
        sid,
        root.parent().unwrap(),
        account_name().as_deref(),
    )
    .map(|exe| (text, exe)))
}

pub fn upgrade_available() -> bool {
    let Ok(sid) = user_sid() else { return false };
    Scheduler::connect(&sid)
        .and_then(|s| find(&s, &sid))
        .is_ok_and(|v| v.is_some())
}

fn checked_file(path: &Path, limit: u64) -> io::Result<Vec<u8>> {
    let m = fs::symlink_metadata(path)?;
    if !m.is_file()
        || m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
        || m.len() == 0
        || m.len() > limit
    {
        return Err(io::Error::other("升级文件类型或长度异常"));
    }
    fs::read(path)
}

fn check_hash(bytes: &[u8], manifest: &[u8]) -> io::Result<()> {
    let expected = format!("{}  ch270.exe", runtime::sha256(bytes)?);
    if !std::str::from_utf8(manifest).is_ok_and(|s| s.trim_end().eq_ignore_ascii_case(&expected)) {
        return Err(io::Error::other("主程序校验失败，请重新获取完整压缩包。"));
    }
    Ok(())
}

pub struct Upgrade {
    sid: String,
    scheduler: Scheduler,
    original: String,
    old: PathBuf,
    new: PathBuf,
    digest: String,
    profile: PathBuf,
    approval: Option<Vec<u8>>,
}

impl Upgrade {
    /// Hint for an unelevated launch when the scheduler hides the task.
    /// Never use the window title to select the source of an upgrade.
    pub fn installed_candidate(version: &str) -> bool {
        if !supported(version) {
            return false;
        }
        let Ok(dir) = user_sid().and_then(|sid| runtime::directory(&sid)) else {
            return false;
        };
        let candidate = dir.with_file_name(version);
        candidate
            .ancestors()
            .take(4)
            .all(|p| runtime::check_dir(p).is_ok())
            && candidate.join("ch270.exe").is_file()
    }

    pub fn previous_exe(&self) -> &Path {
        &self.old
    }
    pub fn installed_exe(&self) -> &Path {
        &self.new
    }
    pub fn approved(&self) -> bool {
        self.approval.is_some()
    }

    /// Complete all fallible packaging checks while the old controller runs.
    pub fn prepare() -> io::Result<Self> {
        if !win::elevated() || !crate::sensors::pawnio_installed() {
            return Err(io::Error::other(
                "更新登录任务需要当前用户的管理员权限和 PawnIO。",
            ));
        }
        let sid = user_sid()?;
        let scheduler = Scheduler::connect(&sid)?;
        let (original, old) = find(&scheduler, &sid)?.ok_or_else(|| {
            io::Error::other("未找到可升级的旧版 PawnIO 登录任务，未修改启动项。")
        })?;
        for dir in old.ancestors().skip(1).take(4) {
            runtime::check_dir(dir)?;
        }
        checked_file(&old, 128 << 20)?;
        Settings::load()?;
        let profile = Settings::path()?.with_file_name("fan-control.json");
        let approval = fan_login::upgrade_pin(old.parent().unwrap(), &profile)?;
        let exe = env::current_exe()?;
        let image = checked_file(&exe, 128 << 20)?;
        let manifest = checked_file(&exe.with_file_name("ch270.exe.sha256"), 512)
            .map_err(|_| io::Error::other("缺少 ch270.exe.sha256，请完整解压新版 ZIP。"))?;
        check_hash(&image, &manifest)?;
        let new = runtime::install_image(&sid, &image)?;
        scheduler.register(&xml(&sid, &new), TASK_VALIDATE_ONLY.0)?;
        let plan = Self {
            sid,
            scheduler,
            original,
            old,
            new,
            profile,
            approval,
            digest: runtime::sha256(&image)?,
        };
        plan.recheck()?;
        Ok(plan)
    }

    pub fn recheck(&self) -> io::Result<()> {
        let old = self.old.parent().unwrap();
        let new = self.new.parent().unwrap();
        for p in [old, new] {
            runtime::check_dir(p)?;
        }
        let pending = fan_login::upgrade_pin(new, &self.profile)?;
        if (pending.is_some() && pending != self.approval)
            || fan_login::upgrade_pin(old, &self.profile)? != self.approval
            || !find(&self.scheduler, &self.sid)?.is_some_and(|(t, _)| t == self.original)
            || runtime::sha256(&checked_file(&self.new, 128 << 20)?)? != self.digest
        {
            return Err(io::Error::other(
                "登录任务、曲线授权或安装文件不一致，已停止切换。",
            ));
        }
        Ok(())
    }

    fn target_task(&self) -> io::Result<IRegisteredTask> {
        let task = unsafe {
            self.scheduler
                .root
                .GetTask(&self.scheduler.name)
                .map_err(com_error)?
        };
        let text = unsafe { task.Xml().map_err(com_error)?.to_string() };
        let root = self.new.parent().unwrap().parent().unwrap();
        let action = protected_action(&text, &self.sid, root, account_name().as_deref(), |v| {
            v == VERSION
        });
        if unsafe { task.Enabled().map_err(com_error)?.0 } == 0
            || action.as_ref() != Some(&self.new)
        {
            return Err(io::Error::other("新版登录任务已更改，请核对任务计划程序。"));
        }
        Ok(task)
    }

    fn start_target(&self) -> io::Result<()> {
        let task = self.target_task()?;
        if fan_login::upgrade_pin(self.new.parent().unwrap(), &self.profile)? != self.approval
            || runtime::sha256(&checked_file(&self.new, 128 << 20)?)? != self.digest
            || unsafe { task.State().map_err(com_error)? } != TASK_STATE_READY
        {
            return Err(io::Error::other(
                "新版文件、授权或任务状态已变化，未请求启动。",
            ));
        }
        unsafe {
            task.Run(&VARIANT::default()).map_err(com_error)?;
        }
        Ok(())
    }

    fn ready(&self) -> io::Result<bool> {
        let task = unsafe {
            self.scheduler
                .root
                .GetTask(&self.scheduler.name)
                .map_err(com_error)?
        };
        Ok(unsafe { task.State().map_err(com_error)? } == TASK_STATE_READY)
    }

    fn cleanup_pin(&self, created: bool) {
        if created
            && find(&self.scheduler, &self.sid)
                .is_ok_and(|r| r.is_some_and(|(_, exe)| exe == self.old))
        {
            remove_own_pin(
                &self.new.with_file_name(fan_login::MARKER),
                self.approval.as_deref(),
            );
        }
    }

    /// Only called after the old GUI has acknowledged release and exited.
    /// Leave both binaries in place. Never run the old task after an
    /// ambiguous start request, since that could start two fan sessions.
    pub fn switch(&self) -> io::Result<()> {
        if !win::elevated() || self.sid != user_sid()? {
            return Err(io::Error::other(
                "升级账户或管理员权限已变化，未切换登录任务。",
            ));
        }
        for _ in 0..50 {
            if self.ready()? {
                break;
            }
            thread::sleep(Duration::from_millis(100));
        }
        let screen = win::instance_lock()?;
        let fans = win::idle_fans()?;
        if !self.ready()? {
            return Err(io::Error::other("旧登录任务仍在运行，已停止切换。"));
        }
        let last = unsafe {
            self.scheduler
                .root
                .GetTask(&self.scheduler.name)
                .and_then(|task| task.LastTaskResult())
                .map_err(com_error)?
        };
        if last != 0 {
            return Err(io::Error::other("旧登录任务没有正常结束，未切换启动项。"));
        }
        self.recheck()?;
        let created = match &self.approval {
            Some(pin) => runtime::place(&self.new.with_file_name(fan_login::MARKER), pin)?,
            None => false,
        };
        if let Err(e) = self
            .scheduler
            .register(&xml(&self.sid, &self.new), TASK_UPDATE.0)
        {
            self.cleanup_pin(created);
            return Err(e);
        }
        drop(fans);
        drop(screen);
        if let Err(error) = self.start_target() {
            // Roll back only a failed launch with no running task/writer.
            let rollback = || -> io::Result<()> {
                let _screen = win::instance_lock()?;
                let _fans = win::idle_fans()?;
                if unsafe { self.target_task()?.State().map_err(com_error)? } != TASK_STATE_READY {
                    return Err(io::Error::other("任务状态不明确，未重启任何版本"));
                }
                self.scheduler
                    .register(&xml(&self.sid, &self.old), TASK_UPDATE.0)?;
                self.cleanup_pin(created);
                Ok(())
            };
            let note = match rollback() {
                Ok(()) => "已还原原登录任务，旧程序保留，未自动重启。".to_string(),
                Err(e) => format!("无法确认回退，请核对任务计划程序。{e}"),
            };
            return Err(io::Error::other(format!("启动请求失败。{note}\n{error}")));
        }
        Ok(())
    }
}

fn remove_own_pin(path: &Path, expected: Option<&[u8]>) {
    // Only a newly created pin, still unchanged after a confirmed rollback.
    if let Some(expected) = expected
        && checked_file(path, 64).is_ok_and(|v| v == expected)
    {
        let _ = fs::remove_file(path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn windows_export_recognizes_only_current_account_and_original_directory() {
        let task = include_str!("../../../tests/fixtures/logon-normalized.xml");
        let root = Path::new(r"C:\Program Files\CH270 Rust\S-1-5-123");
        for version in ["0.6.4", "0.6.5", "0.6.6-alpha.1", "0.6.6"] {
            let sample = task.replace("0.6.4", version);
            assert_eq!(
                previous(&sample, "S-1-5-123", root, Some(r"DESKTOP\Example")),
                Some(root.join(version).join("ch270.exe"))
            );
            assert!(previous(&sample, "S-1-5-123", root, Some(r"DESKTOP\Other")).is_none());
        }
    }

    #[test]
    fn verified_new_task_cannot_double_as_a_previous_task_or_launch_extra_actions() {
        let root = Path::new(r"C:\Program Files\CH270 Rust\S-1-5-123");
        let sid = "S-1-5-123";
        let exe = root.join(VERSION).join("ch270.exe");
        let text = xml(sid, &exe);
        assert_eq!(
            protected_action(&text, sid, root, None, |v| v == VERSION),
            Some(exe)
        );
        assert!(previous(&text, sid, root, None).is_none());
        for bad in [
            text.replace("--tray", "--upgrade"),
            text.replace("</Actions>", "<Exec></Exec></Actions>"),
            text.replace(VERSION, "0.6.6"),
            text.replace("HighestAvailable", "LeastPrivilege"),
        ] {
            assert!(protected_action(&bad, sid, root, None, |v| v == VERSION).is_none());
        }
    }

    #[test]
    fn only_one_previous_protected_task_for_the_same_user() {
        let root = Path::new(r"C:\Program Files\CH270 Rust\S-1-5-123");
        let exe = root.join(r"0.6.5\ch270.exe");
        let sid = "S-1-5-123";
        let text = xml(sid, &exe);
        assert_eq!(previous(&text, sid, root, None), Some(exe.clone()));
        let normalized = text.replacen(&format!("<UserId>{sid}"), r"<UserId>DESKTOP\user", 1);
        assert!(user_matches(&normalized, sid, Some(r"Desktop\User")));
        assert!(!user_matches(&normalized, sid, Some(r"Desktop\someone")));
        assert!(!user_matches(&normalized, sid, None));
        for version in ["0.6.6-alpha.1", "0.6.4"] {
            assert!(previous(&text.replace("0.6.5", version), sid, root, None).is_some());
        }
        for version in [
            "0.6.3",
            VERSION,
            "9.9.9",
            "..",
            "0.06.5",
            "0.6.5-alpha.2",
            r"copy\0.6.5",
        ] {
            assert!(previous(&text.replace("0.6.5", version), sid, root, None).is_none());
        }
        for bad in [
            text.replace("--tray", "--check"),
            text.replacen(sid, "S-1-5-456", 1),
            text.replace("Program Files", "Users"),
            text.replace("</Actions>", "<Exec></Exec></Actions>"),
            text.replace("HighestAvailable", "LeastPrivilege"),
            text.replace("</Actions>", "<ComHandler/></Actions>"),
        ] {
            assert!(previous(&bad, sid, root, None).is_none());
        }
    }
    #[test]
    fn rollback_leaves_preexisting_or_changed_approval_alone() {
        let file = std::env::temp_dir().join(format!(
            "ch270-pin-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        assert!(runtime::place(&file, b"old").unwrap());
        assert!(!runtime::place(&file, b"old").unwrap());
        assert!(runtime::place(&file, b"different").is_err());
        remove_own_pin(&file, None);
        remove_own_pin(&file, Some(b"new"));
        assert_eq!(fs::read(&file).unwrap(), b"old");
        remove_own_pin(&file, Some(b"old"));
        assert!(!file.exists());
    }

    #[test]
    fn extracted_image_must_match_the_exact_sidecar() {
        let hash = runtime::sha256(b"current").unwrap().to_ascii_lowercase();
        let valid = format!("{hash}  ch270.exe\r\n");
        assert!(check_hash(b"current", valid.as_bytes()).is_ok());
        assert!(check_hash(b"different", valid.as_bytes()).is_err());
        assert!(check_hash(b"current", format!("{hash}  other.exe").as_bytes()).is_err());
        assert!(check_hash(b"current", format!("{valid}{valid}").as_bytes()).is_err());
    }
}
