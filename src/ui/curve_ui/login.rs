//! A login task gets exactly one opportunity. Subsequent ticks only observe
//! the session. Errors, stopping and closing it never schedule another write.
use super::*;
use std::time::Duration;

fn login_mode(
    tray: bool,
    preview: bool,
    simulation: bool,
    admin: bool,
    permission: FanLogin,
) -> Option<FanSession> {
    match (tray, preview, simulation, admin, permission) {
        (true, true, true, _, _) => Some(FanSession::AutoDemo),
        (true, false, false, true, FanLogin::On) => Some(FanSession::Auto),
        _ => None,
    }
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

pub(in crate::ui) fn schedule_login(tray: bool, simulation: bool) {
    refresh_login();
    change_app(|a| {
        if login_mode(tray, a.preview, simulation, a.admin, a.curve.login).is_some() {
            a.curve.pending = Some(Instant::now());
        }
    });
}

fn open(hwnd: HWND, mode: FanSession) {
    if with_app(|a| a.curve.open()) {
        return;
    }
    let monitor = FanMonitor::default();
    let observer = monitor.clone();
    match thread::Builder::new()
        .name("fan-login".into())
        .spawn(move || mode.run_login(&observer))
    {
        Ok(handle) => change_app(|a| {
            a.curve.session = Some(Session {
                handle,
                monitor,
                background: true,
            })
        }),
        Err(e) => error(hwnd, &format!("无法启动调速。{e}")),
    }
    refresh(hwnd);
}

pub(super) fn poll(hwnd: HWND) {
    let Some((since, preview, ready)) = with_app(|a| {
        a.curve.pending.map(|at| {
            let snap = &a.status.snapshot;
            (
                at,
                a.preview,
                snap.cpu.is_some() && snap.gpu.is_some() && !snap.fans.is_empty(),
            )
        })
    }) else {
        return;
    };
    // Let the regular display worker and device drivers finish cold startup.
    // It is NOT the source of the decision to write. The helper always
    // verifies its own hardware identity and fresh feedback before claiming.
    let wait = if preview {
        1
    } else if ready {
        4
    } else {
        18
    };
    if since.elapsed() < Duration::from_secs(wait) {
        return;
    }
    change_app(|a| a.curve.pending = None);
    if since.elapsed() > Duration::from_secs(30) {
        refresh(hwnd);
        return;
    }
    if let Some(mode) = with_app(|a| login_mode(true, a.preview, preview, a.admin, a.curve.login)) {
        open(hwnd, mode);
    }
}

pub(in crate::ui) fn login_command(hwnd: HWND, id: usize) {
    if !with_app(|a| a.enabled(id)) {
        return;
    }
    match id {
        FAN_LOGIN if with_app(|a| a.panel == Panel::FanControl && !a.preview && a.admin) => {
            let enable = with_app(|a| a.curve.login != FanLogin::On);
            if enable
                && unsafe {
                    MessageBoxW(
                        hwnd,
                        w!(
                            "登录后按已保存的自动曲线接管 CPU_FAN 和 SYS_FAN1、2、4。请确认这四路接线和曲线均已验证，无其他软件调速。SYS_FAN3 和 PUMP_SYS 不写入。是否启用？"
                        ),
                        w!("登录自动接管"),
                        MB_YESNO | MB_DEFBUTTON2 | MB_ICONQUESTION,
                    )
                } != IDYES
            {
                return;
            }
            if let Err(e) = FanLogin::set(enable) {
                error(hwnd, &e.to_string());
            }
            refresh_login();
        }
        FAN_DIRECT if with_app(|a| a.curve.pending.is_some()) => {
            change_app(|a| a.curve.pending = None);
        }
        FAN_DIRECT if with_app(|a| a.curve.background()) => {
            if !session_action(true) {
                error(hwnd, "调速窗口尚未就绪或正在关闭。请核对状态后再停止。");
            }
        }
        FAN_DIRECT if with_app(|a| !a.preview && a.admin && a.curve.login == FanLogin::On) => {
            open(hwnd, FanSession::Auto);
        }
        _ => return,
    }
    refresh(hwnd);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_background_opt_in_can_start_a_real_controller() {
        for tray in [false, true] {
            for preview in [false, true] {
                for demo in [false, true] {
                    for admin in [false, true] {
                        for state in [
                            FanLogin::Unavailable,
                            FanLogin::Off,
                            FanLogin::On,
                            FanLogin::Changed,
                        ] {
                            let mode = login_mode(tray, preview, demo, admin, state);
                            assert_eq!(
                                mode == Some(FanSession::Auto),
                                tray && !preview && !demo && admin && state == FanLogin::On
                            );
                            assert_eq!(mode == Some(FanSession::AutoDemo), tray && preview && demo);
                        }
                    }
                }
            }
        }
    }
}
