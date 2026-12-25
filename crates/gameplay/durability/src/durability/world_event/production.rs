//! Shared world production with timed batches, interruption and shipment.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub enum Phase {
    #[default]
    Filling,
    Treading,
    Interrupted(Supply),
    Ready,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum Supply {
    Sugar,
    Water,
    Pests,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Action {
    Deposit,
    Tread,
    Supply(Supply),
    Ship,
}

#[derive(Clone, Copy)]
pub struct Rules {
    pub load: u16,
    pub treads: u16,
    pub interruptions: &'static [(u16, Supply)],
    pub deadline_seconds: i64,
    pub shipments: u16,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct Batch {
    pub phase: Phase,
    pub berries: u16,
    pub treads: u16,
    pub deadline: i64,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct Production {
    pub batch: Batch,
    pub shipped: u16,
    pub success_at: Option<i64>,
    pub batch_number: u32,
}

impl Production {
    pub fn current(mut self, now: i64) -> Self {
        if matches!(self.batch.phase, Phase::Treading | Phase::Interrupted(_))
            && now >= self.batch.deadline
        {
            self.next_batch();
        }
        self
    }

    fn next_batch(&mut self) {
        self.batch = Batch::default();
        self.batch_number += 1;
    }

    pub fn apply(self, rules: Rules, action: Action, now: i64) -> Option<Self> {
        let mut next = self.current(now);
        if next.success_at.is_some() {
            return None;
        }
        match (next.batch.phase, action) {
            (Phase::Filling, Action::Deposit) => {
                next.batch.berries += 1;
                if next.batch.berries == rules.load {
                    next.batch.phase = Phase::Treading;
                    next.batch.deadline = now.checked_add(rules.deadline_seconds)?;
                }
            }
            (Phase::Treading, Action::Tread) => {
                next.batch.treads += 1;
                next.batch.phase = if next.batch.treads == rules.treads {
                    Phase::Ready
                } else if let Some((_, supply)) = rules
                    .interruptions
                    .iter()
                    .find(|(at, _)| *at == next.batch.treads)
                {
                    Phase::Interrupted(*supply)
                } else {
                    Phase::Treading
                };
            }
            (Phase::Interrupted(required), Action::Supply(offered)) if required == offered => {
                next.batch.phase = Phase::Treading;
            }
            (Phase::Ready, Action::Ship) => {
                next.shipped += 1;
                if next.shipped == rules.shipments {
                    next.success_at = Some(now);
                }
                next.next_batch();
            }
            _ => return None,
        }
        Some(next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn autumn_vintage_timed_production_requires_matching_supply_then_shipment()
    -> Result<(), &'static str> {
        let rules = Rules {
            load: 2,
            treads: 3,
            interruptions: &[(1, Supply::Water), (2, Supply::Pests)],
            deadline_seconds: 10,
            shipments: 1,
        };
        let full = Production::default()
            .apply(rules, Action::Deposit, 1)
            .and_then(|state| state.apply(rules, Action::Deposit, 2))
            .ok_or("fill")?;
        let waiting = full.apply(rules, Action::Tread, 3).ok_or("tread")?;
        assert_eq!(waiting.batch.phase, Phase::Interrupted(Supply::Water));
        assert!(
            waiting
                .apply(rules, Action::Supply(Supply::Sugar), 4)
                .is_none()
        );
        assert!(
            waiting
                .apply(rules, Action::Supply(Supply::Water), 12)
                .is_none()
        );
        let fresh = waiting
            .apply(rules, Action::Deposit, 12)
            .ok_or("new batch")?;
        assert_eq!(fresh.batch_number, 1);
        assert_eq!(fresh.batch.berries, 1);
        let ready = waiting
            .apply(rules, Action::Supply(Supply::Water), 4)
            .and_then(|state| state.apply(rules, Action::Tread, 5))
            .and_then(|state| state.apply(rules, Action::Supply(Supply::Pests), 6))
            .and_then(|state| state.apply(rules, Action::Tread, 7))
            .ok_or("ready")?;
        assert_eq!(ready.success_at, None);
        let shipped = ready.apply(rules, Action::Ship, 8).ok_or("ship")?;
        assert_eq!(shipped.success_at, Some(8));
        assert!(shipped.apply(rules, Action::Ship, 9).is_none());
        Ok(())
    }
}
