//! Stations that need one player each: the last step credits the players and moves all of them,
//! such as the four symbols before Vengoth castle.
use super::*;
use crate::map::floor::{SceneEvacuation, SceneOccupants};
#[cfg(test)]
use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::gathering::admits;
use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::gathering::{
    Member, gathered,
};
use world_callbacks::Gathering;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn step_gathering(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        origin: MovementPositionSnapshot,
        entered: MovementPositionSnapshot,
    ) -> MovementPositionSnapshot {
        self.quests()
            .step_gathering(actor, session, origin, entered)
            .await
    }

    pub(super) fn relocate(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        map: &BundleMap,
        moves: Vec<SceneEvacuation>,
    ) -> bool {
        self.quests().relocate(runtime, states, map, moves)
    }

    /// All players move or none does.
    pub(in crate::gameplay_transport) async fn move_gathering(
        &self,
        map: &BundleMap,
        gathering: &Gathering,
        members: &[Member],
    ) {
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
