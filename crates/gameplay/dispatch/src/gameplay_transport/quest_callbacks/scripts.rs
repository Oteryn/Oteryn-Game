//! Runs the `quest_script` rows: conditions with their own refusal, timed locks and delayed steps.
//!
//! Locks and waiting steps are Channel memory. A restart drops both, and the map comes back as its
//! file shows it, so a change that a later step would have undone is gone as well. Nothing that a
//! player keeps waits here except a due credit, which is tried again while the Channel runs.
use super::script_actors::chosen;
#[cfg(test)]
use super::script_actors::roll;
use super::script_players::{carried_keys, held};
use super::*;
use crate::gameplay_transport::paced_movement::special_movement::tile_entries;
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
#[allow(unused_imports)]
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::scripts::MAX_OWED;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::scripts::Scripts;
#[cfg(test)]
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::scripts::lock_key;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::scripts::{
    Debt, Owed, Running,
};
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::scripts::{
    BossWaits, Guards, creatures_inside, inside, place_of, shows,
};
use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::scripts::{
    Look, Paid, SECOND_US, failing, spawn_on_entry,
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

    /// Asked before the callback row runs. The conditions only choose the refusal: the row keeps
    /// its own storage guards, which its transaction reads again.
    pub(super) async fn scripts_admit(&self, callback: &str, turn: &Turn) -> bool {
        let scripts = quest_scripts::of_callback(callback);
        if scripts.is_empty() {
            return true;
        }
        let Some(map) = self.bundle_map() else {
            return false;
        };
        let waits = self.boss_waits(turn, scripts).await;
        let turn = &self.with_carried(turn.clone(), scripts).await;
        let (mut runtime, mut states) = self.lock_callback_guards().await;
        let known = self
            .states
            .quest_callbacks
            .scripts
            .lock()
            .is_ok_and(|registry| registry.knows(callback, turn));
        if known {
            return true;
        }
        if !scripts
            .iter()
            .all(|script| self.admits(map, (&mut runtime, &mut states), turn, script, &waits))
        {
            return false;
        }
        let now = self.owner_now().get();
        self.states
            .quest_callbacks
            .scripts
            .lock()
            .map(|mut registry| registry.pass(callback, turn, scripts.iter().copied(), now))
            .is_ok()
    }

    /// Called with the result of the row that [`Self::scripts_admit`] let go on.
    pub(in crate::gameplay_transport) async fn settle_scripts(
        &self,
        callback: &str,
        turn: &Turn,
        result: UseDisposition,
    ) {
        let scripts = quest_scripts::of_callback(callback);
        if scripts.is_empty() {
            return;
        }
        let run = {
            let Ok(mut registry) = self.states.quest_callbacks.scripts.lock() else {
                return;
            };
            match result {
                UseDisposition::Committed => registry.first_run(callback, turn),
                // The row may still commit when the client repeats the command.
                UseDisposition::StaleState => false,
                _ => {
                    registry.fail(callback, turn);
                    false
                }
            }
        };
        if run && let Some(map) = self.bundle_map() {
            let turn = self.with_carried(turn.clone(), scripts).await;
            let (mut runtime, mut states) = self.lock_callback_guards().await;
            for script in scripts {
                self.start_script((&mut runtime, &mut states), map, script, turn.clone());
            }
        }
    }

    /// Every step that no callback row owns. Answers where the player stands then.
    pub(super) async fn step_scripts(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        origin: MovementPositionSnapshot,
        entered: MovementPositionSnapshot,
    ) -> MovementPositionSnapshot {
        if origin.position() == entered.position() {
            return entered;
        }
        let Some(at) = native(entered.position()) else {
            return entered;
        };
        let at = Position {
            x: at.x,
            y: at.y,
            floor: at.floor,
        };
        let scripts = quest_scripts::at_step(at);
        if scripts.is_empty() {
            return entered;
        }
        let (Some(map), Some(command)) = (
            self.bundle_map(),
            step_command(actor, session, entered.revision(), self.reset_epoch),
        ) else {
            return entered;
        };
        // Chosen before the first one runs: a script that turns the tile to its next form must
        // not start the script of that form in the same step.
        let chosen: Vec<&'static Script> = scripts
            .iter()
            .filter(|(step, _)| step.appearance.is_none_or(|shown| shows(map, at, shown)))
            .map(|(_, script)| *script)
            .collect();
        if chosen.is_empty() {
            return entered;
        }
        let turn = Turn::of_player(actor, command, at);
        let waits = self.boss_waits(&turn, &chosen).await;
        let turn = self.with_carried(turn, &chosen).await;
        let (mut runtime, mut states) = self.lock_callback_guards().await;
        for script in chosen {
            // A script that took the player away ends the others of this tile.
            if states.is_dead(actor) || runtime.read_actor_position(actor) != Ok(entered) {
                break;
            }
            if !self.admits(map, (&mut runtime, &mut states), &turn, script, &waits) {
                continue;
            }
            // The player's current position proves the landing. A nearest-free
            // search would always move the ambush off the occupied tile.
            if let quest_scripts::On::Step(step) = &script.on
                && let Some(key) = &step.spawn
                && (!self.prepare_quest_spawn(&mut runtime)
                    || spawn_on_entry(&mut runtime, &turn, key).is_none())
            {
                continue;
            }
            self.start_script((&mut runtime, &mut states), map, script, turn.clone());
        }
        runtime.read_actor_position(actor).unwrap_or(entered)
    }

    /// An item used on an object that has no callback row for it. The first script that knows the
    /// item and the object answers.
    pub(in crate::gameplay_transport) async fn use_tool_script(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: &UseIntent,
        source: Option<[u8; 16]>,
        key: u64,
    ) -> Option<UseOutcome> {
        if quest_scripts::of_tools().is_empty() {
            return None;
        }
        let map = self.bundle_map()?;
        let at = match map.facts.movement_item(key) {
            Some((at, _)) => at,
            None => crate::map::view::placement_of(key)?.0,
        };
        let at = Position {
            x: at.x,
            y: at.y,
            floor: at.floor,
        };
        let shown = tile_entries(map, local(at))?
            .entries
            .into_iter()
            .find(|(entry, _)| *entry == key)?
            .1
            .appearance_id;
        if !quest_scripts::of_tools()
            .iter()
            .any(|(tool, _)| tool.answers(at, shown))
        {
            return None;
        }
        let inventory = self.use_inventory(command.item_fence?).await.ok()?;
        let index = self
            .active_generation
            .and_then(crate::content::ActiveGeneration::native_gameplay)
            .and_then(|native| native.item_index());
        let script = held(&inventory)
            .filter(|item| {
                let definition = index.and_then(|index| {
                    index.definition_ref(
                        &item.definition.family,
                        &item.definition.production_key,
                        &item.definition.revision_ref,
                    )
                });
                crate::gameplay_transport::mount_taming::quest_objects::matches_source(
                    &intent.target,
                    source,
                    item.item_instance_id,
                    definition,
                )
            })
            .find_map(|item| {
                quest_scripts::of_tools()
                    .iter()
                    .find(|(tool, _)| tool.takes(&item.definition.production_key, at, shown))
            })
            .map(|(_, script)| *script)?;
        let session = command.game_session_id;
        let command = CommandRef::new(session, CommandId::new(command.command_id).ok()?);
        let mut turn = Turn::of_player(actor, command, at);
        turn.carried = script.asks_carried().then(|| carried_keys(&inventory));
        let waits = self.boss_waits(&turn, &[script]).await;
        let (mut runtime, mut states) = self.lock_callback_guards().await;
        let near = place_of(&runtime, actor).is_some_and(|player| {
            player.floor == at.floor && player.x.abs_diff(at.x) <= 1 && player.y.abs_diff(at.y) <= 1
        });
        if !near
            || states.is_dead(actor)
            || !states.spell_idle(&runtime, actor, session)
            || !self.admits(map, (&mut runtime, &mut states), &turn, script, &waits)
        {
            return Some(UseOutcome::rejected());
        }
        self.start_script((&mut runtime, &mut states), map, script, turn);
        Some(UseOutcome {
            disposition: UseDisposition::Committed,
            ..UseOutcome::rejected()
        })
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

    /// Called by the source owner cycle, bounded by the waiting scripts and credits.
    pub(super) async fn run_due_scripts(&self) {
        self.report_missing_rows();
        self.run_hurt_scripts().await;
        self.run_worn_scripts().await;
        self.run_creature_scripts().await;
        self.run_repeated_scripts().await;
        let now = self.owner_now().get();
        let (steps, credits) = {
            let Ok(scripts) = self.states.quest_callbacks.scripts.lock() else {
                return;
            };
            let credits = scripts
                .owed
                .iter()
                .filter(|(_, owed)| owed.due_us <= now)
                .map(|(id, owed)| (*id, owed.clone()))
                .collect::<Vec<_>>();
            (scripts.has_due(now), credits)
        };
        if steps && let Some(map) = self.bundle_map() {
            let (mut runtime, mut states) = self.lock_callback_guards().await;
            let due = self
                .states
                .quest_callbacks
                .scripts
                .lock()
                .map(|mut scripts| scripts.take_due(now))
                .unwrap_or_default();
            for running in due {
                self.play((&mut runtime, &mut states), map, running);
            }
        }
        for (id, owed) in credits {
            let player = (owed.actor, owed.session);
            let done = match &owed.debt {
                Debt::Credit { callback, wearing } => {
                    self.pay_script_credit(&owed, callback, wearing).await
                }
                Debt::Exchange(from, to) => {
                    self.exchange_worn(player, owed.command, (*from, *to)).await
                }
                Debt::Drop(items) => self.drop_worn(player, owed.command, *items).await,
            };
            let Ok(mut scripts) = self.states.quest_callbacks.scripts.lock() else {
                return;
            };
            if !done && owed.tries == 0 {
                super::super::operator_event("event=quest_script_debt_lost reason=tries");
            }
            if done || owed.tries == 0 {
                scripts.owed.remove(&id);
            } else if let Some(owed) = scripts.owed.get_mut(&id) {
                owed.tries -= 1;
                owed.due_us = now.saturating_add(SECOND_US);
            }
        }
    }

    async fn pay_script_credit(&self, owed: &Owed, key: &str, wearing: &[String]) -> bool {
        self.quests().pay_script_credit(owed, key, wearing).await
    }
}

#[cfg(test)]
#[path = "scripts_tests.rs"]
mod tests;
