use crate::{
    bridge::Bridge,
    display::{self, Frame, Screen},
    model::{Page, Settings, Snapshot},
    win,
};
use std::{
    io,
    sync::{
        Arc, Mutex,
        mpsc::{self, RecvTimeoutError},
    },
    thread,
    time::{Duration, Instant},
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
}

impl Default for Status {
    fn default() -> Self {
        Self {
            snapshot: Snapshot::default(),
            page: Page::Off,
            output: Output::Starting,
            sensor_issue: None,
        }
    }
}

#[derive(Default)]
struct Controller {
    source: Option<Bridge>,
    screen: Option<Screen>,
    last_page: Option<Page>,
}

impl Controller {
    fn sample(&mut self) -> io::Result<Snapshot> {
        if self.source.is_none() {
            self.source = Some(Bridge::connect()?);
        }
        self.source.as_mut().unwrap().snapshot()
    }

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

    fn tick(&mut self, s: &Settings, preview: bool) -> Status {
        let mut status = Status::default();
        match self.sample() {
            Ok(snapshot) => status.snapshot = snapshot,
            Err(err) => {
                self.source = None;
                status.sensor_issue = Some(match err.kind() {
                    io::ErrorKind::NotFound => "未找到 JZFS 传感器服务".to_owned(),
                    io::ErrorKind::PermissionDenied => "无法访问 JZFS 传感器服务".to_owned(),
                    _ => format!("传感器暂不可用 · {err}"),
                });
            }
        }
        status.page = Page::select(s, &status.snapshot);
        status.output = match self.output(s, &status, preview) {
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
        status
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

pub struct Worker {
    changes: mpsc::Sender<Option<Settings>>,
    status: Arc<Mutex<Status>>,
    handle: Option<thread::JoinHandle<()>>,
}

impl Worker {
    pub fn start(mut settings: Settings, preview: bool) -> Self {
        let (changes, commands) = mpsc::channel::<Option<Settings>>();
        let status = Arc::new(Mutex::new(Status::default()));
        let visible = Arc::clone(&status);
        let handle = thread::spawn(move || {
            let mut controller = Controller::default();
            let mut next = Instant::now();
            loop {
                let current = controller.tick(&settings, preview);
                *visible.lock().unwrap() = current;
                next += Duration::from_secs(1);
                if next < Instant::now() {
                    // Avoid catch-up bursts after a suspend/resume or a timeout.
                    next = Instant::now() + Duration::from_secs(1);
                }
                match commands.recv_timeout(next.saturating_duration_since(Instant::now())) {
                    Ok(Some(updated)) => {
                        settings = updated;
                        next = Instant::now();
                    }
                    Err(RecvTimeoutError::Timeout) => {}
                    _ => break,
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
        let _ = self.changes.send(Some(settings.clone()));
    }
    pub fn status(&self) -> Status {
        self.status.lock().unwrap().clone()
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.changes.send(None);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}
