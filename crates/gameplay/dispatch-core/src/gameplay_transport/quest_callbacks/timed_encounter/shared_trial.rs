//! Core part of `gameplay_transport::quest_callbacks::timed_encounter::shared_trial`, moved unchanged from `oteryn-gameplay-dispatch`.

pub mod reactions;

use super::*;
use std::collections::BTreeMap;
use world_callbacks::Trial;

const MAX_PARTICIPANTS: usize = 32;

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Owner {
    pub scope: (RuntimeScopeRefV1, ScopeOwnershipGeneration),
    content: [u8; 32],
    pub map: [u8; 32],
}

impl Owner {
    pub fn current(runtime: &ChannelRuntimeV1, map: &BundleMap) -> Self {
        Self {
            scope: runtime.encounter_owner_scope(),
            content: runtime.content_pin().server_artifact_digest(),
            map: map.overlay.base().digest(),
        }
    }
}

#[derive(Default)]
pub struct Registry {
    owner: Option<Owner>,
    pub groups: BTreeMap<String, Group>,
}

#[derive(Default)]
pub struct Group {
    pub machines: BTreeMap<u64, u64>,
    pub run: Option<Run>,
}

impl Group {
    pub fn power(&mut self, key: u64, now: u64, until: u64) -> bool {
        self.machines.retain(|_, expiry| *expiry > now);
        if self.run.is_some() || self.machines.len() >= 16 {
            return false;
        }
        if let std::collections::btree_map::Entry::Vacant(slot) = self.machines.entry(key) {
            slot.insert(until);
            return true;
        }
        false
    }

    pub fn ready(&self, quorum: u8, now: u64) -> bool {
        self.machines
            .values()
            .filter(|&&expiry| expiry > now)
            .count()
            >= usize::from(quorum)
    }
}

pub type Player = (ExactActorRef, GameSessionId);

pub struct Run {
    pub trial: Trial,
    pub participants: Vec<Player>,
    pub join_until: u64,
    pub timeout: u64,
    pub due: u64,
    pub poll_at: u64,
    pub next: usize,
    pub center: Position,
    pub spawned: Vec<ExactActorRef>,
    pub reactions: reactions::Reactions,
    pub required: Vec<ExactActorRef>,
    pub victory: bool,
    pub failed: bool,
}

pub fn after_ms(now: u64, ms: u32) -> u64 {
    now.saturating_add(u64::from(ms) * 1_000)
}

impl Run {
    pub fn new(trial: &Trial, now: u64) -> Self {
        let join_until = after_ms(now, trial.join_ms);
        Self {
            trial: trial.clone(),
            participants: Vec::new(),
            join_until,
            timeout: after_ms(now, trial.timeout_ms),
            due: join_until,
            poll_at: u64::MAX,
            next: 0,
            center: trial.arrival,
            spawned: Vec::new(),
            reactions: reactions::Reactions::default(),
            required: Vec::new(),
            victory: false,
            failed: false,
        }
    }

    pub fn can_join(&self, player: Player, now: u64) -> bool {
        now < self.join_until
            && !self.participants.contains(&player)
            && self.participants.len() < MAX_PARTICIPANTS
    }

    pub fn contains(&self, at: MovementLocalPosition) -> bool {
        let center = local(self.center);
        at.floor == center.floor && at.x.abs_diff(center.x) <= 13 && at.y.abs_diff(center.y) <= 13
    }

    /// A winner may leave through the exit at any time of the victory window.
    pub fn exit_ready(&self, player: Player, now: u64) -> bool {
        self.victory && now < self.due && self.participants.contains(&player)
    }

    /// The timed exit moves the winners who still stand in the final room.
    pub fn auto_exit_ready(&self, player: Player, at: MovementLocalPosition, now: u64) -> bool {
        self.exit_ready(player, now)
            && self.contains(at)
            && self.trial.auto_exit_ms.is_some_and(|delay| {
                now >= self
                    .due
                    .saturating_sub(u64::from(self.trial.victory_ms - delay) * 1_000)
            })
    }

    pub fn death(&mut self, actor: ExactActorRef, now: u64) -> bool {
        if self.failed || !self.required.contains(&actor) || now >= self.timeout || now > self.due {
            return false;
        }
        self.required.retain(|&required| required != actor);
        if !self.react(actor, now) && self.required.is_empty() {
            if let Some(next) = self.trial.waves.get(self.next) {
                self.due = after_ms(now, next.delay_ms);
                self.poll_at = u64::MAX;
            } else {
                self.victory = true;
                self.poll_at = self
                    .trial
                    .auto_exit_ms
                    .map_or(u64::MAX, |delay| after_ms(now, delay));
                self.due = after_ms(now, self.trial.victory_ms);
            }
        }
        true
    }
}

impl Registry {
    pub fn rebind(&mut self, runtime: &mut ChannelRuntimeV1, owner: Owner) {
        if self.owner != Some(owner) {
            for group in self.groups.values_mut() {
                if let Some(run) = &mut group.run {
                    personal_trial::cleanup(runtime, &mut run.spawned);
                }
            }
            self.groups.clear();
            self.owner = Some(owner);
        }
    }

    pub fn next_due(&self) -> Option<u64> {
        self.groups
            .values()
            .flat_map(|group| {
                group
                    .machines
                    .values()
                    .copied()
                    .chain(group.run.iter().map(|run| {
                        if run.failed {
                            run.due
                        } else if run.victory {
                            run.due.min(run.poll_at)
                        } else {
                            run.due.min(run.timeout).min(run.poll_at)
                        }
                    }))
            })
            .min()
    }

    pub fn blocks_switch(&self, player: Player, at: MovementLocalPosition) -> bool {
        self.groups
            .values()
            .filter_map(|group| group.run.as_ref())
            .any(|run| run.participants.contains(&player) && run.contains(at))
    }
}
