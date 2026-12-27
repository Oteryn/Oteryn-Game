//! Runs the `quest_script` rows: conditions with their own refusal, timed locks and delayed steps.
//!
//! Locks and waiting steps are Channel memory. A restart drops both, and the map comes back as its
//! file shows it, so a change that a later step would have undone is gone as well. Nothing that a
//! player keeps waits here except a due credit, which is tried again while the Channel runs.
#[cfg(test)]
use super::script_actors::roll;
use super::*;
#[cfg(test)]
use crate::gameplay_transport::paced_movement::special_movement::tile_entries;
#[cfg(test)]
use oteryn_gameplay_quests::quest::quest_scripts;
#[cfg(test)]
use oteryn_gameplay_quests::quest::quest_scripts::Check;
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_quests::quest::quest_scripts::LockScope;
use oteryn_gameplay_quests::quest::quest_scripts::{
    Action, Area, Condition, Killers, Otherwise, Script,
};
use oteryn_protocol_oteryn::world_object::UseIntent;
#[cfg(test)]
#[allow(unused_imports)]
use std::collections::BTreeSet;
#[cfg(test)]
use std::sync::Arc;

pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::scripts::Turn;

#[cfg(test)]
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::scripts::Debt;
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::scripts::MAX_OWED;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::scripts::Scripts;
#[cfg(test)]
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::scripts::lock_key;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::scripts::{Owed, Running};
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::scripts::{
    BossWaits, Guards, inside, place_of, shows,
};
use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::scripts::{
    Look, Paid, failing,
};
#[cfg(test)]
use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::scripts::{
    SECOND_US, spawn_on_entry,
};
#[cfg(test)]
use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::scripts::{
    check, elapsed, part_of, remove,
};

impl ComposedFreshAdmission<'_, '_, '_> {
    fn shown_track(&self, session: GameSessionId, track: &str) -> Option<i64> {
        self.quests().shown_track(session, track)
    }

    fn world_seconds(&self) -> Option<i64> {
        let clock =
            crate::gameplay_transport::connection::FreshAdmissionAuthority::world_clock_utc_ms(
                self,
            );
        i64::try_from(clock? / 1_000).ok()
    }

    fn first_failing<'a>(
        &self,
        map: &BundleMap,
        (runtime, states): (&ChannelRuntimeV1, &ChannelSpellStates),
        turn: &Turn,
        conditions: &'a [Condition],
        waits: &BossWaits,
    ) -> Result<(), Option<&'a Condition>> {
        if conditions.is_empty() {
            return Ok(());
        }
        let Ok(scripts) = self.states.quest_callbacks.scripts.lock() else {
            return Err(None);
        };
        let look = Look {
            map,
            runtime,
            states,
            scripts: &scripts,
            track: &|track| self.shown_track(turn.session?, track),
            clock_s: self.world_seconds(),
            now_us: self.owner_now().get(),
            waits,
            worn: &|| self.worn_now(turn.session?),
            room: self.rooms().gate_monster_ai(),
        };
        failing(&look, turn, conditions).map_or(Ok(()), |condition| Err(Some(condition)))
    }

    /// Tells the player why, and answers whether the scripts let the trigger go on.
    pub(in crate::gameplay_transport) fn admits(
        &self,
        map: &BundleMap,
        (runtime, states): Guards<'_, '_>,
        turn: &Turn,
        script: &Script,
        waits: &BossWaits,
    ) -> bool {
        let room = self
            .states
            .quest_callbacks
            .scripts
            .lock()
            .is_ok_and(|scripts| scripts.accepts(script));
        if !room {
            super::super::operator_event("event=quest_script_refused reason=full");
            return false;
        }
        match self.first_failing(map, (&*runtime, &*states), turn, &script.require, waits) {
            Ok(()) => true,
            Err(refusal) => {
                if let (Some(refusal), Some(session)) = (refusal, turn.session) {
                    self.refuse((runtime, states), map, (turn, session), refusal, waits);
                }
                false
            }
        }
    }

    pub(super) async fn scripts_admit(&self, callback: &str, turn: &Turn) -> bool {
        self.quests().scripts_admit(callback, turn).await
    }

    pub(in crate::gameplay_transport) async fn settle_scripts(
        &self,
        callback: &str,
        turn: &Turn,
        result: UseDisposition,
    ) {
        self.quests().settle_scripts(callback, turn, result).await;
    }

    pub(in crate::gameplay_transport) async fn use_tool_script(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: &UseIntent,
        source: Option<[u8; 16]>,
        key: u64,
    ) -> Option<UseOutcome> {
        self.quests()
            .use_tool_script(actor, command, intent, source, key)
            .await
    }

    pub(super) fn start_script(
        &self,
        guards: Guards<'_, '_>,
        map: &BundleMap,
        script: &'static Script,
        turn: Turn,
    ) {
        self.quests().start_script(guards, map, script, turn);
    }

    /// Runs every step that is due, and keeps the script when a later one waits.
    pub(in crate::gameplay_transport) fn play(
        &self,
        (runtime, states): Guards<'_, '_>,
        map: &BundleMap,
        mut running: Running,
    ) {
        let now = self.owner_now().get();
        while let Some(step) = running.script.then.get(running.step) {
            let due_us = running
                .start_us
                .saturating_add(u64::from(step.after_ms) * 1_000);
            if due_us > now {
                running.due_us = due_us;
                if let Ok(mut scripts) = self.states.quest_callbacks.scripts.lock() {
                    scripts.running.push(running);
                }
                states.owner_wake.notify_one();
                return;
            }
            let holds = self
                .first_failing(
                    map,
                    (&*runtime, &*states),
                    &running.turn,
                    &step.only_if,
                    &BossWaits::new(),
                )
                .is_ok();
            if holds {
                for (number, action) in step.actions.iter().enumerate() {
                    self.act(
                        (&mut *runtime, &mut *states),
                        map,
                        &running.turn,
                        action,
                        (running.step, number),
                        due_us,
                    );
                }
            } else if step.otherwise == Otherwise::Cancel {
                return;
            }
            running.step += 1;
        }
    }

    fn paid(
        &self,
        arg1: (&ChannelRuntimeV1, &ChannelSpellStates),
        turn: &Turn,
        killers: Option<Killers>,
        area: Option<&Area>,
    ) -> Vec<Paid> {
        self.quests().paid(arg1, turn, killers, area)
    }

    fn act(
        &self,
        arg1: Guards<'_, '_>,
        map: &BundleMap,
        turn: &Turn,
        action: &'static Action,
        place: (usize, usize),
        due_us: u64,
    ) {
        self.quests().act(arg1, map, turn, action, place, due_us);
    }

    pub(super) async fn run_due_scripts(&self) {
        self.quests().run_due_scripts().await;
    }

    async fn pay_script_credit(&self, owed: &Owed, key: &str, wearing: &[String]) -> bool {
        self.quests().pay_script_credit(owed, key, wearing).await
    }
}

#[cfg(test)]
#[path = "scripts_tests.rs"]
mod tests;
