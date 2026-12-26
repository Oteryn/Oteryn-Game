//! Stations that need one player each: the last step credits the players and moves all of them,
//! such as the four symbols before Vengoth castle.
use super::*;
use crate::durability::item_use::carried_inventory::ItemUseInventory;
use crate::durability::quest_state::SourceStepOccurrence;
use crate::map::floor::{SceneEvacuation, SceneOccupants, prepare_source_scene};
use std::collections::BTreeMap;
use world_callbacks::Gathering;

type Member = (ExactActorRef, GameSessionId, MovementPositionSnapshot);

/// The player on top of every station, or nothing while one station has none.
fn gathered(runtime: &ChannelRuntimeV1, gathering: &Gathering) -> Option<Vec<Member>> {
    gathering
        .stations
        .iter()
        .map(|station| {
            let at = local(station.from);
            let actor = runtime.current_top_actor_on_cell(at).ok()??;
            let (session, _) = runtime.present_player_lease(actor).ok()?;
            Some((actor, session, runtime.read_actor_position(actor).ok()?))
        })
        .collect()
}

/// Whether these values allow the row. A track without a value has its `initial` one.
fn admits(
    callback: &Callback,
    tracks: &BTreeMap<String, i64>,
    initial: impl Fn(&str) -> i64,
) -> bool {
    callback.storage.iter().all(|state| {
        let value = tracks
            .get(&state.track)
            .copied()
            .unwrap_or_else(|| initial(&state.track));
        (state.minimum..=state.maximum).contains(&value)
    })
}

fn carries(inventory: &ItemUseInventory, item: &str) -> bool {
    inventory
        .backpack
        .iter()
        .flat_map(|bag| bag.entries.iter().map(|entry| &entry.item))
        .chain(inventory.nested.iter().map(|(_, entry)| &entry.item))
        .chain(&inventory.equipment)
        .any(|held| held.definition.production_key == item)
}

