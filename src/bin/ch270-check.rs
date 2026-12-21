//! With no arguments this tool never opens the HID device for writing.
use ch270::{
    bridge::Bridge,
    display::{self, Frame, Screen},
    model::{Metrics, Page, Settings, Snapshot},
    win,
};
use std::{
    env, io, thread,
    time::{Duration, Instant},
};

fn main() -> io::Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    let test = match args.as_slice() {
        [] => false,
        [s] if s == "--test" => true,
        _ => return Err(io::Error::other("用法：ch270-check.exe [--test]")),
    };
    let vendor = win::vendor_running()?;
    println!("DeepCool.exe running = {vendor}  |  write test = {test}");
    let probe = display::probe();
    println!("USB 3633:0016  {probe:?}");
    let mut bridge = Bridge::connect()?;
    let initial = bridge.snapshot()?;
    println!("SensorBridge v2  {initial:?}");
    let s = Settings::load()?;
    println!("Settings  {s:?}");
    probe?;
    let page = Page::select(&s, &initial);
    let preview = Frame::encode(page, &s, &initial);
    println!("Preview {page:?}  {:02X?}", preview.bytes());
    if !test {
        return Ok(());
    }
    let _guard = win::instance_lock()?;
    if vendor {
        return Err(io::Error::other("请先从托盘退出原厂 DeepCool"));
    }
    let mut screen = Screen::connect()?;
    // Fixed, known readings make it possible to compare the physical digits
    // without chasing moving temperatures, clocks, and RPM samples.
    let fixture = Snapshot {
        cpu: Some(Metrics {
            temp_c: 44.0,
            watts: 36,
            usage: 2,
            mhz: 5030,
        }),
        fans: [("CPU".to_string(), 1105)].into(),
        ..Snapshot::default()
    };
    let frame = Frame::encode(Page::CpuFan, &Settings::default(), &fixture);
    println!(
        "20 s display check (fixed values, not sensor readings): 44 C | 36 W | 2 % | 1105 RPM"
    );
    println!("Test frame: {:02X?}", frame.bytes());
    let start = Instant::now();
    for t in 0..20 {
        screen.send(&frame)?;
        thread::sleep(Duration::from_secs(t + 1).saturating_sub(start.elapsed()));
    }
    let snap = match bridge.snapshot().or_else(|_| Bridge::connect()?.snapshot()) {
        Ok(current) => current,
        Err(err) => {
            screen.send(&Frame::off())?;
            return Err(err);
        }
    };
    let restored = Page::select(&s, &snap);
    screen.send(&Frame::encode(restored, &s, &snap))?;
    println!("20 fixed frames written. Restored {restored:?} with fresh data.");
    Ok(())
}
