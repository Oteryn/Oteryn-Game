//! A native visit owns an ordinary spawn cell, but only the gate and the
//! unsealed corpse can populate it. Neither the boot nor the timer can do so.
use super::*;
use oteryn_gameplay_content::content::visit_spawn::CREATURE;

pub(super) fn gated(key: &str) -> bool {
    key == CREATURE
}

impl ChannelRuntimeV1 {
    pub fn admit_visit_defender(
        &mut self,
        at: MovementLocalPosition,
    ) -> Result<ExactActorRef, CarrierError> {
        self.owner_fence()?;
        if let Some(actor) = self.creature_spawn_actor(CREATURE, at) {
            return Ok(actor);
        }
        let home = LocalPosition {
            x: at.x,
            y: at.y,
            floor: at.floor,
        };
        let context = self.pinned_position_context();
        if self.carrier.cell_occupied(context, home) {
            return Err(CarrierError::PlanConflict);
        }
        let mut matches = self.carrier.spawns.iter().flat_map(|source| {
            source
                .definition
                .placement_cells
                .iter()
                .zip(&source.definition.points)
                .enumerate()
                .filter_map(move |(ordinal, (cell, point))| {
                    (*cell == home
                        && point.enabled
                        && point.base_creature == CREATURE
                        && point.creature_target_identity == CREATURE)
                        .then_some((source.source, ordinal))
                })
        });
        let (source, ordinal) = matches.next().ok_or(CarrierError::UnknownSpawnCell)?;
        if matches.next().is_some() {
            return Err(CarrierError::PlanConflict);
        }
        let actor = self.carrier.respawn_into_free_cell(
            &self.continuity,
            source,
            ordinal,
            context,
            home,
        )?;
        self.bind_spawned_creature_policy(actor);
        Ok(actor)
    }

    pub fn dismiss_visit_defender(&mut self, actor: ExactActorRef) -> Result<(), CarrierError> {
        self.owner_fence()?;
        let Some((source, ordinal)) = self.carrier.locate_spawn_cell(actor) else {
            return Ok(());
        };
        let index = self
            .carrier
            .spawn_index(source)
            .ok_or(CarrierError::UnknownSpawnSource)?;
        if !gated(
            &self.carrier.spawns[index]
                .definition
                .point(ordinal)?
                .base_creature,
        ) {
            return Err(CarrierError::PlanConflict);
        }
        if self.carrier.creature_alive(&self.continuity, actor) {
            self.carrier.remove(&self.continuity, actor.0)?;
        }
        self.carrier.spawns[index].cells[ordinal].live = None;
        Ok(())
    }
}
