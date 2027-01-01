//! User-initiated stable releases only. No timer, installer, shell or device access.
use ch270::win::{elevated, from_wide, wide};
use serde::Deserialize;
use std::{
    ffi::c_void,
    fs,
    io::{self, Write},
    os::windows::fs::{MetadataExt, OpenOptionsExt},
    path::{Component, Path, PathBuf, Prefix},
    ptr::{null, null_mut},
    sync::atomic::{AtomicBool, Ordering},
    time::Instant,
};
use windows_sys::{
    Win32::{
        Foundation::HWND,
        Networking::WinHttp::*,
        Storage::FileSystem::{
            FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
            FILE_READ_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, MoveFileW,
        },
        System::Com::CoTaskMemFree,
        UI::{
            Shell::{FOLDERID_Downloads, FOLDERID_ProgramFiles, SHGetKnownFolderPath},
            WindowsAndMessaging::*,
        },
    },
    core::w,
};

const MAX_ZIP: usize = 64 * 1024 * 1024;
const CURRENT: &str = env!("CARGO_PKG_VERSION");
static BUSY: AtomicBool = AtomicBool::new(false);

// Keep dialogs on the short-lived worker, without disabling the fan controls.
fn message(text: &str, flags: u32) -> i32 {
    unsafe {
        MessageBoxW(
            null_mut(),
            wide(text).as_ptr(),
            w!("CH270 DIGITAL · 检查更新"),
            MB_SETFOREGROUND | flags,
        )
    }
}

pub(super) fn check(hwnd: HWND) {
    if BUSY.swap(true, Ordering::AcqRel) {
        return;
    }
    let owner = hwnd as usize;
    let result = std::thread::Builder::new()
        .name("ch270-update".into())
        .spawn(move || {
            if let Err(e) = run(owner as HWND) {
                message(&format!("更新检查或下载未完成。\n\n{e}"), MB_ICONWARNING);
            }
            BUSY.store(false, Ordering::Release);
        });
    if let Err(e) = result {
        BUSY.store(false, Ordering::Release);
        message(&format!("无法启动更新检查。\n{e}"), MB_ICONWARNING);
    }
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    size: usize,
}

fn version(text: &str) -> Option<[u32; 3]> {
    let mut parts = text.split('.');
    let mut values = [0; 3];
    for n in &mut values {
        let part = parts.next()?;
        *n = part.parse().ok()?;
        if n.to_string() != part {
            return None;
        }
    }
    parts.next().is_none().then_some(values)
}

impl Release {
    fn newer_than(&self, installed: &str) -> io::Result<bool> {
        let invalid = || io::Error::other("未取得有效的正式版版本号");
        let latest = self
            .tag_name
            .strip_prefix('v')
            .and_then(version)
            .ok_or_else(invalid)?;
        if self.draft || self.prerelease {
            return Err(invalid());
        }
        let (base, preview) = installed
            .split_once('-')
            .map_or((installed, false), |(v, _)| (v, true));
        let local = version(base).ok_or_else(invalid)?;
        Ok(latest > local || (latest == local && preview))
    }

    fn size(&self, name: &str, max: usize) -> io::Result<usize> {
        let mut matches = self.assets.iter().filter(|a| a.name == name);
        match (matches.next(), matches.next()) {
            (Some(a), None) if (1..=max).contains(&a.size) => Ok(a.size),
            _ => Err(io::Error::other(format!(
                "发布附件缺失、重复或大小异常。\n{name}"
            ))),
        }
    }
}

fn verify(name: &str, checksum: &[u8], bytes: &[u8]) -> io::Result<()> {
    let expected = format!("{}  {name}", ch270::sha256(bytes)?.to_ascii_lowercase());
    if !bytes.starts_with(b"PK\x03\x04")
        || std::str::from_utf8(checksum)
            .ok()
            .map(|s| s.trim_end_matches(['\r', '\n']))
            != Some(&expected)
    {
        return Err(io::Error::other("ZIP 格式或 SHA-256 校验失败，文件未保存"));
    }
    Ok(())
}

fn download(
    http: &Http,
    tag: &str,
    zip: &str,
    size: usize,
    hash: &str,
    hash_size: usize,
) -> io::Result<Vec<u8>> {
    let fetch = |name: &str, size| {
        let path = format!("/sttccc/CH270-Rust/releases/download/{tag}/{name}");
        let data = http.get("github.com", &path, size, true)?;
        if data.len() != size {
            return Err(io::Error::other("附件长度与 GitHub 发布信息不一致"));
        }
        Ok(data)
    };
    let checksum = fetch(hash, hash_size)?;
    let contents = fetch(zip, size)?;
    verify(zip, &checksum, &contents)?;
    Ok(contents)
}

