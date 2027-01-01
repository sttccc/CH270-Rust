use crate::{
    curves::{History, Input},
    display::{self, Frame, Screen},
    model::{Hardware, Mode, Page, SensorConfig, Settings, Snapshot, Source, Target},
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

// A missing base must not slow down the sensor loop, nor require USB
// enumeration every second. A device change bypasses the remaining delay.
#[derive(Default)]
struct Reconnect {
    failure: Option<(Instant, String)>,
    delay: u64,
}

impl Reconnect {
    fn waiting(&self, now: Instant) -> Option<Output> {
        self.failure
            .as_ref()
            .filter(|(at, _)| now < *at)
            .map(|(_, reason)| Output::Unavailable(reason.clone()))
    }
    fn failed(&mut self, now: Instant, reason: String) {
        self.delay = (self.delay * 2).clamp(1, 8);
        self.failure = Some((now + Duration::from_secs(self.delay), reason));
    }
}

#[derive(Default)]
struct Controller {
    reconnect: Reconnect,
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
        valid: impl FnOnce() -> bool,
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
        if !self.screen.as_mut().unwrap().send_if(&frame, valid)? {
            return Ok(Output::Starting);
        }
        self.last_page = Some(status.page);
        Ok(Output::Active)
    }

    fn read(&mut self, s: &Settings, preview_stop: Option<&AtomicBool>) -> Status {
        let snapshot = self.source.read_groups(s, None, preview_stop);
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

    fn present(
        &mut self,
        s: &Settings,
        status: &mut Status,
        preview: bool,
        valid: impl FnOnce() -> bool,
    ) {
        if let Some(output) = self.reconnect.waiting(Instant::now()) {
            status.output = output;
            return;
        }
        status.output = match self.output(s, status, preview, valid) {
            Ok(out) => {
                self.reconnect = Reconnect::default();
                out
            }
            Err(e) => {
                self.release();
                if e.kind() == io::ErrorKind::ResourceBusy {
                    self.reconnect = Reconnect::default();
                    Output::Vendor
                } else {
                    self.reconnect.failed(Instant::now(), e.to_string());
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
    Suspend,
    Resume,
    Stop,
}

const HISTORY_INPUTS: [(Input, Target); 2] =
    [(Input::Cpu, Target::CpuTemp), (Input::Gpu, Target::GpuTemp)];

// Changes to the requested source and publishing a completed frame use
// the same short lock. No driver, USB or child-process call holds it.
#[derive(Default)]
struct Published {
    sleeping: bool,
    history: History,
    history_sources: [Option<Source>; HISTORY_INPUTS.len()],
    current: Arc<Status>,
    captured: Option<SystemTime>,
    last_success: [Option<SystemTime>; Hardware::ALL.len()],
    source: Source,
    sensors: SensorConfig,
    fan: String,
}

impl Published {
    fn publish(&mut self, mut current: Status, captured: SystemTime) {
        // Remember each provider across missing frames and unrelated settings
        // changes. An automatic switch must not join two different sources.
        for ((input, target), last) in HISTORY_INPUTS.into_iter().zip(&mut self.history_sources) {
            if let Some(source) = current.snapshot.group(target.hardware()).source {
                if last.is_some_and(|previous| previous != source) {
                    self.history.invalidate(input);
                }
                *last = Some(source);
            }
        }
        let (cpu, gpu) = current.snapshot.curve_temperatures();
        self.history.push(captured, cpu, gpu);
        // Only accepted frames advance the clock. Unrequested storage has
        // neither a source nor an issue and keeps its previous observation.
        for (g, last) in current
            .snapshot
            .groups
            .iter_mut()
            .zip(&mut self.last_success)
        {
            if last.is_some_and(|t| t > captured) {
                *last = None;
            }
            if g.issue.is_some() {
                g.last_success = *last;
            } else if g.source.is_some() {
                *last = Some(captured);
            }
        }
        self.current = Arc::new(current);
        self.captured = Some(captured);
    }

    fn get(&self, now: SystemTime) -> Arc<Status> {
        if self.captured.is_some_and(|t| interrupted(t, now)) {
            let mut stale = Status {
                output: Output::Unavailable("采集已中断，暂时隐藏过期读数".into()),
                ..Default::default()
            };
            for (i, g) in self.current.snapshot.groups.iter().enumerate() {
                if g.source.is_some() || g.issue.is_some() {
                    let group = &mut stale.snapshot.groups[i];
                    group.issue = Some("采集已中断，等待新读数".into());
                    group.last_success = self.last_success[i].filter(|&t| t <= now);
                }
            }
            return Arc::new(stale);
        }
        Arc::clone(&self.current)
    }
    fn clear_frame(&mut self) {
        self.current = Arc::default();
        self.captured = None;
    }
    fn clear(&mut self) {
        self.clear_frame();
        self.history = History::default();
        self.history_sources = Default::default();
    }
    fn change(&mut self, s: &Settings) {
        if self.fan != s.fan {
            self.last_success[Hardware::Fans as usize] = None;
            self.fan.clone_from(&s.fan);
        }
        if self.source != s.source
            || self.sensors.routes != s.sensors.routes
            || self.sensors.bindings != s.sensors.bindings
        {
            // A different route or measurement invalidates only its own
            // history, even when another group is currently offline.
            let route_changed =
                |h| self.sensors.routes.get(&h).copied().unwrap_or(self.source) != s.source_for(h);
            let binding_changed = |target: &Target| {
                self.sensors.bindings.get(target) != s.sensors.bindings.get(target)
            };
            for h in Hardware::ALL {
                if route_changed(h) {
                    self.last_success[h as usize] = None;
                }
            }
            for target in Target::ALL {
                if binding_changed(target) {
                    self.last_success[target.hardware() as usize] = None;
                }
            }
            for ((input, target), last) in HISTORY_INPUTS.into_iter().zip(&mut self.history_sources)
            {
                if route_changed(target.hardware()) || binding_changed(&target) {
                    self.history.invalidate(input);
                    *last = None;
                }
            }
            self.clear_frame();
            self.source = s.source;
            self.sensors = s.sensors.clone();
        } else {
            let page = Page::select(s, &self.current.snapshot);
            if self.current.page != page {
                Arc::make_mut(&mut self.current).page = page;
            }
        }
    }
}

pub struct Worker {
    changes: mpsc::Sender<Command>,
    background: Arc<AtomicBool>,
    storage: Arc<AtomicBool>,
    topology: Arc<AtomicBool>,
    preview_stop: Option<Arc<AtomicBool>>,
    status: Arc<Mutex<Published>>,
    handle: Option<thread::JoinHandle<()>>,
}

impl Worker {
    pub fn for_app(settings: Settings, sandbox: bool) -> Self {
        if !sandbox {
            return Self::start(settings, false);
        }
        // An isolated developer harness must never open a board or USB handle.
        Self {
            changes: mpsc::channel().0,
            status: Arc::new(Mutex::new(Published::default())),
            background: Arc::default(),
            storage: Arc::new(AtomicBool::new(false)),
            topology: Arc::default(),
            preview_stop: None,
            handle: None,
        }
    }

    pub fn start(mut settings: Settings, preview: bool) -> Self {
        let (changes, commands) = mpsc::channel();
        let status = Arc::new(Mutex::new(Published {
            source: settings.source,
            sensors: settings.sensors.clone(),
            fan: settings.fan.clone(),
            ..Default::default()
        }));
        let visible = Arc::clone(&status);
        let storage = Arc::new(AtomicBool::new(false));
        let background = Arc::new(AtomicBool::new(false));
        let hidden = Arc::clone(&background);
        let watch_storage = Arc::clone(&storage);
        let topology = Arc::new(AtomicBool::new(false));
        let changed = Arc::clone(&topology);
        let preview_stop = preview.then(|| Arc::new(AtomicBool::new(false)));
        let stop = preview_stop.clone();
        let handle = thread::spawn(move || {
            let mut controller = Controller::default();
            let mut last = None;
            let mut pending = None;
            let mut sleeping = false;
            loop {
                let mut reset = false;
                for cmd in pending.take().into_iter().chain(commands.try_iter()) {
                    match cmd {
                        Command::Settings(updated) => settings = *updated,
                        Command::Suspend => sleeping = true,
                        Command::Resume => {
                            sleeping = false;
                            reset = true;
                        }
                        Command::Stop => {
                            controller.shutdown();
                            return;
                        }
                    }
                }
                if sleeping {
                    // No polling or heartbeat writes while asleep. Process
                    // settings and Stop even if Resume never arrives.
                    controller = Controller::default();
                    last = None;
                    let Ok(cmd) = commands.recv() else { return };
                    pending = Some(cmd);
                    continue;
                }
                if reset || last.is_some_and(|t| interrupted(t, SystemTime::now())) {
                    // Release USB and the bridge, including the old LHM process.
                    // A new helper warms up on two post-resume observations.
                    visible.lock().unwrap().clear();
                    controller = Controller {
                        source: Sensors::after_resume(SystemTime::now()),
                        ..Controller::default()
                    };
                    last = None;
                }
                let start = Instant::now();
                let started = SystemTime::now();
                controller.source.background = hidden.load(Ordering::Relaxed);
                controller.source.storage =
                    !controller.source.background && watch_storage.load(Ordering::Relaxed);
                let mut current = controller.read(&settings, stop.as_deref());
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
                if changed.swap(false, Ordering::Relaxed) {
                    controller.reconnect = Reconnect::default();
                }
                controller.present(&settings, &mut current, preview, || {
                    pending = commands.try_recv().ok();
                    pending.is_none() && !interrupted(started, SystemTime::now())
                });
                last = Some(captured);
                {
                    let mut published = visible.lock().unwrap();
                    // A settings change or wake may also arrive during USB I/O.
                    // Do not restore the old frame after the UI invalidated it.
                    pending = pending.or_else(|| commands.try_recv().ok());
                    if pending.is_some() || interrupted(started, SystemTime::now()) {
                        continue;
                    }
                    published.publish(current, captured);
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
            background,
            storage,
            topology,
            preview_stop,
            status,
            handle: Some(handle),
        }
    }
    /// The next normal sample observes this flag. Opening a detail view must
    /// not wake the output worker or send an additional HID report.
    pub fn set_background(&self, hidden: bool) {
        // Change the next normal sample without waking or restarting the worker.
        self.background.store(hidden, Ordering::Relaxed);
    }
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
    pub fn devices_changed(&self) {
        self.topology.store(true, Ordering::Relaxed);
    }
    pub fn suspended(&self) -> bool {
        self.status.lock().unwrap().sleeping
    }
    pub fn suspend(&self) {
        let mut published = self.status.lock().unwrap();
        published.sleeping = true;
        published.clear();
        let _ = self.changes.send(Command::Suspend);
    }
    pub fn resume(&self) {
        let mut published = self.status.lock().unwrap();
        published.sleeping = false;
        published.clear();
        let _ = self.changes.send(Command::Resume);
    }
    pub fn status(&self) -> Status {
        Arc::unwrap_or_clone(self.shared_status())
    }
    /// Polling twice between captures shares all point data. Check freshness
    /// on every poll, including while the collector is blocked.
    pub fn shared_status(&self) -> Arc<Status> {
        self.status.lock().unwrap().get(SystemTime::now())
    }
    pub fn status_with_history(&self) -> (Status, History) {
        let (current, history) = self.shared_status_with_history();
        (Arc::unwrap_or_clone(current), history)
    }
    /// Keep the live legend and chart in sync even if a sample arrives mid-poll.
    pub fn shared_status_with_history(&self) -> (Arc<Status>, History) {
        let published = self.status.lock().unwrap();
        (published.get(SystemTime::now()), published.history.clone())
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        // Queue Stop first, so a cancelled preview read is always discarded.
        let _ = self.changes.send(Command::Stop);
        if let Some(stop) = &self.preview_stop {
            stop.store(true, Ordering::Relaxed);
        }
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
            current: Arc::new(Status {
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
            }),
            captured: Some(now),
            source: Source::Auto,
            sensors: SensorConfig::default(),
            ..Default::default()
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
        assert_eq!(*published.get(now), Status::default());
    }
    #[test]
    fn changing_a_route_or_binding_invalidates_old_points_but_not_a_rename() {
        use crate::model::{Hardware, Target};
        let mut s = Settings::default();
        let mut published = Published::default();
        Arc::make_mut(&mut published.current).active = Some(Source::DeepCool);
        s.sensors.aliases.insert("A".into(), "CPU".into());
        published.change(&s);
        assert_eq!(published.current.active, Some(Source::DeepCool));
        s.sensors.routes.insert(Hardware::Gpu, Source::Nvml);
        published.change(&s);
        assert_eq!(*published.current, Status::default());
        Arc::make_mut(&mut published.current).active = Some(Source::Nvml);
        s.sensors.bindings.insert(Target::GpuLoad, "B".into());
        published.change(&s);
        assert_eq!(*published.current, Status::default());
    }
    #[test]
    fn normal_ticks_keep_history_but_sleep_and_clock_adjustments_reset_it() {
        let t = SystemTime::UNIX_EPOCH + Duration::from_secs(500);
        assert!(!interrupted(t, t + Duration::from_millis(1200)));
        assert!(interrupted(t, t + Duration::from_secs(5)));
        assert!(interrupted(t, t + Duration::from_secs(3600)));
        assert!(interrupted(t, t - Duration::from_secs(2)));
    }

    #[test]
    fn only_complete_published_groups_advance_last_success() {
        let t = SystemTime::UNIX_EPOCH + Duration::from_secs(500);
        let mut published = Published::default();
        let mut good = Status::default();
        for h in [Hardware::Cpu, Hardware::Gpu, Hardware::Storage] {
            good.snapshot.groups[h as usize].source = Some(Source::Hwinfo);
        }
        let mut partial = good.clone();
        partial.snapshot.groups[Hardware::Cpu as usize].issue = Some("缺少 CPU 频率".into());
        partial.snapshot.groups[Hardware::Storage as usize] = Default::default();
        published.publish(partial.clone(), t);
        assert_eq!(
            published.current.snapshot.group(Hardware::Cpu).last_success,
            None
        );

        let t1 = t + Duration::from_secs(1);
        published.publish(good.clone(), t1);
        // Identical healthy frames should not trigger a repaint.
        assert_eq!(*published.current, good);
        let t2 = t1 + Duration::from_secs(1);
        published.publish(partial, t2);
        assert_eq!(
            published.current.snapshot.group(Hardware::Cpu).last_success,
            Some(t1)
        );
        let interrupted = published.get(t2 + Duration::from_secs(5));
        assert_eq!(
            interrupted.snapshot.group(Hardware::Gpu).last_success,
            Some(t2)
        );
        assert_eq!(
            interrupted.snapshot.group(Hardware::Cpu).last_success,
            Some(t1)
        );
        assert!(
            interrupted
                .snapshot
                .group(Hardware::Storage)
                .issue
                .is_none()
        );

        published.clear(); // resume removes old data, not the last valid time
        let mut failure = Status::default();
        for g in &mut failure.snapshot.groups {
            g.issue = Some("服务已断开".into());
        }
        published.publish(failure.clone(), t + Duration::from_secs(60));
        assert_eq!(
            published
                .current
                .snapshot
                .group(Hardware::Storage)
                .last_success,
            Some(t1)
        );
        assert_eq!(
            published.current.snapshot.group(Hardware::Gpu).last_success,
            Some(t2)
        );
        published.publish(good.clone(), t + Duration::from_secs(61));
        assert_eq!(*published.current, good);
        published.publish(failure, t); // clock moved backwards
        assert!(
            published
                .current
                .snapshot
                .groups
                .iter()
                .all(|g| g.last_success.is_none())
        );
    }

    #[test]
    fn route_or_binding_changes_forget_only_the_affected_groups_history() {
        let t = Some(SystemTime::UNIX_EPOCH);
        let mut s = Settings::default();
        s.sensors.routes.insert(Hardware::Gpu, Source::Nvml);
        let mut published = Published {
            fan: s.fan.clone(),
            sensors: s.sensors.clone(),
            last_success: [t; Hardware::ALL.len()],
            ..Default::default()
        };
        s.sensors.aliases.insert("cpu".into(), "CPU".into());
        published.change(&s);
        assert_eq!(published.last_success, [t; Hardware::ALL.len()]);
        s.sensors.routes.insert(Hardware::Memory, Source::PawnIo);
        s.sensors.bindings.insert(Target::CpuPower, "watts".into());
        s.fan = "System 1".into();
        published.change(&s);
        assert_eq!(published.last_success, [None, t, t, None, t, None]);
        s.source = Source::Hwinfo;
        published.change(&s);
        assert_eq!(published.last_success, [None, t, None, None, None, None]);
    }

    fn readings(cpu: Source, gpu: Source) -> Status {
        let mut frame = Status::default();
        frame.snapshot.groups[Hardware::Cpu as usize].source = Some(cpu);
        frame.snapshot.groups[Hardware::Gpu as usize].source = Some(gpu);
        frame.snapshot.cpu = Some(crate::model::Metrics {
            temp_c: 42.,
            ..Default::default()
        });
        frame.snapshot.gpu = Some(crate::model::Metrics {
            temp_c: 57.,
            ..Default::default()
        });
        frame
    }

    #[test]
    fn polls_share_a_frame_until_an_actual_change_and_preserve_previous_readers() {
        let mut settings = Settings::default();
        let worker = Worker::for_app(settings.clone(), true);
        let mut frame = readings(Source::PawnIo, Source::Nvml);
        frame.page = Page::CpuFan;
        let now = SystemTime::now();
        worker.status.lock().unwrap().publish(frame, now);
        let first = worker.shared_status();
        let (same, chart) = worker.shared_status_with_history();
        assert!(Arc::ptr_eq(&first, &same));
        assert_eq!(chart.recent(now).next(), Some((0, Some(42.), Some(57.))));
        let mut owned = worker.status();
        owned.snapshot.cpu = None;
        assert!(first.snapshot.cpu.is_some());
        assert_ne!(owned, *first);

        settings.sensors.aliases.insert("A".into(), "CPU".into());
        worker.update(&settings);
        assert!(Arc::ptr_eq(&first, &worker.shared_status()));
        settings.enabled = false;
        worker.update(&settings);
        let off = worker.shared_status();
        assert!(!Arc::ptr_eq(&first, &off));
        assert_eq!(off.page, Page::Off);
        assert_eq!(first.page, Page::CpuFan);

        worker.resume();
        let (cleared, chart) = worker.shared_status_with_history();
        assert_eq!(*cleared, Status::default());
        assert_eq!(chart.recent(now).count(), 0);
        assert!(off.snapshot.cpu.is_some());
    }

    #[test]
    fn temperature_history_only_tracks_relevant_settings() {
        let mut published = Published::default();
        let mut settings = Settings::default();
        let t = SystemTime::UNIX_EPOCH;
        published.publish(readings(Source::PawnIo, Source::Nvml), t);
        settings
            .sensors
            .routes
            .insert(Hardware::Fans, Source::PawnIo);
        settings
            .sensors
            .bindings
            .insert(Target::CpuPower, "power".into());
        settings
            .sensors
            .bindings
            .insert(Target::GpuHotspot, "hotspot".into());
        published.change(&settings);
        assert_eq!(*published.get(t), Status::default());
        assert_eq!(
            published.history.recent(t).next(),
            Some((0, Some(42.), Some(57.)))
        );

        settings
            .sensors
            .bindings
            .insert(Target::CpuTemp, "die".into());
        published.change(&settings);
        assert_eq!(
            published.history.recent(t).next(),
            Some((0, None, Some(57.)))
        );

        let now = t + Duration::from_secs(1);
        published.publish(readings(Source::PawnIo, Source::Nvml), now);
        settings
            .sensors
            .routes
            .insert(Hardware::Gpu, Source::Hwinfo);
        published.change(&settings);
        assert_eq!(
            published.history.recent(now).collect::<Vec<_>>(),
            [(0, Some(42.), None)]
        );
    }

    #[test]
    fn auto_switches_invalidate_only_the_changed_trace_even_after_a_gap() {
        let mut published = Published::default();
        let t = SystemTime::UNIX_EPOCH;
        published.publish(readings(Source::PawnIo, Source::Nvml), t);
        let next = t + Duration::from_secs(1);
        published.publish(readings(Source::Hwinfo, Source::Nvml), next);
        assert_eq!(
            published.history.recent(next).next(),
            Some((1, None, Some(57.)))
        );

        published.publish(Status::default(), next + Duration::from_secs(1));
        let now = next + Duration::from_secs(2);
        published.publish(readings(Source::Hwinfo, Source::PawnIo), now);
        assert_eq!(
            published.history.recent(now).collect::<Vec<_>>(),
            [(2, Some(42.), None), (0, Some(42.), Some(57.))]
        );
    }

    #[test]
    fn suspended_frames_are_hidden_and_device_events_never_request_a_sample() {
        let mut worker = Worker::for_app(Settings::default(), true);
        let (tx, rx) = mpsc::channel();
        worker.changes = tx;
        worker
            .status
            .lock()
            .unwrap()
            .publish(readings(Source::PawnIo, Source::Nvml), SystemTime::now());
        worker.suspend();
        assert!(matches!(rx.recv(), Ok(Command::Suspend)));
        assert!(worker.suspended());
        assert_eq!(worker.status(), Status::default());
        assert_eq!(
            worker
                .status_with_history()
                .1
                .recent(SystemTime::now())
                .count(),
            0
        );
        worker.devices_changed();
        worker.devices_changed();
        assert!(rx.try_recv().is_err());
        assert!(worker.topology.swap(false, Ordering::Relaxed));
        worker.resume();
        assert!(matches!(rx.recv(), Ok(Command::Resume)));
        assert!(!worker.suspended());
        assert_eq!(worker.status(), Status::default());
    }

    #[test]
    fn disconnected_base_has_bounded_retry_and_early_reconnect() {
        let mut retry = Reconnect::default();
        let mut now = Instant::now();
        for delay in [1, 2, 4, 8, 8] {
            assert_eq!(retry.waiting(now), None);
            retry.failed(now, "USB".into());
            now += Duration::from_secs(delay);
            assert_eq!(
                retry.waiting(now - Duration::from_millis(1)),
                Some(Output::Unavailable("USB".into()))
            );
        }
        retry = Reconnect::default();
        assert_eq!(retry.waiting(now - Duration::from_secs(5)), None);
        retry.failed(now, "unplugged".into());
        assert_eq!(retry.waiting(now + Duration::from_secs(1)), None);
    }

    #[test]
    fn paired_status_and_history_drop_old_data_on_clock_reversal_and_resume() {
        let (changes, _commands) = mpsc::channel();
        let worker = Worker {
            changes,
            background: Arc::default(),
            storage: Arc::default(),
            topology: Arc::default(),
            preview_stop: None,
            status: Arc::default(),
            handle: None,
        };
        let now = SystemTime::now();
        let frame = readings(Source::PawnIo, Source::Nvml);
        {
            let mut published = worker.status.lock().unwrap();
            published.publish(frame.clone(), now + Duration::from_secs(2));
            published.publish(frame.clone(), now);
        }
        let (latest, chart) = worker.status_with_history();
        assert_eq!(latest, frame);
        assert_eq!(
            chart.recent(now).collect::<Vec<_>>(),
            [(0, Some(42.), Some(57.))]
        );
        worker.resume();
        let (latest, chart) = worker.status_with_history();
        assert_eq!(latest, Status::default());
        assert_eq!(chart.recent(now).count(), 0);
    }
}
