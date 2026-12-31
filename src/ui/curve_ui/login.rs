//! Sign-in and interactive control share the same in-window editor and worker.
//! Requests are single shot. Stopping, locking or losing feedback never retries.
use super::*;
use std::time::Duration;

fn eligible(tray: bool, sandbox: bool, admin: bool, login: FanLogin) -> bool {
    tray && !sandbox && admin && login == FanLogin::On
}
pub(in crate::ui) fn refresh_login() {
    let allowed = with_app(|a| !a.preview && a.admin && a.startup.login == Login::PawnIo);
    let value = if allowed {
        FanLogin::current()
    } else {
        FanLogin::Unavailable
    };
    change_app(|a| {
        a.curve.login = value;
        if value != FanLogin::On && !a.preview {
            a.curve.pending = None;
        }
    });
}
pub(in crate::ui) fn schedule_login(tray: bool) {
    refresh_login();
    change_app(|a| {
        if eligible(tray, a.preview, a.admin, a.curve.login) && !a.curve.invalid {
            a.curve.pending = Some(Instant::now());
        }
    });
}
fn start(login: bool) -> io::Result<()> {
    let (demo, plans) = with_app(|a| (a.curve.sandbox, a.curve.saved.curves.clone()));
    if with_app(|a| a.curve.open() || a.curve.invalid || (!a.admin && !demo)) {
        return Err(io::Error::other("请核对权限、控制状态和已保存的曲线。"));
    }
    plans.validate()?;
    let monitor = FanMonitor::default();
    let worker = monitor.clone();
    let handle = thread::Builder::new()
        .name("fan-control".into())
        .spawn(move || worker.run_integrated(demo, plans, login))?;
    change_app(|a| {
        let c = &mut a.curve;
        c.pending = None;
        c.message = "";
        c.session = Some(Session {
            handle,
            monitor,
            stopping: false,
            exit: false,
        });
    });
    Ok(())
}

fn save() -> io::Result<()> {
    let (plans, old, login, demo, monitor) = with_app(|a| {
        let c = &a.curve;
        (
            c.draft.clone(),
            c.saved.clone(),
            c.login,
            c.sandbox,
            c.session.as_ref().map(|s| s.monitor.clone()),
        )
    });
    plans.curves.validate()?;
    if !demo {
        if FanProfiles::load()? != old.curves {
            return Err(io::Error::other(
                "曲线文件在其他位置被修改。请重新启动程序后再编辑。",
            ));
        }
        plans.curves.save_current()?;
        if login == FanLogin::On {
            let result = FanLogin::approve(&plans.curves);
            refresh_login();
            if let Err(e) = result {
                change_app(|a| a.curve.saved.curves = plans.curves.clone());
                return Err(io::Error::other(format!("曲线已保存，登录接管未更新。{e}")));
            }
        }
    }
    let applied = if let Some(m) = monitor {
        m.apply(plans.curves.clone(), plans.fixed)
    } else {
        Ok(())
    };
    change_app(|a| {
        let c = &mut a.curve;
        c.saved = plans;
        c.applying = c.open() && applied.is_ok();
        c.message = if applied.is_err() {
            "已保存，尚未应用到当前调速"
        } else if !c.open() {
            "四路曲线已保存"
        } else {
            ""
        };
    });
    applied.map_err(|e| io::Error::other(format!("已保存曲线，当前调速未更新。{e}")))
}
fn confirm(hwnd: HWND, login: bool) -> bool {
    let question = if login {
        w!(
            "登录 Windows 后自动按已保存的曲线调速。请确认 CPU_FAN 和 SYS_FAN1、2、4 接线正确，且没有其他软件调速。是否开启？"
        )
    } else {
        w!(
            "将按四路曲线直接调速。请确认 CPU_FAN 和 SYS_FAN1、2、4 接线正确，且没有其他软件调速。是否开始？"
        )
    };
    unsafe {
        MessageBoxW(
            hwnd,
            question,
            w!("CH270 · 风扇调控"),
            MB_YESNO | MB_DEFBUTTON2 | MB_ICONQUESTION,
        ) == IDYES
    }
}

