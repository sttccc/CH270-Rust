//! A native modal dialog keeps keyboard navigation, IME input and per-monitor
//! DPI scaling in the Windows dialog manager. The owner still receives timers.
use super::*;
use std::cell::Cell;
use windows_sys::Win32::UI::Controls::{EM_SETCUEBANNER, EM_SETLIMITTEXT, EM_SETSEL};

const ORIGINAL: i32 = 4101;
const EDIT: i32 = 4102;
const HINT: i32 = 4103;
const CLEAR: i32 = 4104;
const LIMIT: usize = 30;
const HELP: &str = "最多 30 个字符。留空并保存即可恢复原名。";

// Standard DLGTEMPLATE in dialog units. Each DLGITEMTEMPLATE starts on
// a DWORD boundary. Only fixed UI strings go into the template.
fn template(title: &str) -> Vec<u32> {
    const BUTTON_CLASS: u16 = 0x80;
    const EDIT_CLASS: u16 = 0x81;
    const STATIC_CLASS: u16 = 0x82;
    const LABEL: u32 = 0x4000 | 0x80; // SS_ENDELLIPSIS | SS_NOPREFIX
    let items = [
        (ORIGINAL, STATIC_CLASS, LABEL, [12, 11, 240, 14], ""),
        (
            EDIT,
            EDIT_CLASS,
            WS_TABSTOP | WS_BORDER | ES_AUTOHSCROLL as u32,
            [12, 30, 240, 18],
            "",
        ),
        (HINT, STATIC_CLASS, LABEL, [12, 54, 240, 14], HELP),
        (
            CLEAR,
            BUTTON_CLASS,
            WS_TABSTOP,
            [12, 78, 66, 20],
            "恢复默认",
        ),
        (
            IDOK,
            BUTTON_CLASS,
            WS_TABSTOP | BS_DEFPUSHBUTTON as u32,
            [140, 78, 53, 20],
            "保存",
        ),
        (
            IDCANCEL,
            BUTTON_CLASS,
            WS_TABSTOP,
            [199, 78, 53, 20],
            "取消",
        ),
    ];
    let style =
        WS_POPUP | WS_CAPTION | WS_SYSMENU | (DS_SETFONT | DS_MODALFRAME | DS_CENTER) as u32;
    let mut words = vec![
        style as u16,
        (style >> 16) as u16,
        0,
        0,
        items.len() as u16,
        0,
        0,
        264,
        110,
        0,
        0,
    ];
    words.extend(wide(title));
    words.push(10);
    words.extend(wide("Microsoft YaHei UI"));
    for (id, class, style, rect, text) in items {
        if words.len() % 2 != 0 {
            words.push(0);
        }
        let style = style | WS_CHILD | WS_VISIBLE;
        words.extend([style as u16, (style >> 16) as u16, 0, 0]);
        words.extend(rect);
        words.extend([id as u16, 0xffff, class]);
        words.extend(wide(text));
        words.push(0); // No creation data.
    }
    words.push(0);
    words
        .as_chunks::<2>()
        .0
        .iter()
        .map(|w| u32::from(w[0]) | u32::from(w[1]) << 16)
        .collect()
}

struct Prompt {
    numeric: bool,
    original: Vec<u16>,
    current: Vec<u16>,
    cue: Vec<u16>,
    help: &'static str,
    result: Cell<Option<String>>,
}

fn alias(input: &[u16]) -> Option<String> {
    let text = String::from_utf16(input).ok()?;
    let value = text.trim();
    (value.chars().count() <= LIMIT && !value.chars().any(char::is_control))
        .then(|| value.to_owned())
}

fn read(dialog: HWND) -> Option<String> {
    // EM_SETLIMITTEXT counts UTF-16 code units. Allow a surrogate pair per
    // character and one extra unit to detect overlong programmatic changes.
    let mut buf = [0; 2 * LIMIT + 2];
    let n = unsafe { GetDlgItemTextW(dialog, EDIT, buf.as_mut_ptr(), buf.len() as i32) };
    alias(&buf[..n as usize])
}

