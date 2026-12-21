#![windows_subsystem = "windows"]

mod ui;

fn main() {
    if let Err(e) = ui::run() {
        ui::error(std::ptr::null_mut(), &e.to_string());
    }
}
