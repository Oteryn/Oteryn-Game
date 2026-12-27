//! Shared machine windows and wave runs serviced by the quest encounter owner.

use crate::content::{CollisionClass, LogicalCell};
use crate::foundation::ChannelRuntimeV1;
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use crate::map::boot::BundleMap;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::{local, tile};
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::timed_encounter::shared_trial::{Owner, Run, after_ms};

pub const RETRY_US: u64 = 250_000;

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    pub fn drain_shared_trials(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        map: &BundleMap,
        now: u64,
    ) {
        let Ok(mut registry) = self.states.quest_callbacks.shared_trials.lock() else {
            return;
        };
        registry.rebind(runtime, Owner::current(runtime, map));
        registry.groups.retain(|_, group| {
            group.machines.retain(|_, expiry| *expiry > now);
            if let Some(run) = &mut group.run
                && self.advance_shared_trial(runtime, states, map, run, now)
            {
                group.run = None;
            }
            group.run.is_some() || !group.machines.is_empty()
        });
    }

    pub fn advance_shared_trial(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        map: &BundleMap,
        run: &mut Run,
        now: u64,
    ) -> bool {
        if now >= run.poll_at && !run.required.is_empty() && !run.failed {
            let dead: Vec<_> = run
                .required
                .iter()
                .copied()
                .filter(|actor| runtime.retains_corpse_projection(*actor))
                .collect();
            run.poll_at = now.saturating_add(RETRY_US);
            for actor in dead {
                run.death(actor, now);
            }
        }
        if run.victory {
            oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::personal_trial::cleanup(runtime, &mut run.spawned);
        }
        let timed_out = !run.victory && !run.failed && now >= run.timeout;
        if now < run.due && !timed_out {
            return false;
        }
        if timed_out || run.failed || run.victory || !run.required.is_empty() {
            oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::personal_trial::cleanup(runtime, &mut run.spawned);
            if self
                .host
                .relocate_trial_players(runtime, states, map, run, run.trial.failure)
            {
                return true;
            }
            run.failed = true;
            run.victory = false;
            run.due = now.saturating_add(RETRY_US);
            return false;
        }
        let Some(wave) = run.trial.waves.get(run.next) else {
            return true;
        };
        if let Some(to) = wave.arrival {
            if !self
                .host
                .relocate_trial_players(runtime, states, map, run, to)
            {
                run.failed = true;
                run.due = now.saturating_add(RETRY_US);
                return false;
            }
            run.center = to;
        }
        let Ok(census) = runtime.positioned_melee_census() else {
            run.failed = true;
            return false;
        };
        let mut monsters = Vec::new();
        for (i, monster) in wave.monsters.iter().enumerate() {
            let at = local(monster.position);
            let clear = self.movement_cells.index().lookup(
                self.movement_cells.scope(),
                LogicalCell {
                    x: at.x,
                    y: at.y,
                    z: i32::from(at.floor),
                },
            ) == Ok(CollisionClass::Walkable)
                && !map.facts.quest_callback_blocked(
                    map.overlay.base(),
                    tile(monster.position),
                    false,
                )
                && !census
                    .iter()
                    .any(|(_, position, _)| position.position() == at);
            if clear && let Ok(policy) = runtime.companion_policy(&monster.creature) {
                monsters.push((monster.creature.as_str(), policy.maximum_health, at));
            } else if i < wave.required {
                run.failed = true;
                return false;
            }
        }
        let spawned = if monsters.is_empty() {
            Vec::new()
        } else {
            let Ok(spawned) = runtime.commit_quest_creature_spawn(&monsters) else {
                run.failed = true;
                return false;
            };
            spawned
        };
        run.required
            .extend(spawned.iter().take(wave.required).copied());
        run.spawned
            .retain(|actor| runtime.contains_live_creature(*actor));
        run.spawned.extend(spawned);
        run.next += 1;
        run.due = if run.required.is_empty() {
            run.trial
                .waves
                .get(run.next)
                .map_or(run.timeout, |next| after_ms(now, next.delay_ms))
        } else {
            run.poll_at = now.saturating_add(RETRY_US);
            wave.clear_within_ms
                .map_or(run.timeout, |limit| after_ms(now, limit).min(run.timeout))
        };
        false
    }
}
