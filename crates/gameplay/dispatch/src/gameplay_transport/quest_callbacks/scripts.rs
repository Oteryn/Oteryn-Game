//! Runs the `quest_script` rows: conditions with their own refusal, timed locks and delayed steps.
//!
//! Locks and waiting steps are Channel memory. A restart drops both, and the map comes back as its
//! file shows it, so a change that a later step would have undone is gone as well. Nothing that a
//! player keeps waits here except what a script owes, which `script_debts` settles.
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
use oteryn_gameplay_quests::quest::quest_scripts::{Action, Area, Condition, Killers, Script};
use oteryn_protocol_oteryn::world_object::UseIntent;
#[cfg(test)]
#[allow(unused_imports)]
use std::collections::BTreeSet;
#[cfg(test)]
use std::sync::Arc;

pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::scripts::Turn;

#[cfg(test)]
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::script_debts::{
    Debt, Owed,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::scripts::Running;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::scripts::Scripts;
#[cfg(test)]
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::scripts::lock_key;
#[cfg(test)]
use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::scripts::spawn_on_entry;
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::scripts::{
    BossWaits, Guards, place_of,
};
use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::scripts::{
    Look, Paid, failing,
};
#[cfg(test)]
use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::scripts::{
    check, elapsed, part_of, remove,
};
#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::scripts::{
    inside, shows,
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

    pub(in crate::gameplay_transport) fn first_failing<'a>(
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

    pub(in crate::gameplay_transport) fn admits(
        &self,
        map: &BundleMap,
        arg2: Guards<'_, '_>,
        turn: &Turn,
        script: &Script,
        waits: &BossWaits,
    ) -> bool {
        self.quests().admits(map, arg2, turn, script, waits)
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

    pub(in crate::gameplay_transport) fn play(
        &self,
        arg1: Guards<'_, '_>,
        map: &BundleMap,
        running: Running,
    ) {
        self.quests().play(arg1, map, running);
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
}

#[cfg(test)]
#[path = "scripts_tests.rs"]
mod tests;
