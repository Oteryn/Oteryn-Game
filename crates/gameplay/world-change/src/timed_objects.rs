//! Rules for a world occurrence whose shared objects must stay active.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Pending,
    Active,
    Failed,
    Reward,
    Closed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Window {
    pub starts_at: i64,
    pub ends_at: i64,
    pub rewards_until: i64,
    pub refresh_ms: i64,
}

impl Window {
    /// A missed deadline remains a failure after downtime. A deadline at the
    /// exact end covers the whole active interval.
    pub fn phase(self, deadlines: &[i64], now: i64) -> Phase {
        if now < self.starts_at {
            return Phase::Pending;
        }
        if deadlines
            .iter()
            .any(|&deadline| deadline < self.ends_at && deadline <= now)
        {
            return Phase::Failed;
        }
        if now < self.ends_at {
            Phase::Active
        } else if now < self.rewards_until {
            Phase::Reward
        } else {
            Phase::Closed
        }
    }

    pub fn refresh(self, deadlines: &mut [i64], index: usize, now: i64) -> bool {
        if self.phase(deadlines, now) != Phase::Active {
            return false;
        }
        let Some(deadline) = deadlines.get_mut(index) else {
            return false;
        };
        *deadline = now.saturating_add(self.refresh_ms);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timed_objects_refresh_replaces_time_and_other_object_expiry_is_terminal() {
        let window = Window {
            starts_at: 10,
            ends_at: 20,
            rewards_until: 30,
            refresh_ms: 5,
        };
        let mut deadlines = [15, 15];
        assert_eq!(window.phase(&deadlines, 9), Phase::Pending);
        assert!(window.refresh(&mut deadlines, 0, 13));
        assert_eq!(deadlines, [18, 15]);
        assert!(!window.refresh(&mut deadlines, 1, 15));
        assert_eq!(window.phase(&deadlines, 20), Phase::Failed);
    }

    #[test]
    fn timed_objects_end_boundary_and_reward_window() {
        let window = Window {
            starts_at: 10,
            ends_at: 20,
            rewards_until: 30,
            refresh_ms: 5,
        };
        let mut deadlines = [20, 21];
        assert_eq!(window.phase(&deadlines, 19), Phase::Active);
        assert_eq!(window.phase(&deadlines, 20), Phase::Reward);
        assert!(!window.refresh(&mut deadlines, 0, 20));
        assert_eq!(window.phase(&deadlines, 30), Phase::Closed);
    }
}
