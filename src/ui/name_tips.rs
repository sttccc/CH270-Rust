//! Native hover text for names that still need an ellipsis at the smallest font.
use super::*;
use std::collections::BTreeMap;
use windows_sys::Win32::UI::Controls::{
    ICC_BAR_CLASSES, INITCOMMONCONTROLSEX, InitCommonControlsEx, TOOLTIPS_CLASSW, TTF_SUBCLASS,
    TTF_TRANSPARENT, TTM_ADDTOOLW, TTM_DELTOOLW, TTM_NEWTOOLRECTW, TTM_SETMAXTIPWIDTH,
    TTM_UPDATETIPTEXTW, TTS_ALWAYSTIP, TTS_NOPREFIX, TTTOOLINFOW,
};

#[derive(Default)]
pub(super) struct NameTips {
    window: HWND,
    tools: BTreeMap<HWND, Vec<Tool>>,
}

struct Tool {
    rect: RECT,
    name: String,
    // The control may retain the UTF-16 pointer between repaints.
    text: Vec<u16>,
}

fn create(owner: HWND) -> HWND {
    unsafe {
        InitCommonControlsEx(&INITCOMMONCONTROLSEX {
            dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_BAR_CLASSES,
        });
        let tip = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_NOACTIVATE,
            TOOLTIPS_CLASSW,
            null(),
            WS_POPUP | TTS_NOPREFIX | TTS_ALWAYSTIP,
            0,
            0,
            0,
            0,
            owner,
            null_mut(),
            GetModuleHandleW(null()),
            null(),
        );
        if !tip.is_null() {
            SendMessageW(tip, TTM_SETMAXTIPWIDTH, 0, px(scale(owner), 440) as LPARAM);
        }
        tip
    }
}

fn bounds(rect: &RECT) -> [i32; 4] {
    [rect.left, rect.top, rect.right, rect.bottom]
}

impl NameTips {
    pub(super) fn sync(&mut self, hwnd: HWND, hints: &[(RECT, String)]) {
        self.sync_child(hwnd, hwnd, hints);
    }

    // A BUTTON receives its own mouse messages. Register its *local* rectangles
    // on that HWND so comctl32 can relay input without taking over our window proc.
    pub(super) fn sync_child(&mut self, owner: HWND, target: HWND, hints: &[(RECT, String)]) {
        if hints.is_empty() && !self.tools.contains_key(&target) {
            return;
        }
        if self.window.is_null() {
            self.window = create(owner);
            if self.window.is_null() {
                return;
            }
        }
        let tools = self.tools.entry(target).or_default();
        let send = |msg, index, tool: &mut Tool| {
            let info = TTTOOLINFOW {
                cbSize: size_of::<TTTOOLINFOW>() as u32,
                uFlags: TTF_SUBCLASS | TTF_TRANSPARENT,
                hwnd: target,
                uId: index + 1,
                rect: tool.rect,
                lpszText: tool.text.as_mut_ptr(),
                ..Default::default()
            };
            unsafe { SendMessageW(self.window, msg, 0, &info as *const _ as LPARAM) };
        };
        for (i, (rect, name)) in hints.iter().enumerate() {
            if let Some(tool) = tools.get_mut(i) {
                if bounds(&tool.rect) != bounds(rect) {
                    tool.rect = *rect;
                    send(TTM_NEWTOOLRECTW, i, tool);
                }
                if tool.name != *name {
                    tool.name.clone_from(name);
                    let mut updated = wide(name);
                    std::mem::swap(&mut tool.text, &mut updated);
                    send(TTM_UPDATETIPTEXTW, i, tool);
                }
            } else {
                let mut tool = Tool {
                    rect: *rect,
                    name: name.clone(),
                    text: wide(name),
                };
                send(TTM_ADDTOOLW, i, &mut tool);
                tools.push(tool);
            }
        }
        while tools.len() > hints.len() {
            let mut old = tools.pop().unwrap();
            send(TTM_DELTOOLW, tools.len(), &mut old);
        }
        if hints.is_empty() {
            self.tools.remove(&target);
        }
    }

    pub(super) fn clear(&mut self) {
        if !self.window.is_null() {
            unsafe { DestroyWindow(self.window) };
            self.window = null_mut();
        }
        self.tools.clear();
    }
}
