use super::*;
use windows_sys::Win32::UI::Shell::*;

fn icon(hwnd: HWND) -> NOTIFYICONDATAW {
    unsafe {
        NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: 1,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            uCallbackMessage: TRAY,
            hIcon: LoadIconW(GetModuleHandleW(null()), 1 as PCWSTR),
            ..Default::default()
        }
    }
}

pub(super) fn update(hwnd: HWND, create: bool) {
    let (tip, add, changed) = with_app(|a| {
        let mode = a.settings.mode.label();
        let badge = if a.preview { " · 只读预览" } else { "" };
        let text = format!("CH270 DIGITAL{badge} · {mode}\n{}", a.hint().1);
        let changed = text != a.last_tip;
        (text, create || !a.tray_ok, changed)
    });
    if !changed && !add {
        return;
    }
    let mut data = icon(hwnd);
    for (cell, ch) in data.szTip[..127].iter_mut().zip(tip.encode_utf16()) {
        *cell = ch;
    }
    let ok = unsafe { Shell_NotifyIconW(if add { NIM_ADD } else { NIM_MODIFY }, &data) != 0 };
    change_app(|a| {
        a.tray_ok = ok;
        a.last_tip = tip;
    });
}

pub(super) fn remove(hwnd: HWND) {
    unsafe {
        Shell_NotifyIconW(NIM_DELETE, &icon(hwnd));
    }
}

struct Menu(HMENU);

impl Menu {
    fn new() -> Self {
        Self(unsafe { CreatePopupMenu() })
    }
    fn add(&self, id: usize, label: &str, checked: bool) {
        let flags = if checked {
            MF_STRING | MF_CHECKED
        } else {
            MF_STRING
        };
        let label = wide(&label.replace('&', "&&"));
        unsafe {
            AppendMenuW(self.0, flags, id, label.as_ptr());
        }
    }
    fn separate(&self) {
        unsafe {
            AppendMenuW(self.0, MF_SEPARATOR, 0, null());
        }
    }
    fn pick(&self, hwnd: HWND, x: i32, y: i32) -> Option<usize> {
        unsafe {
            SetForegroundWindow(hwnd);
            let id = TrackPopupMenu(
                self.0,
                TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY,
                x,
                y,
                0,
                hwnd,
                null(),
            );
            PostMessageW(hwnd, WM_NULL, 0, 0);
            (id > 0).then_some(id as usize)
        }
    }
}
impl Drop for Menu {
    fn drop(&mut self) {
        unsafe {
            DestroyMenu(self.0);
        }
    }
}

pub(super) fn choose_rotor(hwnd: HWND) -> Option<ch270::chassis::Drive> {
    use ch270::chassis::Drive;
    let menu = Menu::new();
    let drives = with_app(|a| {
        let drives: Vec<_> = a.view.installed_fans().collect();
        for (index, &drive) in drives.iter().enumerate() {
            let (label, key) = match drive {
                Drive::Cpu => ("CPU 散热风扇", Some(NameKey::CpuFan)),
                Drive::Psu => ("电源风扇", None),
                Drive::Header(_) => {
                    let slot = drive.slot().expect("installed fan has a slot");
                    (slot.name(), Some(NameKey::Fan(slot)))
                }
                Drive::Gpu(_) => continue,
            };
            let text = key
                .as_ref()
                .and_then(|k| a.settings.names.get(k))
                .filter(|&n| n != label)
                .map_or_else(|| label.to_owned(), |n| format!("{label}  ·  {n}"));
            menu.add(index + 1, &text, a.view.active_fan == Some(drive));
        }
        drives
    });
    // TrackPopupMenu pumps messages. No application borrow may span it.
    let dpi = scale(hwnd);
    let (x, y) = paint::FAN_MENU_ORIGIN;
    let mut pt = POINT {
        x: px(dpi, x),
        y: px(dpi, y),
    };
    unsafe {
        if ClientToScreen(hwnd, &mut pt) == 0 {
            return None;
        }
    }
    let index = menu.pick(hwnd, pt.x, pt.y)?.checked_sub(1)?;
    drives.get(index).copied()
}

pub(super) fn choose(hwnd: HWND, id: usize, options: &[(String, bool)]) -> Option<usize> {
    let menu = Menu::new();
    for (i, (label, checked)) in options.iter().enumerate() {
        menu.add(i + 1, label, *checked);
    }
    let mut rect = RECT::default();
    unsafe {
        GetWindowRect(GetDlgItem(hwnd, id as i32), &mut rect);
    }
    menu.pick(hwnd, rect.left, rect.bottom)?.checked_sub(1)
}

pub(super) fn context(hwnd: HWND) -> Option<usize> {
    let menu = Menu::new();
    menu.add(SHOW, "显示 3D 机箱", false);
    menu.add(OPEN_BASE, "底座显示\tF2", false);
    menu.add(OPEN_CHASSIS, "动态监测\tF3", false);
    menu.add(EDIT_LAYOUT, "风扇布局", false);
    menu.add(OPEN_GENERAL, "设置\tCtrl+,", false);
    menu.separate();
    with_app(|a| {
        menu.add(POWER, "开启底座显示", a.settings.enabled);
        for (id, label) in [
            (CPU, "CPU · 处理器"),
            (GPU, "GPU · 显卡"),
            (PSU, "PSU · 电源"),
        ] {
            menu.add(id, label, a.selected(id));
        }
        if a.settings.mode == Mode::Cpu {
            menu.separate();
            menu.add(RPM, "第四栏 · 转速", a.selected(RPM));
            menu.add(CLOCK_OR_POWER, "第四栏 · 频率", a.selected(CLOCK_OR_POWER));
        }
        menu.separate();
        for (i, source) in Source::ALL.iter().enumerate() {
            let id = SOURCE_AUTO + i;
            menu.add(
                id,
                &format!("全局来源 · {}", source.label()),
                a.selected(id),
            );
        }
        if a.enabled(SETUP) {
            menu.separate();
            menu.add(SETUP, "传感器安装选项", false);
        }
        if a.enabled(ADMIN) {
            menu.separate();
            menu.add(ADMIN, "以管理员身份重启", false);
        }
    });
    menu.separate();
    menu.add(QUIT, "退出程序", false);
    let mut pos = POINT::default();
    unsafe {
        GetCursorPos(&mut pos);
    }
    menu.pick(hwnd, pos.x, pos.y)
}

pub(super) fn choose_fan(hwnd: HWND, button: usize) -> Option<String> {
    let mut rect = RECT::default();
    unsafe {
        GetWindowRect(GetDlgItem(hwnd, button as i32), &mut rect);
    }
    choose_header(hwnd, button, rect.left, rect.bottom)
}

pub(super) fn choose_header(hwnd: HWND, button: usize, x: i32, y: i32) -> Option<String> {
    let menu = Menu::new();
    let names = with_app(|a| {
        let mut names = Vec::new();
        let selected = if button == FAN {
            Some(&a.settings.fan)
        } else {
            let header = a
                .settings
                .dynamics
                .header(FanSlot::ORDER[button - HEADER_FIRST]);
            names.push(String::new());
            menu.add(1, "未绑定", header.is_none());
            menu.separate();
            header
        };
        for (name, rpm) in &a.status.snapshot.fans {
            names.push(name.clone());
            menu.add(
                names.len(),
                &format!("{name}     {rpm} RPM"),
                Some(name) == selected,
            );
        }
        names
    });
    let id = menu.pick(hwnd, x, y)?;
    names.get(id - 1).cloned()
}
