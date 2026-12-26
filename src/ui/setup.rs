//! Only open the official site the user selected. Never run a downloaded installer.
use super::*;
use ch270::sensors;
use windows_sys::Win32::{
    System::Registry::*,
    UI::{Controls::*, Shell::ShellExecuteW},
};

fn registered(key: PCWSTR) -> bool {
    let mut h = null_mut();
    unsafe {
        if RegOpenKeyExW(HKEY_LOCAL_MACHINE, key, 0, KEY_QUERY_VALUE, &mut h) != ERROR_SUCCESS {
            return false;
        }
        RegCloseKey(h);
    }
    true
}

fn deepcool() -> bool {
    registered(w!(
        "SYSTEM\\CurrentControlSet\\Services\\JZFS Sensor Bridge Service"
    )) || registered(w!(
        "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\7da82a35-fc51-5510-93f2-d27b1f8d088c"
    )) || std::path::Path::new(r"C:\DeepCool\DeepCool.exe").is_file()
        || ch270::win::vendor_running().unwrap_or(false)
}

fn offer(pawn: bool, vendor: bool, hwinfo: impl FnOnce() -> bool) -> bool {
    !pawn && !vendor && !hwinfo()
}

pub(super) fn needs_setup() -> bool {
    offer(
        sensors::pawnio_installed(),
        deepcool(),
        sensors::hwinfo_available,
    )
}

pub(super) fn choose(hwnd: HWND) {
    let pawn = sensors::pawnio_installed();
    let vendor = deepcool();
    let description = |found| {
        if found {
            "已检测到"
        } else {
            "未检测到"
        }
    };
    let info = wide(&format!(
        "PawnIO  {}       DeepCool  {}\n\n安装后程序会重新检测。也可以运行 HWiNFO64 并开启共享内存。选择下方选项只会打开官方网站。",
        description(pawn),
        description(vendor)
    ));
    let buttons = [
        TASKDIALOG_BUTTON {
            nButtonID: 101,
            pszButtonText: w!(
                "打开 PawnIO 官网（推荐）\n选择标准签名版驱动。读取 CPU 和风扇需要管理员权限。"
            ),
        },
        TASKDIALOG_BUTTON {
            nButtonID: 102,
            pszButtonText: w!(
                "打开 DeepCool 下载中心\n使用原厂传感器服务。写屏时请退出原厂桌面程序。"
            ),
        },
        TASKDIALOG_BUTTON {
            nButtonID: 103,
            pszButtonText: w!("暂不安装"),
        },
    ];
    let dialog = TASKDIALOGCONFIG {
        cbSize: size_of::<TASKDIALOGCONFIG>() as u32,
        hwndParent: hwnd,
        pszWindowTitle: w!("CH270 DIGITAL · 传感器安装选项"),
        pszMainInstruction: if !pawn && !vendor {
            w!("未检测到 PawnIO 或 DeepCool")
        } else {
            w!("传感器安装选项")
        },
        pszContent: info.as_ptr(),
        dwFlags: TDF_USE_COMMAND_LINKS
            | TDF_ALLOW_DIALOG_CANCELLATION
            | TDF_POSITION_RELATIVE_TO_WINDOW,
        cButtons: buttons.len() as u32,
        pButtons: buttons.as_ptr(),
        nDefaultButton: 103,
        cxWidth: 280,
        ..Default::default()
    };
    let mut selected = 0;
    unsafe {
        if TaskDialogIndirect(&dialog, &mut selected, null_mut(), null_mut()) < 0 {
            error(
                hwnd,
                "无法打开安装选项。可直接访问 https://pawnio.eu/ 获取标准签名版驱动。",
            );
            return;
        }
        let url = match selected {
            101 => w!("https://pawnio.eu/"),
            102 => w!("https://global.deepcool.com/downloadpage/"),
            _ => return,
        };
        if ShellExecuteW(hwnd, w!("open"), url, null(), null(), SW_SHOWNORMAL) as isize <= 32 {
            error(hwnd, "无法打开默认浏览器，请查看使用说明中的官方下载链接。");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_suggest_installation_when_no_usable_provider() {
        assert!(offer(false, false, || false));
        assert!(!offer(true, false, || panic!()));
        assert!(!offer(false, true, || panic!()));
        assert!(!offer(false, false, || true));
    }
}