pub(super) fn command(hwnd: HWND, id: usize) {
    if id == FAN_DIRECT && with_app(|a| !a.admin && !a.curve.sandbox) {
        super::super::command(hwnd, ADMIN);
        return;
    }
    let result = (|| -> io::Result<()> {
        match id {
            CURVE_SAVE => save()?,
            FAN_LOGIN => {
                if with_app(|a| a.curve.login == FanLogin::On) {
                    FanLogin::set(false)?;
                } else {
                    if with_app(|a| a.curve.dirty()) {
                        change_app(|a| a.curve.message = "请先保存或撤销修改，再开启登录接管。");
                        return Ok(());
                    }
                    if !confirm(hwnd, true) {
                        return Ok(());
                    }
                    if !with_app(|a| a.curve.open()) {
                        save()?;
                    }

                    let plans = with_app(|a| a.curve.saved.curves.clone());
                    FanLogin::approve(&plans)?;
                }
                refresh_login();
            }
            FAN_DIRECT if with_app(|a| a.curve.pending.is_some() || a.curve.open()) => cancel(),
            FAN_DIRECT => {
                if with_app(|a| !a.curve.sandbox && a.curve.login != FanLogin::On)
                    && !confirm(hwnd, false)
                {
                    return Ok(());
                }
                if with_app(|a| a.curve.dirty() || a.curve.login != FanLogin::On) {
                    save()?
                }
                start(with_app(|a| a.curve.login == FanLogin::On))?;
            }
            _ => {}
        }
        Ok(())
    })();
    if let Err(e) = result {
        refresh_login();
        error(hwnd, &e.to_string());
    }
}
pub(in crate::ui) fn cancel() {
    change_app(|a| {
        a.curve.pending = None;
        if let Some(s) = a.curve.session.as_mut() {
            s.stopping = true;
            s.monitor.stop();
        }
    });
}
pub(in crate::ui) fn exit_when_restored(hwnd: HWND) -> bool {
    cancel();
    let waiting = change_app(|a| {
        if let Some(s) = a.curve.session.as_mut() {
            s.exit = true;
            return true;
        }
        false
    });
    if waiting {
        refresh(hwnd)
    }
    waiting
}
fn poll_login(hwnd: HWND) {
    let Some((since, ready)) = with_app(|a| {
        a.curve.pending.map(|at| {
            let snap = &a.status.snapshot;
            (
                at,
                snap.cpu.is_some() && snap.gpu.is_some() && !snap.fans.is_empty(),
            )
        })
    }) else {
        return;
    };
    let age = since.elapsed();
    if age < Duration::from_secs(if ready { 4 } else { 18 }) {
        return;
    }
    change_app(|a| a.curve.pending = None);
    if age < Duration::from_secs(30)
        && with_app(|a| eligible(true, a.preview, a.admin, a.curve.login))
        && let Err(e) = start(true)
    {
        error(hwnd, &e.to_string());
    }
    refresh(hwnd);
}
pub(in crate::ui) fn poll_session(hwnd: HWND) -> bool {
    poll_login(hwnd);
    let (done, changed, refresh_buttons) = change_app(|a| {
        let c = &mut a.curve;
        let Some(s) = c.session.as_ref() else {
            return (None, false, false);
        };
        if s.handle.is_finished() {
            c.live = None;
            c.applying = false;
            c.saved.fixed = [None; 4];
            c.draft.fixed = [None; 4];
            return (c.session.take(), true, true);
        }
        let frame = s.monitor.frame();
        let applying = s.monitor.applying();
        let update = frame.is_some() != c.live.is_some() || applying != c.applying;
        let changed = frame != c.live || update;
        c.live = frame;
        c.applying = applying;
        (None, changed, update)
    });
    if let Some(s) = done {
        let result = s
            .handle
            .join()
            .unwrap_or_else(|_| Err(io::Error::other("风扇调速线程异常退出，请核对各路转速。")));
        refresh_login();
        match result {
            Ok(detail) => {
                change_app(|a| {
                    a.curve.message = if detail.contains("未接管") || detail.contains("未写入")
                    {
                        "已取消，未接管风扇。"
                    } else {
                        "已停止调速，已恢复原控制模式。"
                    }
                });
                if s.exit {
                    unsafe {
                        PostMessageW(hwnd, WM_COMMAND, QUIT, 0);
                    }
                }
            }
            Err(e) => {
                change_app(|a| a.curve.message = "调速已中断，请核对温度和各路转速。");
                error(hwnd, &e.to_string());
            }
        }
    }
    if refresh_buttons {
        refresh(hwnd)
    }
    changed
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unattended_control_is_only_for_the_approved_tray_installation() {
        for tray in [false, true] {
            for sandbox in [false, true] {
                for admin in [false, true] {
                    for login in [
                        FanLogin::On,
                        FanLogin::Off,
                        FanLogin::Unavailable,
                        FanLogin::Changed,
                    ] {
                        assert_eq!(
                            eligible(tray, sandbox, admin, login),
                            tray && !sandbox && admin && login == FanLogin::On
                        );
                    }
                }
            }
        }
    }
}
