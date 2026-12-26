use crate::{
    display::{self, Frame, Screen},
    model::{Page, Settings, Snapshot, Source},
    sensors::Sensors,
    win,
};
use std::{
    io,
    sync::{
        Arc, Mutex,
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
        let mut status = Status::default();
        match self.source.sample(s) {
            Ok(sample) => {
                status.active = Some(sample.active);
                status.snapshot = sample.snapshot;
                status.note = sample.note;
            }
            Err(err) => {
                status.sensor_issue = Some(err.to_string());
            }
        }
        status.page = Page::select(s, &status.snapshot);
        status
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
    Settings(Settings),
    Resume,
    Stop,
}

pub struct Worker {
    changes: mpsc::Sender<Command>,
    status: Arc<Mutex<Status>>,
    handle: Option<thread::JoinHandle<()>>,
}

impl Worker {
    pub fn start(mut settings: Settings, preview: bool) -> Self {
        let (changes, commands) = mpsc::channel();
        let status = Arc::new(Mutex::new(Status::default()));
        let visible = Arc::clone(&status);
        let handle = thread::spawn(move || {
            let mut controller = Controller::default();
            let mut last = None;
            let mut pending = None;
            loop {
                let mut reset = false;
                for cmd in pending.take().into_iter().chain(commands.try_iter()) {
                    match cmd {
                        Command::Settings(updated) => settings = updated,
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
                    *visible.lock().unwrap() = Status::default();
                    controller = Controller::default();
                    last = None;
                }
                let start = Instant::now();
                let mut current = controller.read(&settings);
                // A power broadcast, shutdown or settings change can arrive while
                // a driver is blocked. Never present that in-flight sample.
                pending = commands.try_recv().ok();
                if pending.is_some() || last.is_some_and(|t| interrupted(t, SystemTime::now())) {
                    continue;
                }
                controller.present(&settings, &mut current, preview);
                *visible.lock().unwrap() = current;
                last = Some(SystemTime::now());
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
            status,
            handle: Some(handle),
        }
    }
    pub fn update(&self, settings: &Settings) {
        let _ = self.changes.send(Command::Settings(settings.clone()));
    }
    pub fn resume(&self) {
        *self.status.lock().unwrap() = Status::default();
        let _ = self.changes.send(Command::Resume);
    }
    pub fn status(&self) -> Status {
        self.status.lock().unwrap().clone()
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
    fn normal_ticks_keep_history_but_sleep_and_clock_adjustments_reset_it() {
        let t = SystemTime::UNIX_EPOCH + Duration::from_secs(500);
        assert!(!interrupted(t, t + Duration::from_millis(1200)));
        assert!(interrupted(t, t + Duration::from_secs(5)));
        assert!(interrupted(t, t + Duration::from_secs(3600)));
        assert!(interrupted(t, t - Duration::from_secs(2)));
    }
}
