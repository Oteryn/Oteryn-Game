//! Physical adapter for authored timed phases on the native encounter registry.

use crate::foundation::{ExactActorRef, MovementLocalPosition};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{UseCommand, UseOutcome};
use oteryn_gameplay_dispatch_core::gameplay_transport::encounter_phases::Fight;
use oteryn_gameplay_dispatch_core::gameplay_transport::encounter_phases::timed::{
    DREAM_CATCHER, EMPTY_POLE, Mechanic, config, local,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::npc_command::dialogue::encounters::TEXT as LINES;
use oteryn_gameplay_quests::quest::world_callbacks::{Position, TimedMechanic};
use oteryn_gameplay_world::map::boot::BundleCollisionIndexExt;
use oteryn_gameplay_world::map::view::MapFacts;
use oteryn_protocol_oteryn::world_object::UseDisposition;

pub fn reaches(a: MovementLocalPosition, b: MovementLocalPosition) -> bool {
    a.floor == b.floor && a.x.abs_diff(b.x) <= 1 && a.y.abs_diff(b.y) <= 1
}

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    pub async fn use_encounter_curse_pole(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        map: &crate::map::boot::BundleMap,
        placement_key: u64,
        revision: u64,
    ) -> Option<UseOutcome> {
        use crate::map::facts::QuestCallbackProjection;
        use crate::map::facts::QuestSceneMutation;
        use crate::map::view::MapFacts;
        let (at, ordinal) = crate::map::view::placement_of(placement_key)?;
        let runtime = self.runtime.lock().await;
        let states = self.states.spell_states.try_lock().ok()?;
        let mut phases = states.encounter_phases.active.lock().ok()?;
        let now = self.owner_now().get();
        let session = command.game_session_id;
        let from = runtime.read_actor_position(actor).ok()?.position();
        for phase in phases.iter_mut() {
            let (Fight::Timed(fight), Some(config)) = (&mut phase.fight, config(&phase.room))
            else {
                continue;
            };
            let running = fight.running(&runtime, now / 1000);
            let (
                Mechanic::Curse { catcher, .. },
                TimedMechanic::Curse {
                    pole,
                    pole_reuse_ms,
                    ..
                },
            ) = (&mut fight.mechanic, &config.mechanic)
            else {
                continue;
            };
            if (at.x, at.y, at.floor, ordinal)
                != (
                    pole.position.x,
                    pole.position.y,
                    pole.position.floor,
                    pole.ordinal,
                )
            {
                continue;
            }
            let mut outcome = UseOutcome::rejected();
            let tile = map.overlay.base().tile(at.x, at.y, at.floor)?;
            let id = tile
                .ids()
                .iter()
                .zip(tile.depths())
                .filter(|(_, depth)| **depth == 0)
                .nth(usize::from(ordinal))
                .map(|(&id, _)| id)?;
            let original = map.facts.base_entry(at, ordinal, id)?;
            if !phase.participants.contains(&(actor, session))
                || runtime.bound_attacker_lease(actor, session).is_err()
                || states.is_dead(actor)
                || !states.spell_idle(&runtime, actor, session)
                || !running
                || !reaches(from, local(pole.position))
                || original.appearance_id != pole.appearance
                || !map
                    .facts
                    .quest_callback_native_object(placement_key, id, pole.appearance)
                || map.facts.object_revision(placement_key) != revision
                || !oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::encounter::room_contains(&phase.room, from)
            {
                return Some(outcome);
            }
            let spawn = crate::map::overlay::TilePos {
                y: at.y.checked_add(1)?,
                ..at
            };
            if map
                .overlay
                .base()
                .tile(spawn.x, spawn.y, spawn.floor)
                .is_none()
                || map.facts.house_tile(spawn)
            {
                return Some(outcome);
            }
            let empty = map
                .facts
                .quest_callback_replacement(placement_key, EMPTY_POLE)?;
            let mut facts = map.facts.movement_item_facts(DREAM_CATCHER)?;
            // An encounter item is used in place and has no transferable custody.
            facts.pickupable = false;
            let due = now.saturating_add(u64::from(*pole_reuse_ms) * 1000);
            let projection = QuestCallbackProjection::Scene {
                mutations: vec![QuestSceneMutation::Create {
                    position: spawn,
                    facts,
                    passable: true,
                    payment: None,
                    reuse_existing: true,
                    destination: None,
                }],
                remove_self: false,
                source_reset: Some((due, original)),
            };
            let Some(prepared) =
                map.facts
                    .stage_timed_scene_creation(placement_key, revision, empty, &projection)
            else {
                return Some(outcome);
            };
            let entry = prepared.item_key()?;
            prepared.publish(due);
            *catcher = Some(entry);
            map.facts.emit_movement_effect(spawn, 3);
            self.states
                .chat
                .push_quest_feedback(session, LINES.timed_dream_catcher);
            states.owner_wake.notify_one();
            outcome.disposition = UseDisposition::Committed;
            return Some(outcome);
        }
        None
    }

    pub async fn use_dream_catcher(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: &oteryn_protocol_oteryn::world_object::UseIntent,
        source: Option<oteryn_gameplay_dispatch_core::gameplay_transport::item_view::ItemKey>,
        visible_target: bool,
    ) -> Option<UseOutcome> {
        use crate::map::view::MapFacts;
        let oteryn_gameplay_dispatch_core::gameplay_transport::item_view::ItemKey::MapAdded(item) =
            source?
        else {
            return None;
        };
        let map = self.bundle_map()?;
        let (at, entry_id) = map.facts.movement_item(item)?;
        if !map.facts.movement_items(at).iter().any(|entry| {
            entry.source == crate::map::view::EntrySource::Added(entry_id)
                && entry.facts.appearance_id == DREAM_CATCHER
        }) {
            return None;
        }
        let mut outcome = UseOutcome::rejected();
        let Some(target) = intent.use_with.filter(|_| visible_target) else {
            return Some(outcome);
        };
        let runtime = self.runtime.lock().await;
        let states = self.states.spell_states.try_lock().ok()?;
        let mut phases = states.encounter_phases.active.lock().ok()?;
        let Some(player) = runtime
            .visible_players_and_npcs()
            .players
            .into_iter()
            .find(|player| {
                player.actor.placement_identity() == target.identity
                    && player.generation == target.generation
            })
        else {
            return Some(outcome);
        };
        let now = self.owner_now().get() / 1000;
        let session = command.game_session_id;
        let from = runtime.read_actor_position(actor).ok()?.position();
        let to = runtime.read_actor_position(player.actor).ok()?.position();
        let item_at = local(Position {
            x: at.x,
            y: at.y,
            floor: at.floor,
        });
        if player.actor == actor
            || !reaches(from, item_at)
            || !reaches(from, to)
            || runtime.bound_attacker_lease(actor, session).is_err()
            || states.is_dead(actor)
            || states.is_dead(player.actor)
            || !states.spell_idle(&runtime, actor, session)
        {
            return Some(outcome);
        }
        for phase in phases.iter_mut() {
            let Fight::Timed(fight) = &mut phase.fight else {
                continue;
            };
            let target_session = phase.participants.iter().find_map(|&(who, control)| {
                (who == player.actor
                    && runtime
                        .present_player_lease(who)
                        .is_ok_and(|(current, _)| current == control))
                .then_some(control)
            });
            let Some(target_session) = target_session else {
                continue;
            };
            if !fight.running(&runtime, now)
                || !phase.participants.contains(&(actor, session))
                || !oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::encounter::room_contains(&phase.room, from)
                || !oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::encounter::room_contains(&phase.room, to)
            {
                continue;
            }
            let Mechanic::Curse {
                state,
                catcher,
                next_sleep_ms,
                ..
            } = &mut fight.mechanic
            else {
                continue;
            };
            if *catcher != Some(item) {
                continue;
            }
            let mut transferred = state.clone();
            if transferred.transfer(player.actor, actor, now)
                && map.facts.remove_movement_item(at, item, DREAM_CATCHER)
            {
                *state = transferred;
                *catcher = None;
                *next_sleep_ms = now.saturating_add(1_000);
                self.states
                    .chat
                    .push_quest_feedback(target_session, LINES.timed_dread);
                self.states
                    .chat
                    .push_quest_feedback(session, LINES.timed_dreamcurse);
                outcome.disposition = UseDisposition::Committed;
            }
            return Some(outcome);
        }
        Some(outcome)
    }
}
