//! Core part of `gameplay_transport::quest_callbacks::endurance`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;
use std::collections::HashMap;
use world_callbacks::BEAT_SECONDS;
use world_callbacks::Endurance;

pub struct Watch {
    pub actor: ExactActorRef,
    rule: Endurance,
    counted: u32,
    pub passed: bool,
    inside: bool,
    /// The next beat inside the room; outside it only looks whether the player is still online.
    next_beat_us: u64,
}

/// One entry per session and trial. An idle one stays only when its trial is passed.
#[derive(Default)]
pub struct Trials(pub HashMap<(GameSessionId, String), Watch>);

const OUTSIDE_US: u64 = 60_000_000;

pub struct Beat {
    pub session: GameSessionId,
    pub at: Position,
    pub effect: Option<u16>,
    pub text: Option<String>,
}

impl Trials {
    pub fn start(
        &mut self,
        (actor, session): (ExactActorRef, GameSessionId),
        rule: &Endurance,
        now: u64,
    ) {
        let watch = self
            .0
            .entry((session, rule.trial.clone()))
            .or_insert_with(|| Watch {
                actor,
                rule: rule.clone(),
                counted: 0,
                passed: false,
                inside: true,
                next_beat_us: now,
            });
        watch.actor = actor;
        watch.counted = 0;
        watch.inside = true;
        watch.next_beat_us = now;
    }

    pub fn passed(&self, actor: ExactActorRef, session: GameSessionId, trial: &str) -> bool {
        self.0
            .get(&(session, trial.to_owned()))
            .is_some_and(|watch| watch.actor == actor && watch.passed)
    }

    pub fn next_due(&self) -> Option<u64> {
        self.0.values().map(|watch| watch.next_beat_us).min()
    }

    /// One pass over the players in a trial. `position` is None for one who is gone.
    pub fn beat(
        &mut self,
        now: u64,
        position: impl Fn(ExactActorRef, GameSessionId) -> Option<Position>,
    ) -> Vec<Beat> {
        let mut beats = Vec::new();
        self.0.retain(|(session, _), watch| {
            let due = watch.next_beat_us;
            if due > now {
                return true;
            }
            let Some(at) = position(watch.actor, *session) else {
                return false;
            };
            if !watch.inside || !watch.rule.contains(at) {
                watch.inside = false;
                watch.next_beat_us = now.saturating_add(OUTSIDE_US);
                return watch.passed;
            }
            watch.counted = watch.counted.saturating_add(BEAT_SECONDS);
            let line = watch
                .rule
                .messages
                .iter()
                .find(|message| message.at_seconds == watch.counted)
                // Crystal movements_tar.lua:59-60 speaks the last line only once.
                .filter(|message| message.at_seconds < watch.rule.seconds || !watch.passed);
            watch.passed |= watch.counted >= watch.rule.seconds;
            // A late pass keeps the beat of the room and never beats twice for lost time.
            let period = u64::from(BEAT_SECONDS) * 1_000_000;
            let next = due.saturating_add(period);
            watch.next_beat_us = if next > now {
                next
            } else {
                now.saturating_add(period)
            };
            beats.push(Beat {
                session: *session,
                at,
                effect: line.and_then(|line| line.effect).or(watch.rule.effect),
                text: line.map(|line| line.text.clone()),
            });
            true
        });
        beats
    }
}

impl PendingCallbacks {
    pub fn start_endurance(
        &self,
        player: (ExactActorRef, GameSessionId),
        callback: &Callback,
        now: u64,
    ) -> bool {
        let Some(rule) = &callback.effects.endurance else {
            return false;
        };
        self.endurance
            .lock()
            .map(|mut trials| trials.start(player, rule, now))
            .is_ok()
    }

    /// True when the row waits for no trial or its player passed it.
    pub fn endurance_permits(
        &self,
        (actor, session): (ExactActorRef, GameSessionId),
        callback: &Callback,
    ) -> bool {
        callback
            .effects
            .requires_endurance
            .as_deref()
            .is_none_or(|trial| {
                self.endurance
                    .lock()
                    .is_ok_and(|trials| trials.passed(actor, session, trial))
            })
    }

    pub fn next_endurance_due_us(&self) -> Option<u64> {
        self.endurance.lock().ok()?.next_due()
    }
}