fn latest(http: &Http) -> io::Result<Release> {
    let data = http.get(
        "api.github.com",
        "/repos/sttccc/CH270-Rust/releases/latest",
        512 * 1024,
        false,
    )?;
    serde_json::from_slice(&data).map_err(|_| io::Error::other("GitHub 返回的版本信息无效"))
}

fn run(hwnd: HWND) -> io::Result<()> {
    let http = Http::session()?;
    let release = latest(&http)?;
    let tag = &release.tag_name;
    if !release.newer_than(CURRENT)? {
        message(
            &format!("没有更新的正式版。\n\n当前版本  v{CURRENT}\n最新正式版  {tag}"),
            MB_ICONINFORMATION,
        );
        return Ok(());
    }
    let zip = format!("CH270-Rust-{tag}-Windows-x64.zip");
    let hash = format!("{zip}.sha256");
    let size = release.size(&zip, MAX_ZIP)?;
    let hash_size = release.size(&hash, 1024)?;
    let path = destination(&zip)?;
    let prompt = format!(
        "当前版本  v{CURRENT}\nGitHub 正式版  {tag}  ·  {:.1} MiB\n\n下载并校验到以下位置吗？\n{}\n\n仅保存 ZIP，不自动解压、安装或重启。",
        size as f64 / 1048576.0,
        path.display()
    );
    if unsafe { IsWindow(hwnd) } == 0
        || message(&prompt, MB_YESNO | MB_DEFBUTTON2 | MB_ICONQUESTION) != IDYES
    {
        return Ok(());
    }
    let contents = download(&http, tag, &zip, size, &hash, hash_size)?;
    save(&path, &contents)?;
    drop(contents);
    message(
        &format!(
            "已下载 {tag}，SHA-256 校验通过。\n\n{}\n\n按 Ctrl+C 可复制此消息。请手动解压，当前程序继续运行。",
            path.display()
        ),
        MB_ICONINFORMATION,
    );
    Ok(())
}

fn destination(zip: &str) -> io::Result<PathBuf> {
    // An elevated process must never use the user's redirectable Downloads folder.
    let admin = elevated();
    let id = if admin {
        FOLDERID_ProgramFiles
    } else {
        FOLDERID_Downloads
    };
    let mut raw = null_mut();
    let hr = unsafe { SHGetKnownFolderPath(&id, 0, null_mut(), &mut raw) };
    if hr < 0 || raw.is_null() {
        unsafe { CoTaskMemFree(raw.cast()) };
        return Err(io::Error::other("无法获取 Windows 保存目录"));
    }
    // The Shell returns a NUL-terminated string allocated with CoTaskMemAlloc.
    let dir = unsafe {
        let mut len = 0;
        while *raw.add(len) != 0 {
            len += 1;
        }
        let path = String::from_utf16(std::slice::from_raw_parts(raw, len));
        CoTaskMemFree(raw.cast());
        PathBuf::from(path.map_err(io::Error::other)?)
    };
    if !local_directory(&dir) {
        return Err(io::Error::other("下载位置必须是本地普通目录"));
    }
    Ok(if admin {
        dir.join("CH270 Rust").join("Downloads")
    } else {
        dir
    }
    .join(zip))
}

fn local_directory(dir: &Path) -> bool {
    let mut parts = dir.components();
    matches!(parts.next(), Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_)))
        && matches!(parts.next(), Some(Component::RootDir))
        && parts.all(|c| matches!(c, Component::Normal(_)))
}

