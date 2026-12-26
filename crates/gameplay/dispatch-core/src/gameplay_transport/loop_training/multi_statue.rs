//! Core part of `gameplay_transport::loop_training::multi_statue`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::AdmittedSession;
use crate::gameplay_transport::AdmissionOwners;
use crate::gameplay_transport::world_map::MapViewSource;
use crate::gameplay_transport::world_map::resolve_map_target;
use crate::map::view::MapFacts;
use oteryn_protocol_oteryn::world_object::WorldObjectTarget;

/// Crystal's multi_skill_trainer.lua registers this statue. The older skill-specific
/// statues continue to use the skill authored for each item.
const MULTI_SKILL_STATUE: &str = "oteryn:item.tibia.i52963";

impl AdmissionOwners<'_, '_, '_> {
    pub async fn multi_training_statue_in_reach(
        &self,
        admitted: AdmittedSession,
        target: &WorldObjectTarget,
    ) -> Option<bool> {
        let actor = admitted.runtime_actor?;
        let mut runtime = self.runtime.lock().await;
        runtime.owner_fence().ok()?;
        let at = super::super::bundle_map_position::bundle_map_position(&mut runtime, self.movement_cells(), actor)?;
        let source = MapViewSource {
            overlay: &at.map.overlay,
            facts: &at.map.facts,
            content_generation: at.content_generation,
            reset_epoch: self.reset_epoch,
        };
        let entry = resolve_map_target(&source, target, |_| None::<()>).ok()?;
        let tile = source
            .overlay
            .base()
            .tile(entry.pos.x, entry.pos.y, entry.pos.floor)?;
        let id = tile
            .ids()
            .iter()
            .copied()
            .zip(tile.depths())
            .filter(|(_, depth)| **depth == 0)
            .nth(usize::from(entry.ordinal))?
            .0;
        let fact = source.facts.base_entry(entry.pos, entry.ordinal, id)?;
        let index = crate::gameplay_transport::item_ref_admission::pinned_index(
            &runtime,
            self.active_generation,
        )?;
        let statue = index.definition_ref(
            "Item",
            MULTI_SKILL_STATUE,
            index.revision(MULTI_SKILL_STATUE)?,
        )?;
        if fact.definition != oteryn_protocol_oteryn::world_map::MapDefinition::Item(statue) {
            return None;
        }
        let control = runtime
            .player_control_facts(actor, admitted.game_session_id)
            .ok()?;
        let states = self.states.spell_states.lock().await;
        if control.control_loss.is_some()
            || states.is_dead(actor)
            || self.states.newhaven_travel.held(admitted.game_session_id)
        {
            return None;
        }
        Some(
            at.at.floor == i16::from(entry.pos.floor)
                && at.at.x.abs_diff(i32::from(entry.pos.x)) <= 1
                && at.at.y.abs_diff(i32::from(entry.pos.y)) <= 1,
        )
    }
}