unsafe extern "system" fn procedure(dialog: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> isize {
    unsafe {
        match msg {
            WM_INITDIALOG => {
                // DialogBoxIndirectParamW is synchronous. The caller owns the
                // state until the dialog has finished processing messages.
                let state = &*(lp as *const Prompt);
                SetWindowLongPtrW(dialog, GWLP_USERDATA, lp);
                SetDlgItemTextW(dialog, ORIGINAL, state.original.as_ptr());
                if state.numeric {
                    SetDlgItemTextW(dialog, CLEAR, w!("清空"));
                    SetDlgItemTextW(dialog, IDOK, w!("确定"));
                }
                SendDlgItemMessageW(dialog, EDIT, EM_SETLIMITTEXT, 2 * LIMIT, 0);
                SendDlgItemMessageW(
                    dialog,
                    EDIT,
                    EM_SETCUEBANNER,
                    1,
                    state.cue.as_ptr() as isize,
                );
                SetDlgItemTextW(dialog, EDIT, state.current.as_ptr());
                SendDlgItemMessageW(dialog, EDIT, EM_SETSEL, 0, -1);
                SetDlgItemTextW(dialog, HINT, wide(state.help).as_ptr());
                // A remote close request may send the owner to the tray.
                SetTimer(dialog, 1, 300, None);
            }
            WM_COMMAND => match (wp & 0xffff) as i32 {
                EDIT if wp >> 16 == EN_CHANGE as usize => {
                    let valid = read(dialog).is_some();
                    EnableWindow(GetDlgItem(dialog, IDOK), valid as i32);
                    let state = GetWindowLongPtrW(dialog, GWLP_USERDATA) as *const Prompt;
                    let hint = if valid && !state.is_null() {
                        (*state).help
                    } else {
                        "请使用 30 个以内的可见字符。"
                    };
                    SetDlgItemTextW(dialog, HINT, wide(hint).as_ptr());
                }
                CLEAR => {
                    SetDlgItemTextW(dialog, EDIT, w!(""));
                    SetFocus(GetDlgItem(dialog, EDIT));
                }
                IDOK => {
                    if let Some(value) = read(dialog) {
                        let state = GetWindowLongPtrW(dialog, GWLP_USERDATA) as *const Prompt;
                        if !state.is_null() {
                            (*state).result.set(Some(value));
                            EndDialog(dialog, IDOK as isize);
                        }
                    }
                }
                IDCANCEL => {
                    EndDialog(dialog, IDCANCEL as isize);
                }
                _ => return 0,
            },
            WM_CTLCOLORDLG => return GetStockObject(WHITE_BRUSH) as isize,
            WM_CTLCOLORSTATIC => {
                let color = if GetDlgCtrlID(lp as HWND) == ORIGINAL {
                    0x687700
                } else {
                    0x6c6750
                };
                SetTextColor(wp as HDC, color);
                SetBkColor(wp as HDC, 0xffffff);
                return GetStockObject(WHITE_BRUSH) as isize;
            }
            WM_TIMER if wp == 1 && IsWindowVisible(GetWindow(dialog, GW_OWNER)) == 0 => {
                EndDialog(dialog, IDCANCEL as isize);
            }
            WM_CLOSE => {
                EndDialog(dialog, IDCANCEL as isize);
            }
            _ => return 0,
        }
        1
    }
}

pub(super) fn prompt(hwnd: HWND, original: &str, current: &str) -> Option<String> {
    show_prompt(
        hwnd,
        "设置测点别名",
        &format!("原名    {original}"),
        current,
        "输入测点别名",
        HELP,
        false,
    )
}

pub(super) fn hardware(
    hwnd: HWND,
    category: &str,
    original: &str,
    current: &str,
    changed: bool,
) -> Option<String> {
    let help = if changed {
        "检测到型号变化。请核对名称，保存后确认。"
    } else {
        HELP
    };
    show_prompt(
        hwnd,
        &format!("编辑硬件名称  ·  {category}"),
        &format!("原名    {original}"),
        current,
        "输入硬件显示名称",
        help,
        false,
    )
}
pub(super) fn show_prompt(
    hwnd: HWND,
    title: &str,
    original: &str,
    current: &str,
    cue: &str,
    help: &'static str,
    numeric: bool,
) -> Option<String> {
    let template = template(title);
    let state = Prompt {
        numeric,
        original: wide(original),
        cue: wide(cue),
        help,
        current: wide(current),
        result: Cell::new(None),
    };
    let action = unsafe {
        DialogBoxIndirectParamW(
            GetModuleHandleW(null()),
            template.as_ptr().cast(),
            hwnd,
            Some(procedure),
            &state as *const Prompt as LPARAM,
        )
    };
    if action == IDOK as isize && unsafe { IsWindowVisible(hwnd) != 0 } {
        state.result.take()
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alias_accepts_unicode_and_blank_reset_without_truncation() {
        let decode = |s: &str| alias(&s.encode_utf16().collect::<Vec<_>>());
        assert_eq!(decode(" 机箱后侧 ").as_deref(), Some("机箱后侧"));
        assert_eq!(decode("   ").as_deref(), Some(""));
        let name = "🌡".repeat(LIMIT);
        assert_eq!(decode(&name), Some(name));
        assert_eq!(decode(&"温".repeat(LIMIT + 1)), None);
        assert_eq!(decode("CPU\n温度"), None);
        assert_eq!(alias(&[0xd800]), None);
    }
}
