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
        let fan = if a.curve.pending.is_some() {
            " · 正在准备调速"
        } else if !a.curve.open() && a.curve.login == FanLogin::Changed {
            " · 登录曲线需确认"
        } else if !a.curve.open() {
            ""
        } else if a.preview || !a.admin {
            " · 调速模拟"
        } else if a.curve.all_active() {
            " · 4 路调速中"
        } else if a.curve.live.is_some() {
            " · 风扇调速中"
        } else {
            " · 调速窗口已打开"
        };
        let text = format!("CH270 DIGITAL{badge} · {mode}{fan}\n{}", a.hint().1);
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
        // TrackPopupMenu reserves zero for cancellation. Use that ID only
        // for disabled informational rows such as an offline tachometer.
        let mut flags = MF_STRING;
        if checked {
            flags |= MF_CHECKED;
        }
        if id == 0 {
            flags |= MF_GRAYED;
        }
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
    menu.add(CURVES_TAB, "风扇调控\tF7", false);
    let control_state = |a: &App| {
        (
            a.curve.pending.is_some(),
            a.curve.background(),
            a.curve.open(),
        )
    };
    let before = with_app(|a| {
        if a.enabled(MANUAL_CONTROL) {
            menu.add(MANUAL_CONTROL, a.fan_session_label(MANUAL_CONTROL), false);
        }
        if a.enabled(FAN_DIRECT) {
            menu.add(FAN_DIRECT, a.fan_session_label(FAN_DIRECT), false);
        }
        control_state(a)
    });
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
    if with_app(|a| a.curve.open()) {
        menu.add(0, "退出前请先关闭调速窗口", false);
    } else {
        menu.add(QUIT, "退出程序", false);
    }
    let mut pos = POINT::default();
    unsafe {
        GetCursorPos(&mut pos);
    }
    let id = menu.pick(hwnd, pos.x, pos.y)?;
    // Timer messages run inside TrackPopupMenu. A stale Stop must never start a session.
    if matches!(id, FAN_DIRECT | MANUAL_CONTROL)
        && with_app(|a| control_state(a) != before || !a.enabled(id))
    {
        return None;
    }
    Some(id)
}

fn fan_button_rect(hwnd: HWND, button: usize) -> Option<RECT> {
    let mut rect = RECT::default();
    unsafe { (GetWindowRect(GetDlgItem(hwnd, button as i32), &mut rect) != 0).then_some(rect) }
}

pub(super) fn choose_fan(hwnd: HWND, button: usize) -> Option<String> {
    let rect = fan_button_rect(hwnd, button)?;
    choose_header(hwnd, button, rect.left, rect.bottom)
}

pub(super) fn choose_layout_header(hwnd: HWND, button: usize, slot: FanSlot) -> Option<String> {
    let rect = fan_button_rect(hwnd, button)?;
    header_menu(hwnd, Some(slot), rect.left, rect.bottom)
}

fn header_label(s: &Settings, slot: Option<FanSlot>, name: &str, rpm: Option<u16>) -> String {
    let mut label = match rpm {
        Some(rpm) => format!("{name}     {rpm} RPM"),
        None => format!("{name}     暂无读数"),
    };
    let cpu = (slot.is_some() && s.fan == name).then_some("CPU");
    let cases = s
        .dynamics
        .header_slots(name)
        .filter(|&loc| Some(loc) != slot);
    for (i, other) in cpu.into_iter().chain(cases.map(FanSlot::name)).enumerate() {
        label.push_str(if i == 0 {
            "    ·    已用于 "
        } else {
            "、"
        });
        label.push_str(other);
    }
    label
}

pub(super) fn choose_header(hwnd: HWND, button: usize, x: i32, y: i32) -> Option<String> {
    let slot = match button {
        FAN => None,
        HEADER_FIRST..=HEADER_LAST => Some(FanSlot::ORDER[button - HEADER_FIRST]),
        _ => return None,
    };
    header_menu(hwnd, slot, x, y)
}

fn header_menu(hwnd: HWND, slot: Option<FanSlot>, x: i32, y: i32) -> Option<String> {
    let menu = Menu::new();
    let names = with_app(|a| {
        let mut names = Vec::new();
        let selected = if let Some(loc) = slot {
            let header = a.settings.dynamics.header(loc);
            names.push(String::new());
            menu.add(
                1,
                if header.is_some() {
                    "解除绑定"
                } else {
                    "未绑定"
                },
                header.is_none(),
            );
            menu.separate();
            header
        } else {
            Some(&a.settings.fan)
        };
        // Keep a saved, currently offline channel visible. No menu command
        // may silently replace it with the first available sensor.
        if let Some(header) = selected
            && !a.status.snapshot.fans.contains_key(header)
        {
            menu.add(0, &header_label(&a.settings, slot, header, None), true);
        }
        for (name, rpm) in &a.status.snapshot.fans {
            names.push(name.clone());
            menu.add(
                names.len(),
                &header_label(&a.settings, slot, name, Some(*rpm)),
                Some(name) == selected,
            );
        }
        names
    });
    let id = menu.pick(hwnd, x, y)?;
    names.get(id.checked_sub(1)?).cloned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channel_menu_identifies_other_active_consumers_without_renaming_the_channel() {
        let mut settings = Settings::default();
        let key = "System 4";
        let slot = FanSlot::TopLeft;
        settings.dynamics.set_header(slot, Some(key.into()));
        settings
            .dynamics
            .set_header(FanSlot::SideMiddle, Some(key.into()));
        assert_eq!(
            header_label(&settings, Some(slot), key, Some(0)),
            "System 4     0 RPM"
        );
        settings.fan = key.into();
        settings
            .dynamics
            .set_header(FanSlot::Bottom, Some(key.into()));
        let label = header_label(&settings, Some(slot), key, Some(1020));
        assert_eq!(label, "System 4     1020 RPM    ·    已用于 CPU、底部");
        assert_eq!(
            header_label(&settings, Some(slot), key, None),
            "System 4     暂无读数    ·    已用于 CPU、底部"
        );
        assert_eq!(
            header_label(&settings, None, key, Some(1020)),
            "System 4     1020 RPM    ·    已用于 顶部左、底部"
        );
    }
}