impl ComposedFreshAdmission<'_, '_, '_> {
    /// Runs under the Channel lane of the step. A player whose slot is busy lets the gathering
    /// wait for the next step, because nobody may wait for a second Character here.
    pub(super) async fn step_gathering(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        origin: MovementPositionSnapshot,
        entered: MovementPositionSnapshot,
    ) -> MovementPositionSnapshot {
        if origin.position() == entered.position() {
            return entered;
        }
        let (Some(map), Some(at)) = (self.bundle_map(), native(entered.position())) else {
            return entered;
        };
        let at = Position {
            x: at.x,
            y: at.y,
            floor: at.floor,
        };
        let Some((callback, gathering)) = self.callback_content().iter().find_map(|callback| {
            let gathering = callback.effects.gathering.as_ref()?;
            gathering.stands_at(at).then_some((callback, gathering))
        }) else {
            return entered;
        };
        let members = {
            let runtime = self.runtime.lock().await;
            gathered(&runtime, gathering)
        };
        let Some(members) = members.filter(|members| members.contains(&(actor, session, entered)))
        else {
            return entered;
        };
        let Some(command) = step_command(actor, session, entered.revision(), self.reset_epoch)
        else {
            return entered;
        };
        if !self
            .credit_gathering(callback, gathering, &members, command)
            .await
        {
            return entered;
        }
        self.move_gathering(map, gathering, &members).await;
        self.runtime
            .lock()
            .await
            .read_actor_position(actor)
            .unwrap_or(entered)
    }

    /// Checks every player before it credits the first one.
    async fn credit_gathering(
        &self,
        callback: &Callback,
        gathering: &Gathering,
        members: &[Member],
        command: CommandRef,
    ) -> bool {
        let mut waiting = Vec::new();
        for (_, session, _) in members {
            if !self.meets_storage(callback, *session) {
                return false;
            }
            if self.holds_credit(callback, *session) {
                continue;
            }
            let Ok(Some(fence)) = self.current_quest_fence_durable(*session).await else {
                return false;
            };
            if let Some(item) = &gathering.carries
                && !self.player_carries(fence, item).await
            {
                return false;
            }
            waiting.push(fence);
        }
        let occurrence = SourceStepOccurrence::nearby_use(command, &callback.key);
        for fence in waiting {
            let Some(slot) = self.revision_sequencer.try_acquire(fence.character_id) else {
                return false;
            };
            if !self.credit_player(callback, fence, slot, occurrence).await {
                return false;
            }
            if let Some(message) = &callback.success_message {
                self.states
                    .chat
                    .push_quest_feedback(fence.game_session_id, message);
            }
        }
        true
    }

    /// Whether the player's current copy allows the row.
    pub(super) fn meets_storage(&self, callback: &Callback, session: GameSessionId) -> bool {
        let initial = |track: &str| {
            self.quest_catalogue
                .as_ref()
                .and_then(|catalogue| catalogue.track(track))
                .map_or(0, |track| track.initial)
        };
        self.states.quest_sessions.lock().is_ok_and(|sessions| {
            sessions
                .get(&session)
                .and_then(|state| state.copy.as_ref())
                .is_some_and(|copy| admits(callback, copy.tracks(), initial))
        })
    }

    async fn player_carries(&self, fence: CurrentCharacterGameplayFence, item: &str) -> bool {
        let fence = fence.item_fence();
        if let Some((journal, saved)) = self.journal_of(&fence) {
            return self
                .carried_copy(journal, saved, fence)
                .await
                .is_some_and(|inventory| carries(&inventory, item));
        }
        self.root
            .read_item_use_inventory(self.character, self.holder, fence)
            .await
            .is_ok_and(|inventory| carries(&inventory, item))
    }

    /// All these creatures move or none does.
    pub(super) fn relocate(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        map: &BundleMap,
        moves: Vec<SceneEvacuation>,
    ) -> bool {
        let Ok(proof) =
            prepare_source_scene(runtime, &self.movement_cells, moves, map.facts.doors())
        else {
            return false;
        };
        let observations = proof.observations();
        let Ok(committed) = runtime.commit_source_scene_relocations(proof, || true) else {
            return false;
        };
        let now = self.owner_now().get();
        for ((actor, session, before), after) in observations.into_iter().zip(committed) {
            let Some(session) = session else { continue };
            states.stage_special_movement_step(
                runtime,
                map,
                actor,
                session,
                now,
                Some(before.position()),
                after.position(),
                None,
            );
        }
        true
    }

    /// All players move or none does.
    async fn move_gathering(&self, map: &BundleMap, gathering: &Gathering, members: &[Member]) {
        let (mut runtime, mut states) = self.lock_callback_guards().await;
        if gathered(&runtime, gathering).as_deref() != Some(members)
            || members.iter().any(|(actor, _, _)| states.is_dead(*actor))
        {
            return;
        }
        let moves = gathering
            .stations
            .iter()
            .map(|station| SceneEvacuation {
                from: local(station.from),
                players_to: local(station.to),
                creatures_to: local(station.to),
                occupants: SceneOccupants::Top,
            })
            .collect();
        if !self.relocate(&mut runtime, &mut states, map, moves) {
            return;
        }
        for station in &gathering.stations {
            map.facts
                .emit_movement_effect(tile(station.to), gathering.effect);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Crystal blood_brothers_quest/movements_unlock_entrace.lua:91-99.
    #[test]
    fn a_player_needs_the_mission_and_keeps_an_earlier_entrance() -> Result<(), serde_json::Error> {
        let callback: Callback = serde_json::from_value(serde_json::json!({
            "key": "oteryn:quest-callback/fixture/gathering", "quest": "oteryn:quest.fixture",
            "trigger": "step_in", "selector": {}, "lever": null, "reversible": false,
            "passages": [], "teleport": null, "offerings": [], "return_on_failure": false,
            "storage": [
                {"track": "mission", "minimum": 3, "maximum": 5, "set": 3, "preserve": true},
                {"track": "entrance", "minimum": 0, "maximum": 1, "set": 1, "at_least": true}
            ],
            "sources": ["fixture"]
        }))?;
        let allowed = |tracks: &[(&str, i64)]| {
            let tracks = tracks
                .iter()
                .map(|(track, value)| ((*track).to_owned(), *value))
                .collect();
            admits(&callback, &tracks, |_| 0)
        };
        assert!(!allowed(&[]));
        assert!(!allowed(&[("mission", 2)]));
        assert!(allowed(&[("mission", 3)]));
        assert!(allowed(&[("mission", 4), ("entrance", 1)]));
        Ok(())
    }
}
