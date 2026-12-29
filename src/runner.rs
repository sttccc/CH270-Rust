use crate::{
    display::{self, Frame, Screen},
    model::{Mode, Page, SensorConfig, Settings, Snapshot, Source},
    sensors::Sensors,
    win,
};
use std::{
    io,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, RecvTimeoutError},
    },
    thread,
    time::{Duration, Instant, SystemTime},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Output {
    Starting,
    Active,
    Vendor,
    Preview,
    Unavailable(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Status {
    pub snapshot: Snapshot,
    pub page: Page,
    pub output: Output,
    pub sensor_issue: Option<String>,
    pub active: Option<Source>,
    pub note: Option<String>,
}

impl Default for Status {
    fn default() -> Self {
        Self {
            snapshot: Snapshot::default(),
            page: Page::Off,
            output: Output::Starting,
            sensor_issue: None,
            active: None,
            note: None,
        }
    }
}

#[derive(Default)]
struct Controller {
    source: Sensors,
    screen: Option<Screen>,
    last_page: Option<Page>,
}

impl Controller {
    fn release(&mut self) {
        self.screen = None;
        self.last_page = None;
    }

    fn output(
        &mut self,
        settings: &Settings,
        status: &Status,
        preview: bool,
    ) -> io::Result<Output> {
        // Probe only when sharing the desktop with the original app. In
        // control mode the actual write is also guarded just before WriteFile.
        if preview || (self.screen.is_none() && win::vendor_running()?) {
            self.release();
            display::probe()?;
            return Ok(if preview {
                Output::Preview
            } else {
                Output::Vendor
            });
        }
        if self.screen.is_none() {
            self.screen = Some(Screen::connect()?);
        }
        let frame = Frame::encode(status.page, settings, &status.snapshot);
        self.screen.as_mut().unwrap().send(&frame)?;
        self.last_page = Some(status.page);
        Ok(Output::Active)
    }

    fn read(&mut self, s: &Settings) -> Status {
        let snapshot = self.source.read_groups(s, None);
        let primary = snapshot.group(s.display_group());
        Status {
            page: Page::select(s, &snapshot),
            active: primary.source,
            note: primary.note.clone(),
            sensor_issue: if s.mode == Mode::Psu {
                None
            } else {
                primary.issue.clone()
            },
            snapshot,
            ..Default::default()
        }
    }

    fn present(&mut self, s: &Settings, status: &mut Status, preview: bool) {
        status.output = match self.output(s, status, preview) {
            Ok(out) => out,
            Err(e) => {
                self.release();
                if e.kind() == io::ErrorKind::ResourceBusy {
                    Output::Vendor
                } else {
                    Output::Unavailable(e.to_string())
                }
            }
        };
    }

    fn shutdown(&mut self) {
        // Leave the vendor in control if it has started in the meantime.
        if let (Some(screen), Some(page)) = (&mut self.screen, self.last_page)
            && page != Page::Off
        {
            let _ = screen.send(&Frame::off());
        }
    }
}

// Wall time includes sleep even on machines where a timeout stops counting.
// A clock adjustment also invalidates a delta from the previous observation.
fn interrupted(previous: SystemTime, now: SystemTime) -> bool {
    !now.duration_since(previous)
        .is_ok_and(|elapsed| elapsed < Duration::from_secs(5))
}

enum Command {
    Settings(Box<Settings>),
    Resume,
    Stop,
}

// Changes to the requested source and publishing a completed frame use
// the same short lock. No driver, USB or child-process call holds it.
#[derive(Default)]
struct Published {
    current: Status,
    captured: Option<SystemTime>,
    source: Source,
    sensors: SensorConfig,
}

impl Published {
    fn get(&self, now: SystemTime) -> Status {
        if self.captured.is_some_and(|t| interrupted(t, now)) {
            return Status {
                output: Output::Unavailable("采集已中断，暂时隐藏过期读数".into()),
                ..Default::default()
            };
        }
        self.current.clone()
    }
    fn clear(&mut self) {
        self.current = Status::default();
        self.captured = None;
    }
    fn change(&mut self, s: &Settings) {
        if self.source != s.source
            || self.sensors.routes != s.sensors.routes
            || self.sensors.bindings != s.sensors.bindings
        {
            self.clear();
            self.source = s.source;
            self.sensors = s.sensors.clone();
        } else {
            self.current.page = Page::select(s, &self.current.snapshot);
        }
    }
}

pub struct Worker {
    changes: mpsc::Sender<Command>,
    storage: Arc<AtomicBool>,
    status: Arc<Mutex<Published>>,
    handle: Option<thread::JoinHandle<()>>,
}

impl Worker {
    pub fn start(mut settings: Settings, preview: bool) -> Self {
        let (changes, commands) = mpsc::channel();
        let status = Arc::new(Mutex::new(Published {
            source: settings.source,
            sensors: settings.sensors.clone(),
            ..Default::default()
        }));
        let visible = Arc::clone(&status);
        let storage = Arc::new(AtomicBool::new(false));
        let watch_storage = Arc::clone(&storage);
        let handle = thread::spawn(move || {
            let mut controller = Controller::default();
            let mut last = None;
            let mut pending = None;
            loop {
                let mut reset = false;
                for cmd in pending.take().into_iter().chain(commands.try_iter()) {
                    match cmd {
                        Command::Settings(updated) => settings = *updated,
                        Command::Resume => reset = true,
                        Command::Stop => {
                            controller.shutdown();
                            return;
                        }
                    }
                }
                if reset || last.is_some_and(|t| interrupted(t, SystemTime::now())) {
                    // Release USB and the bridge, including the old LHM process.
                    // A new helper warms up on two post-resume observations.
                    visible.lock().unwrap().clear();
                    controller = Controller::default();
                    last = None;
                }
                let start = Instant::now();
                let started = SystemTime::now();
                controller.source.storage = watch_storage.load(Ordering::Relaxed);
                let mut current = controller.read(&settings);
                // A power broadcast, shutdown or settings change can arrive while
                // a driver is blocked. Never present that in-flight sample.
                pending = commands.try_recv().ok();
                let captured = SystemTime::now();
                if pending.is_some() || last.is_some_and(|t| interrupted(t, captured)) {
                    continue;
                }
                if interrupted(started, captured) {
                    // A slow first enumeration can take up to 12 s. Discard
                    // its sample, then read the warmed-up helper again instead
                    // of repeatedly restarting a slow machine at login.
                    last = Some(captured);
                    continue;
                }
                controller.present(&settings, &mut current, preview);
                last = Some(captured);
                {
                    let mut published = visible.lock().unwrap();
                    // A settings change or wake may also arrive during USB I/O.
                    // Do not restore the old frame after the UI invalidated it.
                    pending = commands.try_recv().ok();
                    if pending.is_some() || interrupted(captured, SystemTime::now()) {
                        continue;
                    }
                    published.current = current;
                    published.captured = Some(captured);
                }
                let period = Duration::from_secs(1);
                let delay = period.checked_sub(start.elapsed()).unwrap_or(period);
                match commands.recv_timeout(delay) {
                    Ok(cmd) => pending = Some(cmd),
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => break,
                }
            }
            controller.shutdown();
        });
        Self {
            changes,
            storage,
            status,
            handle: Some(handle),
        }
    }
    /// The next normal sample observes this flag. Opening a detail view must
    /// not wake the output worker or send an additional HID report.
    pub fn watch_storage(&self, visible: bool) {
        self.storage.store(visible, Ordering::Relaxed);
    }
    pub fn update(&self, settings: &Settings) {
        let mut published = self.status.lock().unwrap();
        published.change(settings);
        let _ = self
            .changes
            .send(Command::Settings(Box::new(settings.clone())));
    }
    pub fn resume(&self) {
        let mut published = self.status.lock().unwrap();
        published.clear();
        let _ = self.changes.send(Command::Resume);
    }
    pub fn status(&self) -> Status {
        self.status.lock().unwrap().get(SystemTime::now())
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.changes.send(Command::Stop);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn old_samples_expire_even_if_a_driver_blocks_and_source_changes_clear_immediately() {
        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(500);
        let mut published = Published {
            current: Status {
                snapshot: Snapshot {
                    cpu: Some(crate::model::Metrics {
                        watts: 36,
                        ..Default::default()
                    }),
                    ..Default::default()
                },
                active: Some(Source::PawnIo),
                output: Output::Active,
                ..Default::default()
            },
            captured: Some(now),
            source: Source::Auto,
            sensors: SensorConfig::default(),
        };
        assert!(
            published
                .get(now + Duration::from_millis(4999))
                .snapshot
                .cpu
                .is_some()
        );
        for t in [now - Duration::from_secs(1), now + Duration::from_secs(5)] {
            let stale = published.get(t);
            assert_eq!(stale.snapshot, Snapshot::default());
            assert_eq!(stale.page, Page::Off);
            assert!(matches!(stale.output, Output::Unavailable(_)));
        }
        published.change(&Settings::default());
        assert_eq!(published.get(now).page, Page::CpuFan);
        published.change(&Settings {
            source: Source::Hwinfo,
            ..Default::default()
        });
        assert_eq!(published.get(now), Status::default());
    }
    #[test]
    fn changing_a_route_or_binding_invalidates_old_points_but_not_a_rename() {
        use crate::model::{Hardware, Target};
        let mut s = Settings::default();
        let mut published = Published::default();
        published.current.active = Some(Source::DeepCool);
        s.sensors.aliases.insert("A".into(), "CPU".into());
        published.change(&s);
        assert_eq!(published.current.active, Some(Source::DeepCool));
        s.sensors.routes.insert(Hardware::Gpu, Source::Nvml);
        published.change(&s);
        assert_eq!(published.current, Status::default());
        published.current.active = Some(Source::Nvml);
        s.sensors.bindings.insert(Target::GpuLoad, "B".into());
        published.change(&s);
        assert_eq!(published.current, Status::default());
    }
    #[test]
    fn normal_ticks_keep_history_but_sleep_and_clock_adjustments_reset_it() {
        let t = SystemTime::UNIX_EPOCH + Duration::from_secs(500);
        assert!(!interrupted(t, t + Duration::from_millis(1200)));
        assert!(interrupted(t, t + Duration::from_secs(5)));
        assert!(interrupted(t, t + Duration::from_secs(3600)));
        assert!(interrupted(t, t - Duration::from_secs(2)));
    }
}
