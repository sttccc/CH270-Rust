//! A single session and its telemetry remain independent of the polling
//! collector, whose shutdown timeout can force it to exit during a device read.
use super::FanFrame;
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicU32, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

const FRAME_TTL: Duration = Duration::from_secs(3);
// Two valid requests can be nearly four seconds apart with a slow bus.
// A dropped UI frame must not cancel a healthy control session.
const HEARTBEAT_TIMEOUT_MS: u64 = 5_000;
fn ticks() -> u64 {
    unsafe { windows_sys::Win32::System::SystemInformation::GetTickCount64() }
}

/// Best-effort readings remain independent of the integrated control queue.
/// Dropping a frame is preferable to delaying a control response for the UI.
#[derive(Default)]
struct Observed {
    pid: AtomicU32,
    heartbeat: AtomicU64,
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
        self.0
            .heartbeat
            .store(if frame.is_some() { ticks() } else { 0 }, Ordering::Release);
        if let Ok(mut current) = self.0.frame.try_lock() {
            *current = frame.map(|v| (Instant::now(), v));
        }
    }
    /// Only a previously active session can time out. Missing an observation
    /// during publication, activation or release is not evidence of a stall.
    pub fn feedback_expired(&self) -> bool {
        self.expired_at(ticks())
    }
    fn expired_at(&self, now: u64) -> bool {
        let last = self.0.heartbeat.load(Ordering::Acquire);
        last != 0 && self.pid() != 0 && now.saturating_sub(last) >= HEARTBEAT_TIMEOUT_MS
    }
    pub fn frame(&self) -> Option<FanFrame> {
        let (at, frame) = (*self.0.frame.try_lock().ok()?)?;
        (self.pid() != 0
            && self.0.heartbeat.load(Ordering::Acquire) != 0
            && at.elapsed() < FRAME_TTL)
            .then_some(frame)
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
            assert!(!m.feedback_expired());
            let held = m.0.frame.lock().unwrap();
            m.update(Some(frame)); // GUI holds a lock, skip this notification
            assert!(!m.feedback_expired());
            drop(held);
            assert_eq!(m.frame(), None);
            m.update(Some(frame));
            assert_eq!(m.frame(), Some(frame));
            assert!(!m.feedback_expired());
            *m.0.frame.lock().unwrap() = Some((Instant::now() - Duration::from_secs(4), frame));
            assert_eq!(m.frame(), None);
            assert!(!m.feedback_expired()); // no recent UI frame, valid heartbeat
            m.0.heartbeat.store(1000, Ordering::Release);
            assert!(!m.expired_at(5_999));
            assert!(m.expired_at(6_000));
            let held = m.0.frame.lock().unwrap();
            m.update(Some(frame)); // heartbeats survive UI lock contention
            assert!(!m.feedback_expired());
            drop(held);
            m.update(Some(frame));
            let held = m.0.frame.lock().unwrap();
            m.update(None);
            drop(held);
            assert!(m.frame().is_none());
        }
        assert_eq!(m.pid(), 0);
        assert!(!m.feedback_expired());
        assert_eq!(m.frame(), None);
    }
}
