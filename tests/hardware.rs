//! Optional read-only integration tests for a Windows PC with CH270 DIGITAL.
//! Run with 'cargo test --test hardware -- --ignored --test-threads=1'.
use ch270::{
    bridge::Bridge,
    display,
    model::{CpuField, Page, Settings},
    runner::{Output, Worker},
};
use std::{
    thread,
    time::{Duration, Instant},
};

#[test]
#[ignore = "requires CH270 DIGITAL and a running local JZFS Sensor Bridge v2"]
fn local_device_and_sensor_service() {
    let info = display::probe().unwrap();
    assert_eq!(info.product, "CH270-DIGITAL");
    assert_eq!(info.report_len, 64);
    let mut bridge = Bridge::connect().unwrap();
    for _ in 0..2 {
        let snap = bridge.snapshot().unwrap();
        assert!(snap.cpu.is_some() && snap.gpu.is_some());
        assert!(snap.fans.contains_key("CPU"));
    }
}

#[test]
#[ignore = "requires CH270 DIGITAL and a running local JZFS Sensor Bridge v2"]
fn preview_updates_settings_without_writing() {
    let mut s = Settings::default();
    let worker = Worker::start(s.clone(), true);
    let wait_for = |page| {
        let end = Instant::now() + Duration::from_secs(5);
        loop {
            let status = worker.status();
            if status.page == page && status.output == Output::Preview {
                break;
            }
            assert!(Instant::now() < end, "waiting for {page:?}, got {status:?}");
            thread::sleep(Duration::from_millis(50));
        }
    };
    wait_for(Page::CpuFan);
    worker.resume();
    wait_for(Page::CpuFan);
    assert!(worker.status().snapshot.cpu.unwrap().watts <= 1500);
    // Keep watching through every former page duration, not just the first tick.
    for _ in 0..16 {
        thread::sleep(Duration::from_millis(500));
        let status = worker.status();
        assert_eq!(status.output, Output::Preview);
        assert_eq!(status.page, Page::CpuFan);
        assert!(status.snapshot.fans.contains_key("CPU"));
    }
    s.cpu_field = CpuField::Clock;
    worker.update(&s);
    wait_for(Page::CpuClock);
    s.mode = ch270::model::Mode::Gpu;
    worker.update(&s);
    wait_for(Page::Gpu);
    s.mode = ch270::model::Mode::Cpu;
    worker.update(&s);
    wait_for(Page::CpuClock);
    s.enabled = false;
    worker.update(&s);
    wait_for(Page::Off);
}
