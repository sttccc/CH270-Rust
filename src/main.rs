#![windows_subsystem = "windows"]

mod check;
mod ui;
use ch270::sensors::FanSession;
use std::{env, io, process::ExitCode};
use windows_sys::Win32::System::Console::{
    ATTACH_PARENT_PROCESS, AttachConsole, GetStdHandle, STD_OUTPUT_HANDLE,
};

// Reject mixed invocations before handing off to another parser (including
// --check --test). A fan session never starts the screen or tray worker.
fn fan_route(args: &[String]) -> io::Result<Option<FanSession>> {
    for session in FanSession::ALL {
        if args.iter().any(|arg| arg == session.argument()) {
            if args.len() != 1 {
                return Err(io::Error::other("风扇验证和风扇接管参数只能单独使用"));
            }
            return Ok(Some(session));
        }
    }
    Ok(None)
}

fn main() -> ExitCode {
    let args: Vec<_> = env::args().skip(1).collect();
    let option = args.first().map(String::as_str);
    let fan = fan_route(&args);
    let cli = matches!(
        option,
        Some("--check" | "--licenses" | "--verify" | "--check-renderer")
    ) || fan.is_err();
    if cli {
        // GUI binaries do not inherit a console. Respect a redirected stdout.
        unsafe {
            if GetStdHandle(STD_OUTPUT_HANDLE).is_null() {
                AttachConsole(ATTACH_PARENT_PROCESS);
            }
        }
    }
    let result = match fan {
        Err(e) => Err(e),
        Ok(Some(session)) => session.run(),
        Ok(None) => match option {
            Some("--check") => check::run(),
            Some("--verify" | "--licenses" | "--check-renderer") if args.len() != 1 => {
                Err(io::Error::other("该选项不能与其他参数组合"))
            }
            Some("--verify") => {
                ch270::sensors::verify_bundle().map(|()| println!("CH270 collector OK"))
            }
            Some("--licenses") => check::licenses(),
            Some("--check-renderer") => ui::check_renderer(),
            _ => ui::run(),
        },
    };
    if let Err(e) = result {
        if cli {
            eprintln!("{e}");
        } else {
            ui::error(std::ptr::null_mut(), &e.to_string());
        }
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fan_sessions_are_exclusive_and_never_inferred_from_normal_options() {
        assert_eq!(fan_route(&[]).unwrap(), None);
        for arg in [
            "--preview",
            "--tray",
            "--software",
            "--check",
            "--test",
            "--configure-login",
        ] {
            assert_eq!(fan_route(&[arg.into()]).unwrap(), None);
            for mode in FanSession::ALL {
                let flag = mode.argument();
                assert!(fan_route(&[flag.into(), arg.into()]).is_err());
                assert!(fan_route(&[arg.into(), flag.into()]).is_err());
            }
        }
        for (flag, session) in [
            ("--fan-demo", FanSession::Demo),
            ("--fan-test", FanSession::Supervised),
            ("--fan-curve-demo", FanSession::CurveDemo),
            ("--fan-curve", FanSession::Curve),
            ("--fan-manual-demo", FanSession::ManualDemo),
            ("--fan-manual", FanSession::Manual),
            ("--fan-auto-demo", FanSession::AutoDemo),
            ("--fan-auto", FanSession::Auto),
        ] {
            assert_eq!(fan_route(&[flag.into()]).unwrap(), Some(session));
            for other in FanSession::ALL {
                assert!(fan_route(&[flag.into(), other.argument().into()]).is_err());
            }
            assert!(fan_route(&["--check".into(), "--test".into(), flag.into()]).is_err());
        }
    }
}
