//! Sign-in and interactive control share the same in-window editor and worker.
//! Only an approved, live four-channel session may resume after a clean release.
use super::recovery::Decision;
use super::*;
use windows_sys::Win32::System::{
    StationsAndDesktops::{GetThreadDesktop, GetUserObjectInformationW, UOI_IO},
    Threading::GetCurrentThreadId,
};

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
    change_app(|a| update_approval(&mut a.curve, value));
}
fn update_approval(c: &mut Editor, value: FanLogin) {
    if value != FanLogin::On {
        c.automatic.cancel();
        if c.login == FanLogin::On {
            cancel_discovery(c);
        }
    }
    c.login = value;
}
fn cancel_discovery(c: &mut Editor) {
    if c.session
        .as_ref()
        .is_some_and(|s| s.monitor.discovery().is_some())
    {
        stop(c);
    }
}
pub(in crate::ui) fn schedule_login(tray: bool) {
    refresh_login();
    change_app(|a| {
        if eligible(tray, a.preview, a.admin, a.curve.login) && !a.curve.invalid {
            a.curve.automatic.sign_in(Instant::now());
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
        c.automatic.cancel();
        c.message = "";
        c.handoff = Default::default();
        c.session = Some(Session {
            handle,
            monitor,
            stopping: false,
            stalled: false,
            attempt: 0,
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
                    // Withdraw an in-flight start before touching the marker.
                    change_app(|a| {
                        a.curve.automatic.cancel();
                        cancel_discovery(&mut a.curve);
                    });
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
            FAN_DIRECT if with_app(|a| a.curve.pending() || a.curve.open()) => cancel(),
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
fn stop(c: &mut Editor) {
    if let Some(s) = c.session.as_mut() {
        c.live = None;
        c.applying = false;
        s.stopping = true;
        s.monitor.stop();
    }
}
pub(in crate::ui) fn cancel() {
    change_app(|a| {
        a.curve.automatic.cancel();
        stop(&mut a.curve);
    });
}

pub(in crate::ui) fn interrupt(hwnd: HWND, reason: Pause) {
    change_app(|a| {
        let c = &mut a.curve;
        let active = eligible(true, a.preview, a.admin, c.login)
            && !c.invalid
            && !c.applying
            && c.session.as_ref().is_some_and(|s| {
                !s.stopping
                    && !s.exit
                    && !s.handle.is_finished()
                    && !s.monitor.applying()
                    && s.monitor
                        .frame()
                        .is_some_and(|f| f.lanes.iter().all(Option::is_some))
            });
        c.handoff = Default::default();
        c.automatic.pause(reason, active);
        stop(c);
    });
    refresh(hwnd);
}

pub(in crate::ui) fn resume(hwnd: HWND, reason: Pause) {
    change_app(|a| a.curve.automatic.resume(reason, Instant::now()));
    refresh(hwnd);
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
// Avoid starting the privileged helper on a locked or non-interactive
// desktop. The helper also validates its own desktop before touching hardware.
fn on_input_desktop() -> bool {
    unsafe {
        let desktop = GetThreadDesktop(GetCurrentThreadId());
        let mut input = 0i32;
        let mut needed = 0;
        !desktop.is_null()
            && GetUserObjectInformationW(
                desktop,
                UOI_IO,
                (&mut input as *mut i32).cast(),
                size_of::<i32>() as u32,
                &mut needed,
            ) != 0
            && input != 0
    }
}

fn poll_login(hwnd: HWND) {
    let decision = change_app(|a| {
        let c = &mut a.curve;
        if !c.pending() || c.open() {
            return Decision::Wait;
        }
        let snap = &a.status.snapshot;
        let (cpu, gpu) = snap.curve_temperatures();
        let needs_gpu = c.saved.curves.source.iter().any(|s| *s != FanInput::Cpu);
        let ready = cpu.is_some() && (!needs_gpu || gpu.is_some()) && !snap.fans.is_empty();
        c.automatic.poll(Instant::now(), ready, on_input_desktop)
    });
    match decision {
        Decision::Wait => return,
        Decision::Expired => {
            change_app(|a| a.curve.message = "接管等待超时，请检查桌面和读数后重新开始。")
        }
        Decision::Start => {
            // run_integrated rechecks the task, marker and exact saved
            // curves. A failed or cancelled attempt cannot self-schedule.
            if with_app(|a| eligible(true, a.preview, a.admin, a.curve.login))
                && let Err(e) = start(true)
            {
                refresh(hwnd);
                tray::update(hwnd, false);
                error(hwnd, &e.to_string());
                return;
            }
        }
    }
    refresh(hwnd);
}
pub(in crate::ui) fn poll_session(hwnd: HWND) -> bool {
    poll_login(hwnd);
    let (done, changed, refresh_buttons) = change_app(|a| {
        let c = &mut a.curve;
        let Some(s) = c.session.as_mut() else {
            return (None, false, false);
        };
        if s.handle.is_finished() {
            c.live = None;
            c.applying = false;
            c.saved.fixed = [None; 4];
            c.draft.fixed = [None; 4];
            return (c.session.take(), true, true);
        }
        if s.stopping {
            return (None, false, false);
        }
        if s.monitor.feedback_expired() {
            // The helper owns the hardware until release is acknowledged.
            // Request an orderly stop and keep the session, even if blocked.
            s.stalled = true;
            s.stopping = true;
            s.monitor.stop();
            c.automatic.cancel();
            c.live = None;
            c.applying = false;
            return (None, true, true);
        }
        let frame = s.monitor.frame();
        let applying = s.monitor.applying();
        let attempt = if frame.is_none() {
            s.monitor.discovery().unwrap_or(0)
        } else {
            0
        };
        let update =
            frame.is_some() != c.live.is_some() || applying != c.applying || attempt != s.attempt;
        s.attempt = attempt;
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
        change_app(|a| {
            let c = &mut a.curve;
            if result.is_err() {
                c.release_error = true;
            } else if matches!(result, Ok(FanOutcome::Restored)) {
                c.release_error = false;
            }
            c.handoff
                .complete(matches!(result, Ok(FanOutcome::Restored)) && !s.stalled);
            c.automatic
                .complete(result.as_ref().ok().copied(), Instant::now());
        });
        match result {
            Ok(outcome) => {
                change_app(|a| {
                    a.curve.message = match outcome {
                        FanOutcome::Untouched => "已取消，未接管风扇。",
                        FanOutcome::Restored if s.stalled => "调速反馈超时，已恢复原控制模式。",
                        FanOutcome::Restored => "已停止调速，已恢复原控制模式。",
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
                // A modal alert runs its own message loop. Publish the actual
                // state before showing it, including when started in the tray.
                refresh(hwnd);
                tray::update(hwnd, false);
                error(hwnd, &e.to_string());
                return true;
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
    fn upgrade_rejects_unconfirmed_release_or_manually_stopped_approved_curves() {
        let mut c = Editor::new(true);
        assert!(!c.available_for_upgrade());
        c.login = FanLogin::On;
        assert!(!c.available_for_upgrade());
        c.login = FanLogin::Off;
        assert!(c.available_for_upgrade());
        c.release_error = true;
        assert!(!c.available_for_upgrade());
        c.release_error = false;
        c.draft.fixed[1] = Some(50);
        assert!(!c.available_for_upgrade());
    }

    #[test]
    fn revocation_cancels_an_uncommitted_session_and_clears_stale_display_data() {
        let mut c = Editor::new(true);
        c.login = FanLogin::On;
        c.session = Some(Session {
            handle: thread::spawn(|| Ok(FanOutcome::Untouched)),
            monitor: FanMonitor::default(),
            stopping: false,
            stalled: false,
            attempt: 2,
            exit: false,
        });
        c.live = Some(FanFrame {
            cpu: 410,
            gpu: None,
            lanes: [None; 4],
        });
        assert_eq!(c.status(), "重试 2/3");
        update_approval(&mut c, FanLogin::Off);
        assert_eq!(c.status(), "正在恢复");
        assert!(c.live.is_none());
        assert!(!c.pending());
        let s = c.session.take().unwrap();
        assert_eq!(s.handle.join().unwrap().unwrap(), FanOutcome::Untouched);
    }

    #[test]
    fn revocation_invalidates_an_interrupted_session_even_if_reenabled() {
        let mut c = Editor::new(true);
        let now = Instant::now();
        for state in [FanLogin::Off, FanLogin::Changed, FanLogin::Unavailable] {
            update_approval(&mut c, FanLogin::On);
            c.automatic.pause(Pause::Sleep, true);
            update_approval(&mut c, state);
            update_approval(&mut c, FanLogin::On);
            c.automatic.complete(Some(FanOutcome::Restored), now);
            c.automatic.resume(Pause::Sleep, now);
            assert!(!c.pending());
        }
    }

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