fn save(path: &Path, bytes: &[u8]) -> io::Result<()> {
    // Pin each directory without sharing delete access before opening the next.
    // Inspect the actual handle (not a second lookup that may follow a junction).
    let mut pinned = Vec::new();
    let mut dir = PathBuf::new();
    for part in path.parent().unwrap().components() {
        dir.push(part);
        if !matches!(part, Component::Normal(_)) {
            continue;
        }
        match fs::create_dir(&dir) {
            Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e),
            _ => {}
        }
        let handle = fs::OpenOptions::new()
            .access_mode(FILE_READ_ATTRIBUTES)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
            .open(&dir)?;
        let meta = handle.metadata()?;
        if !meta.is_dir() || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(io::Error::other("下载路径包含链接或重解析点，已停止保存"));
        }
        pinned.push(handle);
    }
    match fs::symlink_metadata(path) {
        Ok(_) => {
            return Err(io::Error::other(format!(
                "同名文件已存在，已保留原文件。\n{}",
                path.display()
            )));
        }
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    let partial = path.with_extension(format!("{}.part", std::process::id()));
    let mut file = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .share_mode(0)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(&partial)?;
    let result = file.write_all(bytes).and_then(|_| file.sync_all());
    drop(file);
    // MoveFileW has no replace-existing mode. A partial download never has a ZIP name.
    let result = result.and_then(|_| unsafe {
        ok(MoveFileW(
            wide(&partial.to_string_lossy()).as_ptr(),
            wide(&path.to_string_lossy()).as_ptr(),
        ))
    });
    if result.is_err() {
        let _ = fs::remove_file(&partial);
    }
    result
}

struct Http(*mut c_void);

impl Drop for Http {
    fn drop(&mut self) {
        unsafe { WinHttpCloseHandle(self.0) };
    }
}

