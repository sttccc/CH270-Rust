//! Diagnostics share the controller executable. Only --check --test writes the base in diagnostics.
use ch270::{
    display::{self, Frame, Screen},
    model::{Metrics, Mode, Page, Settings, Snapshot, Source},
    sensors::Sensors,
    win,
};
use std::{
    env,
    fs::File,
    io::{self, Write},
    thread,
    time::{Duration, Instant},
};

const HELP: &str = "ch270.exe --check [--source auto|pawnio|hwinfo|deepcool|nvml] [--mode cpu|gpu] [--samples 1..60] [--report] [--test]\nch270.exe --verify | --licenses | --check-renderer\nch270.exe [--preview] [--tray] [--software]\nch270.exe --fan-auto-demo | --fan-auto\nch270.exe --fan-manual-demo | --fan-manual\nch270.exe --fan-demo | --fan-test | --fan-curve-demo | --fan-curve";

pub fn licenses() -> io::Result<()> {
    let dir = env::current_dir()?.join(concat!("CH270-licenses-v", env!("CARGO_PKG_VERSION")));
    std::fs::create_dir(&dir)?;
    File::create_new(dir.join("LICENSE"))?.write_all(include_bytes!("../LICENSE"))?;
    macro_rules! export {
        ($($name:literal),*) => {$(
            File::create_new(dir.join($name))?.write_all(
                include_bytes!(concat!("../sensors/notices/", $name)))?;
        )*}
    }
    export!(
        "Sources.txt",
        "Rust.txt",
        "HidSharp.txt",
        "Microsoft.txt",
        "MPL-2.0.txt",
        "LibreHardwareMonitor.txt",
        "PawnIO.Modules-0.2.11-source.zip"
    );
    println!("{}", dir.display());
    Ok(())
}

pub fn run() -> io::Result<()> {
    let mut args = env::args().skip(2);
    let mut s = Settings::load()?;
    let mut explicit_mode = false;
    let mut test = false;
    let mut report = false;
    let mut count = 1;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--test" => test = true,
            "--report" => report = true,
            "--mode" => {
                explicit_mode = true;
                s.mode = match args.next().as_deref() {
                    Some("cpu") => Mode::Cpu,
                    Some("gpu") => Mode::Gpu,
                    _ => return Err(io::Error::other(HELP)),
                }
            }
            "--samples" => {
                count = args
                    .next()
                    .and_then(|v| v.parse::<u32>().ok())
                    .filter(|v| (1..=60).contains(v))
                    .ok_or_else(|| io::Error::other(HELP))?
            }
            "--source" => {
                s.sensors = Default::default();
                s.source = match args.next().as_deref() {
                    Some("auto") => Source::Auto,
                    Some("pawnio") => Source::PawnIo,
                    Some("hwinfo") => Source::Hwinfo,
                    Some("deepcool") => Source::DeepCool,
                    Some("nvml") => Source::Nvml,
                    _ => return Err(io::Error::other(HELP)),
                }
            }
            "--help" => {
                println!("{HELP}");
                return Ok(());
            }
            _ => return Err(io::Error::other(HELP)),
        }
    }
    if s.source == Source::Nvml && !explicit_mode {
        s.mode = Mode::Gpu;
    }
    if s.source == Source::Nvml && s.mode != Mode::Gpu {
        return Err(io::Error::other("NVML 仅支持 GPU 页"));
    }
    let mut log: Box<dyn Write> = if report {
        let name = format!("ch270-report-{}.txt", std::process::id());
        let file = File::create_new(&name)?;
        println!("Report: {name}");
        Box::new(file)
    } else {
        Box::new(io::stdout())
    };
    let result = check(&s, test, count, report, &mut log);
    if let Err(e) = &result {
        writeln!(log, "Error: {e}")?;
    }
    result
}

fn check(
    s: &Settings,
    test: bool,
    count: u32,
    report: bool,
    log: &mut dyn Write,
) -> io::Result<()> {
    let vendor = win::vendor_running()?;
    writeln!(
        log,
        "CH270 {} | DeepCool.exe running = {vendor}  |  write test = {test}",
        env!("CARGO_PKG_VERSION")
    )?;
    let probe = display::probe();
    writeln!(log, "PID={} admin={}", std::process::id(), win::elevated())?;
    writeln!(log, "USB 3633:0016  {probe:?}")?;
    writeln!(
        log,
        "Mode {:?} | Source {:?} | Overrides {:?}",
        s.mode, s.source, s.sensors.routes
    )?;
    let mut sensors = Sensors::default();
    for i in 1..=count {
        if i > 1 {
            thread::sleep(Duration::from_secs(1));
        }
        let mut details = String::new();
        let result = sensors.sample_with_details(s, (report && i == 1).then_some(&mut details));
        if !details.is_empty() {
            write!(log, "{details}")?;
        }
        let sample = match result {
            Ok(sample) => sample,
            Err(err) if i < count && !test => {
                writeln!(log, "#{i} Error: {err}")?;
                continue;
            }
            Err(err) => return Err(err),
        };
        let mut sample = sample;
        let points = sample.snapshot.points.len();
        sample.snapshot.points.clear();
        writeln!(
            log,
            "#{i} {}  {:?} | {points} points",
            sample.active.label(),
            sample.snapshot
        )?;
        if let Some(note) = sample.note {
            writeln!(log, "Fallback: {note}")?;
        }
        let page = Page::select(s, &sample.snapshot);
        let preview = Frame::encode(page, s, &sample.snapshot);
        writeln!(log, "Preview {page:?}  {:02X?}", preview.bytes())?;
        log.flush()?;
    }
    if !test {
        return Ok(());
    }
    probe?;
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
    writeln!(
        log,
        "20 s display check (fixed values, not sensor readings): 44 C | 36 W | 2 % | 1105 RPM"
    )?;
    writeln!(log, "Test frame: {:02X?}", frame.bytes())?;
    let start = Instant::now();
    for t in 0..20 {
        screen.send(&frame)?;
        thread::sleep(Duration::from_secs(t + 1).saturating_sub(start.elapsed()));
    }
    let snap = match sensors.sample(s) {
        Ok(current) => current.snapshot,
        Err(err) => {
            screen.send(&Frame::off())?;
            return Err(err);
        }
    };
    let restored = Page::select(s, &snap);
    screen.send(&Frame::encode(restored, s, &snap))?;
    writeln!(
        log,
        "20 fixed frames written. Restored {restored:?} with fresh data."
    )?;
    Ok(())
}
