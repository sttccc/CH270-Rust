#![windows_subsystem = "windows"]

mod check;
mod ui;
use std::{env, io, process::ExitCode};
use windows_sys::Win32::System::Console::{
    ATTACH_PARENT_PROCESS, AttachConsole, GetStdHandle, STD_OUTPUT_HANDLE,
};

fn main() -> ExitCode {
    let mut args = env::args().skip(1);
    let first = args.next();
    let option = first.as_deref();
    let cli = matches!(
        option,
        Some("--check" | "--licenses" | "--verify" | "--check-renderer")
    );
    if cli {
        // GUI binaries do not inherit a console. Respect a redirected stdout.
        unsafe {
            if GetStdHandle(STD_OUTPUT_HANDLE).is_null() {
                AttachConsole(ATTACH_PARENT_PROCESS);
            }
        }
    }
    let result = match option {
        Some("--check") => check::run(),
        Some("--verify" | "--licenses" | "--check-renderer") if args.next().is_some() => {
            Err(io::Error::other("该选项不能与其他参数组合"))
        }
        Some("--verify") => {
            ch270::sensors::verify_bundle().map(|()| println!("CH270 collector OK"))
        }
        Some("--licenses") => check::licenses(),
        Some("--check-renderer") => ui::check_renderer(),
        _ => ui::run(),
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
