//! One-shot intent only. A power or desktop notification is never proof that
//! the previous controller restored the board. Both events can arrive first.
use super::FanOutcome;
use std::time::{Duration, Instant};

#[derive(Clone, Copy)]
pub(in crate::ui) enum Pause {
    Sleep,
    Lock,
}

#[derive(Default)]
enum State {
    #[default]
    Off,
    Releasing,
    Released,
    SignIn(Instant),
    Wake(Instant),
}

#[derive(Default)]
pub(super) struct AutoStart {
    state: State,
    sleeping: bool,
    locked: bool,
}

#[derive(Debug, PartialEq)]
pub(super) enum Decision {
    Wait,
    Start,
    Expired,
}

impl AutoStart {
    pub fn pending(&self) -> bool {
        matches!(
            self.state,
            State::SignIn(_) | State::Wake(_) | State::Released
        )
    }

    pub fn cancel(&mut self) {
        self.state = State::Off;
    }

    pub fn sign_in(&mut self, now: Instant) {
        if !self.sleeping && !self.locked {
            self.state = State::SignIn(now);
        }
    }

    pub fn pause(&mut self, reason: Pause, active_and_approved: bool) {
        match reason {
            Pause::Sleep => self.sleeping = true,
            Pause::Lock => self.locked = true,
        }
        // A second notification (lock + suspend) must preserve the first
        // release, even if the session is now stopping or has finished.
        if active_and_approved {
            self.state = State::Releasing;
        } else if matches!(self.state, State::Wake(_)) {
            // A lock notification can arrive just after automatic resume.
            self.state = State::Released;
        } else if matches!(self.state, State::SignIn(_)) {
            self.cancel();
        }
    }

    pub fn complete(&mut self, outcome: Option<FanOutcome>, now: Instant) {
        if matches!(self.state, State::Releasing) {
            if matches!(outcome, Some(FanOutcome::Restored)) {
                self.state = State::Released;
                self.schedule_if_ready(now);
            } else {
                self.cancel();
            }
        }
    }

    pub fn resume(&mut self, reason: Pause, now: Instant) {
        match reason {
            Pause::Sleep => self.sleeping = false,
            Pause::Lock => self.locked = false,
        }
        self.schedule_if_ready(now);
    }

    fn schedule_if_ready(&mut self, now: Instant) {
        if matches!(self.state, State::Released) && !self.sleeping && !self.locked {
            self.state = State::Wake(now);
        }
    }

    pub fn poll(&mut self, now: Instant, ready: bool, desktop: impl FnOnce() -> bool) -> Decision {
        let (State::SignIn(at) | State::Wake(at)) = self.state else {
            return Decision::Wait;
        };
        let elapsed = now.saturating_duration_since(at);
        // The routed display may not include every sensor. After warm-up the
        // helper still independently validates every required physical input.
        if elapsed >= Duration::from_secs(30) {
            self.cancel();
            Decision::Expired
        } else if elapsed >= Duration::from_secs(if ready { 4 } else { 18 }) && desktop() {
            self.cancel();
            Decision::Start
        } else {
            Decision::Wait
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Decision::*;
    use FanOutcome::*;
    use Pause::*;

    impl AutoStart {
        fn tick(&mut self, at: Instant) -> Decision {
            self.poll(at, true, || true)
        }
    }

    #[test]
    fn resume_requires_four_verified_releases_in_either_order() {
        for pause in [Sleep, Lock] {
            for finish_first in [true, false] {
                for outcome in [Some(Restored), Some(Untouched), None] {
                    let t = Instant::now();
                    let mut a = AutoStart::default();
                    a.pause(pause, true);
                    if finish_first {
                        a.complete(outcome, t);
                    } else {
                        a.resume(pause, t);
                    }
                    let wake = t + Duration::from_secs(120);
                    assert_eq!(a.tick(wake), Wait);
                    if finish_first {
                        a.resume(pause, wake);
                    } else {
                        a.complete(outcome, wake);
                    }
                    let ready = wake + Duration::from_secs(4);
                    assert_eq!(
                        a.tick(ready),
                        if matches!(outcome, Some(Restored)) {
                            Start
                        } else {
                            Wait
                        }
                    );
                    a.resume(pause, ready);
                    assert_eq!(a.tick(ready + Duration::from_secs(20)), Wait);
                }
            }
        }
    }

    #[test]
    fn lock_and_sleep_must_both_clear_even_after_a_long_lock() {
        for (first, last) in [(Lock, Sleep), (Sleep, Lock)] {
            let t = Instant::now();
            let mut a = AutoStart::default();
            a.pause(first, true);
            a.complete(Some(Restored), t);
            a.pause(last, false);
            a.resume(first, t);
            let unlock = t + Duration::from_secs(7200);
            assert_eq!(a.tick(unlock), Wait);
            a.resume(last, unlock);
            a.resume(first, unlock + Duration::from_secs(2));
            assert_eq!(a.tick(unlock + Duration::from_secs(3)), Wait);
            assert_eq!(a.tick(unlock + Duration::from_secs(4)), Start);
        }
    }

    #[test]
    fn delayed_lock_while_warming_up_defers_a_verified_wake_only() {
        let t = Instant::now();
        let mut a = AutoStart::default();
        a.pause(Sleep, true);
        a.complete(Some(Restored), t);
        a.resume(Sleep, t);
        assert_eq!(a.tick(t + Duration::from_secs(1)), Wait);
        a.pause(Lock, false);
        assert_eq!(a.tick(t + Duration::from_secs(8)), Wait);
        let unlocked = t + Duration::from_secs(120);
        a.resume(Lock, unlocked);
        assert_eq!(a.tick(unlocked), Wait);
        assert_eq!(a.tick(unlocked + Duration::from_secs(4)), Start);
    }

    #[test]
    fn manual_stop_exit_and_revocation_disarm_even_during_recovery() {
        let t = Instant::now();
        for cancel_at in 0..4 {
            let mut a = AutoStart::default();
            a.pause(Sleep, cancel_at != 0);
            if cancel_at == 1 {
                a.cancel();
            }
            a.complete(Some(Restored), t);
            if cancel_at == 2 {
                a.cancel();
            }
            a.resume(Sleep, t);
            if cancel_at == 3 {
                a.cancel();
            }
            assert_eq!(a.tick(t + Duration::from_secs(10)), Wait);
            assert!(!a.pending());
        }
    }

    #[test]
    fn incomplete_login_and_unpaired_notifications_do_not_arm_wake() {
        let mut a = AutoStart::default();
        let t = Instant::now();
        a.resume(Sleep, t);
        assert!(!a.pending());
        a.sign_in(t);
        a.pause(Lock, false);
        a.resume(Lock, t);
        assert_eq!(a.tick(t + Duration::from_secs(10)), Wait);
        a.pause(Sleep, true);
        a.pause(Lock, false);
        a.complete(None, t);
        a.resume(Lock, t);
        a.resume(Sleep, t);
        assert!(!a.pending());
    }

    #[test]
    fn delayed_sampling_and_unavailable_desktop_have_a_deadline() {
        let mut a = AutoStart::default();
        let t = Instant::now();
        a.sign_in(t);
        assert_eq!(a.poll(t + Duration::from_secs(17), false, || true), Wait);
        assert_eq!(a.poll(t + Duration::from_secs(18), false, || true), Start);
        assert_eq!(a.tick(t + Duration::from_secs(19)), Wait);
        a.sign_in(t);
        assert_eq!(a.poll(t + Duration::from_secs(4), true, || false), Wait);
        assert_eq!(a.tick(t + Duration::from_secs(30)), Expired);
        assert!(!a.pending());
    }
}
