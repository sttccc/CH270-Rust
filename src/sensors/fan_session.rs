//! A single session and its telemetry remain independent of the polling
//! collector, whose shutdown timeout can force it to exit during a device read.
use super::FanFrame;
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicU32, Ordering},
    },
    time::{Duration, Instant},
};

/// Best-effort readings remain independent of the integrated control queue.
/// Dropping a frame is preferable to delaying a control response for the UI.
#[derive(Default)]
struct Observed {
    pid: AtomicU32,
    frame: Mutex<Option<(Instant, FanFrame)>>,
    control: super::integrated::Control,
}

#[derive(Clone, Default)]
pub struct FanMonitor(Arc<Observed>);

pub(super) struct Attached<'a>(&'a FanMonitor);

impl Drop for Attached<'_> {
    fn drop(&mut self) {
        self.0.0.pid.store(0, Ordering::Release);
        self.0.update(None);
    }
}

impl FanMonitor {
    pub(super) fn control(&self) -> &super::integrated::Control {
        &self.0.control
    }

    pub(super) fn attach(&self, pid: u32) -> Attached<'_> {
        self.0.pid.store(pid, Ordering::Release);
        Attached(self)
    }
    pub fn pid(&self) -> u32 {
        self.0.pid.load(Ordering::Acquire)
    }
    pub(super) fn update(&self, frame: Option<FanFrame>) {
        if let Ok(mut current) = self.0.frame.try_lock() {
            *current = frame.map(|v| (Instant::now(), v));
        }
    }
    pub fn frame(&self) -> Option<FanFrame> {
        let (at, frame) = (*self.0.frame.try_lock().ok()?)?;
        (self.pid() != 0 && at.elapsed() < Duration::from_secs(3)).then_some(frame)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn observer_expires_and_never_delays_the_session() {
        let m = FanMonitor::default();
        let frame = FanFrame {
            cpu: 450,
            gpu: None,
            lanes: [None; 4],
        };
        {
            let _attached = m.attach(37);
            assert_eq!(m.pid(), 37);
            let held = m.0.frame.lock().unwrap();
            m.update(Some(frame)); // GUI holds a lock, skip this notification
            drop(held);
            assert_eq!(m.frame(), None);
            m.update(Some(frame));
            assert_eq!(m.frame(), Some(frame));
            *m.0.frame.lock().unwrap() = Some((Instant::now() - Duration::from_secs(4), frame));
            assert_eq!(m.frame(), None);
            m.update(Some(frame));
        }
        assert_eq!(m.pid(), 0);
        assert_eq!(m.frame(), None);
    }
}
