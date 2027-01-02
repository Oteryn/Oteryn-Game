//! Core part of `gameplay_transport::item_craft::harvest`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;
use crate::map::overlay::TilePos;
use oteryn_gameplay_items::event_planting as fishing;
use oteryn_gameplay_quests::quest::world_callbacks::HarmElement;

/// The openings whose commit was sent and whose result nobody knows yet. A leaf lock.
#[derive(Default)]
pub struct OwedOpenings(
    std::sync::Mutex<std::collections::HashMap<CommandRef, (TilePos, fishing::HarvestOpening)>>,
);

impl OwedOpenings {
    pub fn owe(&self, command: CommandRef, opening: (TilePos, fishing::HarvestOpening)) {
        if let Ok(mut owed) = self.0.lock() {
            owed.insert(command, opening);
        }
    }

    /// Only one of the owners that find the result out gets the opening.
    pub fn take(&self, command: CommandRef) -> Option<(TilePos, fishing::HarvestOpening)> {
        self.0.lock().ok()?.remove(&command)
    }

    pub fn forget(&self, session: crate::foundation::GameSessionId) {
        if let Ok(mut owed) = self.0.lock() {
            owed.retain(|command, _| command.game_session_id() != session);
        }
    }
}

impl AdmissionOwners<'_, '_, '_> {
    /// The result of the opening `command` is known: its text, effect and damage follow a commit,
    /// and never twice.
    pub async fn settle_harvest_opening(
        &self,
        actor: ExactActorRef,
        command: CommandRef,
        disposition: UseDisposition,
    ) {
        let Some((opened_at, opening)) = self
            .states
            .harvest_openings
            .take(command)
            .filter(|_| disposition == UseDisposition::Committed)
        else {
            return;
        };
        if let Some(map) = self.bundle_map() {
            map.facts.emit_movement_effect(opened_at, opening.effect);
        }
        let session = command.game_session_id();
        self.states.chat.push_quest_feedback(session, opening.text);
        if opening.damage > 0 {
            let (runtime, mut states) = crate::gameplay_transport::lock_runtime_and_spell_states(
                &self.runtime,
                &self.states.spell_states,
            )
            .await;
            crate::gameplay_transport::quest_callbacks::vitals::take_life(
                &mut states,
                &runtime,
                (actor, session),
                HarmElement::Physical,
                opening.damage,
                self.owner_now().get(),
            );
        }
    }
}
