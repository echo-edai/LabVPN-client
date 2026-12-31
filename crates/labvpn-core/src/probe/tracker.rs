//! 校园网状态防抖跟踪器。

use super::CampusStatus;

const ENTER_CONFIRMATIONS: u8 = 2;
const LEAVE_CONFIRMATIONS: u8 = 3;

/// 一次观测后的生效状态。
#[derive(Debug, Clone, PartialEq)]
pub struct Observation {
    /// 当前生效的校园网状态
    pub status: CampusStatus,
    /// 生效状态是否发生变化
    pub changed: bool,
}

#[derive(Debug, Clone, Copy)]
struct Pending {
    on_campus: bool,
    confirmations: u8,
}

/// 校园网状态的防抖跟踪器（纯逻辑，无 IO）。
#[derive(Debug, Clone, Default)]
pub struct CampusTracker {
    last: Option<CampusStatus>,
    pending: Option<Pending>,
}

impl CampusTracker {
    /// 返回当前生效状态。
    pub fn last(&self) -> Option<&CampusStatus> {
        self.last.as_ref()
    }

    /// 判断是否有尚未确认的状态变化。
    pub fn is_pending(&self) -> bool {
        self.pending.is_some()
    }

    /// 清空状态，下一次观测直接采用。
    pub fn reset(&mut self) {
        self.last = None;
        self.pending = None;
    }

    /// 记录一次观测并返回当前生效状态。
    pub fn observe(&mut self, status: CampusStatus) -> Observation {
        let previous = self.last.clone();
        let Some(previous) = previous.as_ref() else {
            return self.adopt(status, None);
        };
        let previous_on_campus = Some(previous.on_campus);
        if status.manual_override.is_some() || previous.manual_override.is_some() {
            return self.adopt(status, previous_on_campus);
        }
        if !status.reliable {
            let held = hold_status(previous, status);
            return self.hold(held);
        }

        if status.on_campus == previous.on_campus {
            self.pending = None;
            return self.adopt(status, Some(previous.on_campus));
        }

        let target = status.on_campus;
        let pending = match self.pending.as_mut() {
            Some(pending) if pending.on_campus == target => {
                pending.confirmations = pending.confirmations.saturating_add(1);
                *pending
            }
            _ => {
                let pending = Pending {
                    on_campus: target,
                    confirmations: 1,
                };
                self.pending = Some(pending);
                pending
            }
        };
        let required = if target {
            ENTER_CONFIRMATIONS
        } else {
            LEAVE_CONFIRMATIONS
        };
        if pending.confirmations >= required {
            self.adopt(status, previous_on_campus)
        } else {
            let held = hold_status(previous, status);
            self.hold(held)
        }
    }

    fn adopt(&mut self, status: CampusStatus, previous_on_campus: Option<bool>) -> Observation {
        let changed = match previous_on_campus {
            Some(previous) => previous != status.on_campus,
            None => true,
        };
        self.pending = None;
        self.last = Some(status.clone());
        Observation { status, changed }
    }

    fn hold(&mut self, status: CampusStatus) -> Observation {
        self.last = Some(status.clone());
        Observation {
            status,
            changed: false,
        }
    }
}

fn hold_status(previous: &CampusStatus, mut current: CampusStatus) -> CampusStatus {
    current.on_campus = previous.on_campus;
    current.confidence = previous.confidence;
    current.reliable = false;
    current
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;

    fn status(on_campus: bool, reliable: bool) -> CampusStatus {
        CampusStatus {
            on_campus,
            confidence: if on_campus { 0.9 } else { 0.1 },
            reliable,
            signals: Vec::new(),
            checked_at: Utc::now(),
            interface: Some("WLAN".to_string()),
            manual_override: None,
        }
    }

    #[test]
    fn first_observation_is_adopted_even_when_unreliable() {
        let mut tracker = CampusTracker::default();
        let observation = tracker.observe(status(false, false));
        assert!(observation.changed);
        assert!(!observation.status.on_campus);
        assert_eq!(tracker.last(), Some(&observation.status));
        assert!(!tracker.is_pending());
    }

    #[test]
    fn entering_campus_requires_two_reliable_observations() {
        let mut tracker = CampusTracker::default();
        tracker.observe(status(false, true));

        let first = tracker.observe(status(true, true));
        assert!(!first.changed);
        assert!(!first.status.on_campus);
        assert!(tracker.is_pending());

        let second = tracker.observe(status(true, true));
        assert!(second.changed);
        assert!(second.status.on_campus);
        assert!(!tracker.is_pending());
    }

    #[test]
    fn leaving_campus_requires_three_reliable_observations() {
        let mut tracker = CampusTracker::default();
        tracker.observe(status(true, true));

        let first = tracker.observe(status(false, true));
        assert!(!first.changed);
        let second = tracker.observe(status(false, true));
        assert!(!second.changed);
        assert!(tracker.is_pending());
        let third = tracker.observe(status(false, true));
        assert!(third.changed);
        assert!(!third.status.on_campus);
        assert!(!tracker.is_pending());
    }

    #[test]
    fn unreliable_observation_keeps_effective_state_and_pending_count() {
        let mut tracker = CampusTracker::default();
        tracker.observe(status(false, true));
        tracker.observe(status(true, true));

        let unknown = tracker.observe(status(true, false));
        assert!(!unknown.changed);
        assert!(!unknown.status.on_campus);
        assert_eq!(unknown.status.confidence, 0.1);
        assert!(!unknown.status.reliable);
        assert!(tracker.is_pending());

        let second = tracker.observe(status(true, true));
        assert!(second.changed);
        assert!(second.status.on_campus);
    }

    #[test]
    fn same_observation_clears_pending() {
        let mut tracker = CampusTracker::default();
        tracker.observe(status(false, true));
        tracker.observe(status(true, true));
        assert!(tracker.is_pending());

        let same = tracker.observe(status(false, true));
        assert!(!same.changed);
        assert!(!tracker.is_pending());
        assert!(!same.status.on_campus);
    }

    #[test]
    fn manual_override_is_immediate_and_cancel_returns_to_automatic_result() {
        let mut tracker = CampusTracker::default();
        tracker.observe(status(false, true));

        let manual = status(true, false).apply_manual_override(Some(true));
        let forced = tracker.observe(manual);
        assert!(forced.changed);
        assert!(forced.status.on_campus);
        assert!(forced.status.reliable);
        assert!(!tracker.is_pending());

        let automatic = tracker.observe(status(false, false));
        assert!(automatic.changed);
        assert!(!automatic.status.on_campus);
        assert!(!tracker.is_pending());
    }

    #[test]
    fn reset_makes_the_next_observation_immediate() {
        let mut tracker = CampusTracker::default();
        tracker.observe(status(true, true));
        tracker.observe(status(false, true));
        assert!(tracker.is_pending());
        tracker.reset();

        let observation = tracker.observe(status(false, false));
        assert!(observation.changed);
        assert_eq!(tracker.last(), Some(&observation.status));
        assert!(!tracker.is_pending());
    }

    #[test]
    fn returned_status_and_last_are_identical() {
        let mut tracker = CampusTracker::default();
        tracker.observe(status(true, true));
        let observation = tracker.observe(status(false, true));
        assert_eq!(tracker.last(), Some(&observation.status));
    }
}
