//! Core part of `gameplay_transport::attack::drain::swing_skip`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::foundation::ExactActorRef;
use std::sync::Mutex;
use std::sync::PoisonError;

const REPORT_EVERY_MICROS: u64 = 1_000_000;

/// The attackers whose due swings end without a hit or a miss. The key `None` is a pass that
/// ended before it reached any attacker.
#[derive(Debug, Default)]
pub struct SwingSkips(pub Mutex<Vec<(Option<ExactActorRef>, Unfought)>>);

#[derive(Debug, Clone, Copy)]
pub struct Unfought {
    since: u64,
    reported: Option<u64>,
}

impl SwingSkips {
    fn with<T>(&self, step: impl FnOnce(&mut Vec<(Option<ExactActorRef>, Unfought)>) -> T) -> T {
        step(&mut self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// Whether this skip is reported: it lasts for `patience`, and the last line of the same
    /// attacker is a second old.
    pub fn left(&self, key: Option<ExactActorRef>, now: u64, patience: u64) -> bool {
        self.with(|entries| {
            let index = match entries.iter().position(|(held, _)| *held == key) {
                Some(index) => index,
                None => {
                    let unfought = Unfought {
                        since: now,
                        reported: None,
                    };
                    entries.push((key, unfought));
                    entries.len() - 1
                }
            };
            let unfought = &mut entries[index].1;
            if now.saturating_sub(unfought.since) < patience
                || unfought
                    .reported
                    .is_some_and(|at| now.saturating_sub(at) < REPORT_EVERY_MICROS)
            {
                return false;
            }
            unfought.reported = Some(now);
            true
        })
    }

    pub fn settled(&self, key: Option<ExactActorRef>) {
        self.with(|entries| entries.retain(|(held, _)| *held != key));
    }

    pub fn keep(&self, attackers: &[(ExactActorRef, crate::foundation::GameSessionId)]) {
        let present: std::collections::BTreeSet<_> = attackers
            .iter()
            .map(|(actor, _)| actor.placement_identity())
            .collect();
        self.with(|entries| {
            entries.retain(|(held, _)| {
                held.is_none_or(|held| present.contains(&held.placement_identity()))
            });
        });
    }
}
