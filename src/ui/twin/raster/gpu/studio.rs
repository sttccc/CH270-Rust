//! Reproducible view timing and optional 32-bit BMP captures, without a window.
use crate::ui::twin::{Camera, Image, Part, Target, View, display};
use ch270::chassis::Drive;
use ch270::model::FanSlot;
use ch270::model::{Metrics, Quality, Settings, Snapshot};
use std::{
    fs::File,
    io::{self, Write},
    path::Path,
    time::{Duration, Instant},
};

const W: usize = 1200;
const H: usize = 790;
const WARMUP: usize = 10;
const FRAMES: usize = 140;

fn capture(path: &Path, img: &Image) -> io::Result<()> {
    // Top-down, uncompressed BGRA, four bytes per pixel with no row padding.
    let size = (W * H * 4) as u32;
    let mut bmp = Vec::with_capacity(size as usize + 54);
    bmp.extend(b"BM");
    for v in [
        54 + size,
        0,
        54,
        40,
        W as u32,
        -(H as i32) as u32,
        (32 << 16) | 1,
        0,
        size,
        0,
        0,
        0,
        0,
    ] {
        bmp.extend(v.to_le_bytes());
    }
    for pixel in &img.pixels {
        bmp.extend((pixel | 0xff00_0000).to_le_bytes());
    }
    assert_eq!(bmp.len(), 54 + size as usize);
    File::create_new(path)?.write_all(&bmp)
}

fn measure(
    view: &mut View,
    led: Option<[u16; 4]>,
    stage: &str,
    mut step: impl FnMut(&mut View, usize),
) {
    let mut samples = Vec::with_capacity(FRAMES);
    for i in 0..WARMUP + FRAMES {
        step(view, i);
        let start = Instant::now();
        view.draw(W, H, None, led, |img| {
            std::hint::black_box(img);
        });
        let elapsed = start.elapsed();
        assert!(view.using_gpu(), "D3D11 unavailable during {stage}");
        if i >= WARMUP {
            samples.push(elapsed.as_secs_f64() * 1000.);
        }
    }
    samples.sort_unstable_by(f64::total_cmp);
    let p50 = (samples[FRAMES / 2 - 1] + samples[FRAMES / 2]) / 2.;
    let p95 = samples[(95 * FRAMES).div_ceil(100) - 1];
    println!("studio {stage} {W}x{H} n={FRAMES} p50={p50:.5} p95={p95:.5} ms");
}

#[test]
#[ignore = "requires D3D11, uses simulated readings and no HID"]
fn fixed_scene() {
    let quality = match std::env::var("CH270_STUDIO_QUALITY").as_deref() {
        Ok("eco") => Quality::Eco,
        Ok("high") => Quality::High,
        Ok("balanced") | Err(_) => Quality::Balanced,
        Ok(other) => panic!("unexpected studio preset {other}"),
    };
    println!("studio quality {quality:?}");
    let settings = Settings {
        quality,
        ..Default::default()
    };
    let mut snap = Snapshot {
        cpu: Some(Metrics {
            temp_c: 68.,
            watts: 75,
            usage: 13,
            mhz: 5400,
        }),
        gpu: Some(Metrics {
            temp_c: 44.,
            watts: 33,
            usage: 12,
            mhz: 2752,
        }),
        fans: [(settings.fan.clone(), 1200)].into(),
        ..Default::default()
    };
    snap.gpu_detail.vram_c = Some(58.);
    let led = display(&settings, &snap);
    assert_eq!(led, Some([68, 75, 13, 1200]));
    let mut view = View::new(true);
    let front = Camera {
        yaw: 0.44,
        pitch: 0.25,
        ..Default::default()
    };
    view.camera = front;
    view.enable_motion(true);
    view.synchronize(&settings, &snap, true);
    assert!(view.spinning());
    // Establish a deterministic step origin; discard the initial long gap.
    let start = Instant::now() + Duration::from_secs(1);
    view.live.step(start);
    let mut tick = 0;
    let mut advance = |view: &mut View| {
        tick += 1;
        view.live
            .step(start + Duration::from_nanos(16_666_667 * tick));
    };
    measure(&mut view, led, "fans", |v, _| advance(v));
    let device = view
        .cache
        .borrow()
        .renderer
        .as_ref()
        .unwrap()
        .adapter_name()
        .unwrap();
    println!("D3D11 {device}, draw time incl. readback and LEDs, excluding GDI and presentation");
    measure(&mut view, led, "orbit", |v, i| {
        v.camera.yaw = front.yaw + i as f32 * std::f32::consts::TAU / FRAMES as f32;
        advance(v);
    });
    view.camera = front;
    view.enable_motion(false);
    view.live.frame.phases.fill(0.);
    measure(&mut view, led, "cached", |_, _| {});

    if let Some(dir) = std::env::var_os("CH270_STUDIO_DIR") {
        let dir = Path::new(&dir);
        for name in [
            "case",
            "oblique",
            "card",
            "pcb",
            "cpu",
            "board",
            "psu",
            "intake",
            "cooler",
            "zoom",
            "mach-front",
            "mach-back",
            "mach-side",
        ] {
            view.reset();
            match name {
                "oblique" => {
                    view.camera = Camera {
                        yaw: -0.62,
                        pitch: 0.36,
                        ..front
                    }
                }
                "mach-front" | "mach-back" | "mach-side" => {
                    view.focus_target(Target::Fan(Drive::Header(FanSlot::TopLeft as usize)));
                    view.camera = Camera {
                        yaw: match name {
                            "mach-back" => 2.73,
                            "mach-side" => -1.11,
                            _ => 0.35,
                        },
                        pitch: 0.22,
                        zoom: 3.34,
                        ..front
                    };
                }
                "card" => view.inspect(Part::Gpu, 0, 0),
                "pcb" => {
                    view.inspect(Part::Gpu, 0, 0);
                    view.toggle_gpu();
                }
                "cpu" => view.inspect(Part::Cpu, 0, 0),
                "board" => view.inspect(Part::Board, 0, 0),
                "psu" => view.inspect(Part::Psu, 0, 0),
                "intake" => view.inspect(Part::Bottom, 0, 0),
                "cooler" => view.inspect(Part::Fan, 0, 0),
                "zoom" => view.zoom(720, 505, 287),
                _ => {}
            }
            view.draw(W, H, None, led, |img| {
                capture(&dir.join(format!("{name}.bmp")), img).unwrap();
            });
            assert!(view.using_gpu());
        }
    }
}