fn ok(success: i32) -> io::Result<()> {
    if success == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

fn cdn(location: &str) -> Option<(&str, &str)> {
    let url = location.strip_prefix("https://")?;
    let (host, path) = url.split_at(url.find('/')?);
    (matches!(
        host,
        "release-assets.githubusercontent.com" | "objects.githubusercontent.com"
    ) && path
        .bytes()
        .all(|c| c.is_ascii_graphic() && !matches!(c, b'\\' | b'#')))
    .then_some((host, path))
}

impl Http {
    fn handle(raw: *mut c_void) -> io::Result<Self> {
        if raw.is_null() {
            Err(io::Error::last_os_error())
        } else {
            Ok(Self(raw))
        }
    }

    fn session() -> io::Result<Self> {
        unsafe {
            let session = Self::handle(WinHttpOpen(
                w!("CH270-Rust"),
                WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                null(),
                null(),
                0,
            ))?;
            ok(WinHttpSetTimeouts(session.0, 5000, 8000, 10000, 15000))?;
            Ok(session)
        }
    }

    fn get(&self, host: &str, path: &str, limit: usize, asset: bool) -> io::Result<Vec<u8>> {
        let start = Instant::now();
        unsafe {
            let connection = Self::handle(WinHttpConnect(self.0, wide(host).as_ptr(), 443, 0))?;
            let request = Self::handle(WinHttpOpenRequest(
                connection.0,
                w!("GET"),
                wide(path).as_ptr(),
                null(),
                null(),
                null(),
                WINHTTP_FLAG_SECURE | WINHTTP_FLAG_REFRESH | WINHTTP_FLAG_ESCAPE_DISABLE_QUERY,
            ))?;
            let req = request.0;
            let disable = WINHTTP_DISABLE_REDIRECTS
                | WINHTTP_DISABLE_COOKIES
                | WINHTTP_DISABLE_AUTHENTICATION;
            ok(WinHttpSetOption(
                req,
                WINHTTP_OPTION_DISABLE_FEATURE,
                (&raw const disable).cast(),
                4,
            ))?;
            ok(WinHttpSendRequest(req, null(), 0, null(), 0, 0, 0))?;
            ok(WinHttpReceiveResponse(req, null_mut()))?;
            let mut status = 0u32;
            ok(WinHttpQueryHeaders(
                req,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                null(),
                (&raw mut status).cast(),
                &mut 4,
                null_mut(),
            ))?;
            if asset && matches!(status, 301 | 302 | 303 | 307 | 308) {
                let mut buf = [0u16; 8192];
                ok(WinHttpQueryHeaders(
                    req,
                    WINHTTP_QUERY_LOCATION,
                    null(),
                    buf.as_mut_ptr().cast(),
                    &mut (size_of_val(&buf) as u32),
                    null_mut(),
                ))?;
                let location = from_wide(&buf);
                let (host, path) =
                    cdn(&location).ok_or_else(|| io::Error::other("拒绝跳转到未知下载地址"))?;
                return self.get(host, path, limit, false);
            }
            if status != 200 {
                return Err(io::Error::other(format!("GitHub 请求失败，HTTP {status}")));
            }
            let mut body = Vec::with_capacity(limit);
            let mut chunk = [0u8; 32768];
            loop {
                if start.elapsed().as_secs() >= 180 {
                    return Err(io::Error::other("GitHub 下载超时"));
                }
                let mut read = 0;
                ok(WinHttpReadData(
                    req,
                    chunk.as_mut_ptr().cast(),
                    chunk.len() as u32,
                    &mut read,
                ))?;
                if read == 0 {
                    return Ok(body);
                }
                if body.len() + read as usize > limit {
                    return Err(io::Error::other("GitHub 返回内容超过大小限制"));
                }
                body.extend_from_slice(&chunk[..read as usize]);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires GitHub HTTPS; verifies the public release in memory only"]
    fn verify_public_release_without_installing() -> io::Result<()> {
        let http = Http::session()?;
        let release = latest(&http)?;
        assert!(release.newer_than("0.0.0")?);
        let tag = &release.tag_name;
        let zip = format!("CH270-Rust-{tag}-Windows-x64.zip");
        let hash = format!("{zip}.sha256");
        let size = release.size(&zip, MAX_ZIP)?;
        let checksum_size = release.size(&hash, 1024)?;
        let data = download(&http, tag, &zip, size, &hash, checksum_size)?;
        println!("Verified {zip}, {} bytes", data.len());
        Ok(())
    }

    #[test]
    fn save_keeps_existing_packages_and_removes_no_other_files() {
        let temp = std::env::temp_dir().join(format!(
            "ch270-download-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&temp).unwrap();
        let zip = temp.join("release.zip");
        save(&zip, b"one").unwrap();
        assert!(save(&zip, b"two").is_err());
        assert_eq!(fs::read(&zip).unwrap(), b"one");
        assert_eq!(fs::read_dir(&temp).unwrap().count(), 1);
        fs::remove_file(zip).unwrap();
        fs::remove_dir(temp).unwrap();
    }

    #[test]
    fn only_newer_stable_tags_and_bounded_unique_assets() {
        let mut r: Release = serde_json::from_str(r#"{"tag_name":"v0.6.10","draft":false,"prerelease":false,"assets":[{"name":"a.zip","size":123}]}"#).unwrap();
        assert!(r.newer_than("0.6.9").unwrap());
        assert!(r.newer_than("0.6.10-alpha.1").unwrap());
        assert!(!r.newer_than("0.6.10").unwrap());
        assert!(!r.newer_than("0.7.0-beta.2").unwrap());
        assert_eq!(r.size("a.zip", 123).unwrap(), 123);
        assert!(r.size("b.zip", 123).is_err());
        assert!(r.size("a.zip", 122).is_err());
        r.assets.push(Asset {
            name: "a.zip".into(),
            size: 1,
        });
        assert!(r.size("a.zip", 123).is_err());
        r.prerelease = true;
        assert!(r.newer_than("0.6.9").is_err());
        r.prerelease = false;
        for tag in [
            "v0.6.11-rc.1",
            "0.6.11",
            "v0.6.11/../../bad",
            "v0.6.011",
            "v0.6.+11",
        ] {
            r.tag_name = tag.into();
            assert!(r.newer_than("0.6.9").is_err());
        }
    }

    #[test]
    fn only_release_cdn_over_https() {
        assert!(cdn("https://release-assets.githubusercontent.com/a?token=x%2By").is_some());
        for location in [
            "http://objects.githubusercontent.com/a",
            "https://objects.githubusercontent.com.bad/a",
            "https://objects.githubusercontent.com@bad/a",
            "https://objects.githubusercontent.com/a\r\nx",
        ] {
            assert!(cdn(location).is_none());
        }
    }

    #[test]
    fn reject_unc_device_and_parent_paths() {
        assert!(local_directory(Path::new(r"C:\Program Files\CH270 Rust")));
        for path in [
            r"C:relative",
            r"C:\dir\..\other",
            r"\\server\download",
            r"\\?\C:\dir",
        ] {
            assert!(!local_directory(Path::new(path)));
        }
    }

    #[test]
    fn validate_package_checksum_and_file_name_before_writing() {
        let contents = b"PK\x03\x04mock";
        let sum = format!(
            "{}  a.zip\r\n",
            ch270::sha256(contents).unwrap().to_ascii_lowercase()
        );
        assert!(verify("a.zip", sum.as_bytes(), contents).is_ok());
        assert!(verify("b.zip", sum.as_bytes(), contents).is_err());
        assert!(verify("a.zip", sum.as_bytes(), b"PK\x03\x04other").is_err());
        assert!(verify("a.zip", sum.repeat(2).as_bytes(), contents).is_err());
    }
}
