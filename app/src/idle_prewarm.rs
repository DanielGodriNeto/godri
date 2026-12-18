//! Debounces engine prewarming until the user has been idle for a while, so
//! startup and early typing are never stalled by `ChromiumEngine::prewarm`.

use std::time::{Duration, Instant};

/// Quiet time after the last input or UI message before idle prewarming runs.
pub const IDLE_DELAY: Duration = Duration::from_millis(1500);

/// Pending idle prewarm requests and their single coalesced deadline.
#[derive(Debug, Default)]
pub struct IdlePrewarm {
    chromium: bool,
    servo: bool,
    due: Option<Instant>,
}

impl IdlePrewarm {
    pub fn request_chromium(&mut self, now: Instant, delay: Duration) {
        self.chromium = true;
        self.arm(now, delay);
    }

    pub fn request_servo(&mut self, now: Instant, delay: Duration) {
        self.servo = true;
        self.arm(now, delay);
    }

    fn arm(&mut self, now: Instant, delay: Duration) {
        self.due = Some(now + delay);
    }

    /// Records user activity: a pending prewarm is postponed by the quiet window.
    pub fn note_activity(&mut self, now: Instant, delay: Duration) {
        if self.is_pending() {
            self.arm(now, delay);
        }
    }

    pub fn is_pending(&self) -> bool {
        self.chromium || self.servo
    }

    pub fn deadline(&self) -> Option<Instant> {
        self.is_pending().then_some(self.due).flatten()
    }

    pub fn is_due(&self, now: Instant) -> bool {
        self.is_pending() && self.due.is_some_and(|due| now >= due)
    }

    /// Clears and returns `(chromium, servo)` when the idle deadline has elapsed.
    pub fn take_due(&mut self, now: Instant) -> (bool, bool) {
        if !self.is_due(now) {
            return (false, false);
        }
        self.due = None;
        (std::mem::take(&mut self.chromium), std::mem::take(&mut self.servo))
    }

    pub fn cancel(&mut self) {
        self.chromium = false;
        self.servo = false;
        self.due = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DELAY: Duration = Duration::from_millis(1500);

    #[test]
    fn chromium_request_waits_for_the_quiet_window_and_fires_once() {
        let t0 = Instant::now();
        let mut idle = IdlePrewarm::default();
        assert_eq!(idle.deadline(), None);
        assert!(!idle.is_pending());
        idle.request_chromium(t0, DELAY);
        assert_eq!(idle.deadline(), Some(t0 + DELAY));
        assert!(idle.is_pending());
        let before = t0 + DELAY - Duration::from_millis(1);
        assert!(!idle.is_due(before));
        assert_eq!(idle.take_due(before), (false, false));
        assert!(idle.is_pending(), "early poll does not clear the request");
        assert!(idle.is_due(t0 + DELAY));
        assert_eq!(idle.take_due(t0 + DELAY), (true, false));
        assert_eq!(idle.deadline(), None);
        assert!(!idle.is_pending());
        assert_eq!(idle.take_due(t0 + DELAY), (false, false), "fires once");
    }

    #[test]
    fn activity_postpones_the_pending_prewarm() {
        let t0 = Instant::now();
        let mut idle = IdlePrewarm::default();
        idle.request_chromium(t0, DELAY);
        let acted = t0 + Duration::from_millis(500);
        idle.note_activity(acted, DELAY);
        assert_eq!(idle.deadline(), Some(acted + DELAY));
        assert_eq!(idle.take_due(t0 + DELAY), (false, false));
        assert_eq!(idle.take_due(acted + DELAY - Duration::from_millis(1)), (false, false));
        // An interaction right at the old deadline still delays the warmup.
        idle.note_activity(acted + DELAY, DELAY);
        assert_eq!(idle.take_due(acted + DELAY), (false, false));
        assert_eq!(idle.take_due(acted + DELAY + DELAY), (true, false));
    }

    #[test]
    fn activity_without_a_pending_request_arms_nothing() {
        let t0 = Instant::now();
        let mut idle = IdlePrewarm::default();
        idle.note_activity(t0, DELAY);
        assert_eq!(idle.deadline(), None);
        assert!(!idle.is_pending());
        assert_eq!(idle.take_due(t0 + DELAY), (false, false));
    }

    #[test]
    fn chromium_and_servo_requests_coalesce_into_one_idle_deadline() {
        let t0 = Instant::now();
        let mut idle = IdlePrewarm::default();
        idle.request_chromium(t0, DELAY);
        let later = t0 + Duration::from_millis(200);
        idle.request_servo(later, DELAY);
        assert_eq!(idle.deadline(), Some(later + DELAY));
        assert_eq!(idle.take_due(t0 + DELAY), (false, false));
        assert_eq!(idle.take_due(later + DELAY), (true, true));
        assert_eq!(idle.deadline(), None);
    }

    #[test]
    fn cancel_drops_pending_work_and_a_later_request_arms_again() {
        let t0 = Instant::now();
        let mut idle = IdlePrewarm::default();
        idle.request_servo(t0, DELAY);
        idle.cancel();
        assert_eq!(idle.deadline(), None);
        assert!(!idle.is_pending());
        assert_eq!(idle.take_due(t0 + DELAY), (false, false));

        idle.request_chromium(t0, DELAY);
        assert_eq!(idle.take_due(t0 + DELAY), (true, false));
        idle.request_chromium(t0 + DELAY, DELAY);
        assert_eq!(idle.deadline(), Some(t0 + DELAY + DELAY));
    }
}
