//! Canonical tile insertion order owned by physical position commits.
//! Canary47dfd51f tile.cpp336-340,1131-1143,1764-1774: insertion
//! prepends and getTopCreature reads the first entry. No actor-ID ordering.
use super::*;
impl Slot {
    pub(super) fn tile_entry_order(&self) -> Option<u64> {
        match self {
            Self::Occupied {
                committed: true,
                position: Some(_),
                lifecycle,
                ..
            } => Some(lifecycle.tile_entry_order),
            Self::CreatureOccupied {
                position: Some(_),
                health,
                committed,
                spell_combat,
                ..
            } if *health > 0
                || (spell_combat.native_death_events.is_some()
                    && !spell_combat.source_death_completed
                    && committed.lethal().is_some()) =>
            {
                Some(committed.tile_entry_order)
            }
            Self::NpcOccupied {
                tile_entry_order, ..
            } => Some(*tile_entry_order),
            _ => None,
        }
    }
    fn install_tile_entry_order(&mut self, order: u64) {
        match self {
            Self::Occupied { lifecycle, .. } => lifecycle.tile_entry_order = order,
            Self::CreatureOccupied { committed, .. } => committed.tile_entry_order = order,
            Self::NpcOccupied {
                tile_entry_order, ..
            } => *tile_entry_order = order,
            _ => unreachable!("position owner preflight proved an actual actor slot"),
        }
    }
}
impl ChannelActorCarrier {
    pub(super) fn next_tile_entry_order(&self) -> Result<u64, CarrierError> {
        self.tile_entry_counter
            .checked_add(1)
            .ok_or(CarrierError::PositionRevisionExhausted)
    }
    /// Infallible publication after all position owner preflight, under the same
    /// exclusive carrier borrow. This stores ordering only, never coordinates.
    pub(super) fn install_tile_entry_order(&mut self, index: usize, order: u64) {
        self.slots[index].install_tile_entry_order(order);
        self.tile_entry_counter = order;
    }
    pub(super) fn install_next_tile_entry_order(&mut self, index: usize) {
        let Some(order) = self.tile_entry_counter.checked_add(1) else {
            unreachable!("held owner preflight reserved tile entry capacity")
        };
        self.install_tile_entry_order(index, order);
    }
    #[cfg(test)]
    pub(super) fn top_actor_on_cell(
        &self,
        continuity: &NamespaceContinuityGuard,
        context: PreProductionPositionContext,
        cell: LocalPosition,
    ) -> Result<Option<ActorRef>, CarrierError> {
        self.actor_on_cell_matching(continuity, context, cell, u64::gt, |_| true)
    }

    fn actor_on_cell_matching(
        &self,
        continuity: &NamespaceContinuityGuard,
        context: PreProductionPositionContext,
        cell: LocalPosition,
        prefer: fn(&u64, &u64) -> bool,
        includes: impl Fn(ExactActorRef) -> bool,
    ) -> Result<Option<ActorRef>, CarrierError> {
        self.validate_current_continuity(continuity)?;
        self.validate_position_context(context)?;
        let mut selected = None;
        for (index, slot) in self.slots.slots_at(context, cell) {
            let position = match slot {
                Slot::Occupied {
                    committed: true,
                    position: Some(position),
                    ..
                }
                | Slot::NpcOccupied { position, .. } => position,
                Slot::CreatureOccupied {
                    position: Some(position),
                    ..
                } if slot.tile_entry_order().is_some() => position,
                _ => continue,
            };
            if position.position != cell {
                continue;
            }
            if position.context != context {
                return Err(CarrierError::PositionContextMismatch);
            }
            let actor = ActorRef::from_scoped_owner_parts(
                self.runtime_scope,
                self.scope_generation,
                position.actor_local_id,
                position.actor_local_generation,
            );
            if self.validate_ref(continuity, actor)? != index {
                return Err(CarrierError::PositionSnapshotMismatch);
            }
            let order = slot
                .tile_entry_order()
                .ok_or(CarrierError::PositionSnapshotMismatch)?;
            if order == 0 || selected.is_some_and(|(entry, _)| entry == order) {
                return Err(CarrierError::PositionSnapshotMismatch);
            }
            if selected.is_none_or(|(entry, _)| prefer(&order, &entry))
                && includes(ExactActorRef(actor))
            {
                selected = Some((order, actor));
            }
        }
        Ok(selected.map(|(_, actor)| actor))
    }
}
impl ChannelRuntimeV1 {
    /// Current source `Tile:getTopCreature` including Player and NPC subclasses.
    /// A source-qualified HP0 creature stays registered through its queued
    /// onDeath. Completed deaths retained only for corpse settlement are excluded.
    pub fn current_top_actor_on_cell(
        &self,
        cell: MovementLocalPosition,
    ) -> Result<Option<ExactActorRef>, CarrierError> {
        self.current_top_actor_on_cell_matching(cell, |_| true)
    }

    /// Apply the observer's visibility filter within the physical tile stack.
    pub fn current_top_actor_on_cell_matching(
        &self,
        cell: MovementLocalPosition,
        includes: impl Fn(ExactActorRef) -> bool,
    ) -> Result<Option<ExactActorRef>, CarrierError> {
        self.current_actor_on_cell_matching(cell, u64::gt, includes)
    }

    /// Crystal's Tile::getBottomVisibleCreature walks the physical stack in reverse.
    pub fn current_bottom_actor_on_cell_matching(
        &self,
        cell: MovementLocalPosition,
        includes: impl Fn(ExactActorRef) -> bool,
    ) -> Result<Option<ExactActorRef>, CarrierError> {
        self.current_actor_on_cell_matching(cell, u64::lt, includes)
    }

    fn current_actor_on_cell_matching(
        &self,
        cell: MovementLocalPosition,
        prefer: fn(&u64, &u64) -> bool,
        includes: impl Fn(ExactActorRef) -> bool,
    ) -> Result<Option<ExactActorRef>, CarrierError> {
        self.owner_fence()?;
        self.carrier
            .actor_on_cell_matching(
                &self.continuity,
                self.pinned_position_context(),
                LocalPosition {
                    x: cell.x,
                    y: cell.y,
                    floor: cell.floor,
                },
                prefer,
                includes,
            )
            .map(|actor| actor.map(ExactActorRef))
    }
    pub fn is_current_top_actor(&self, actor: ExactActorRef) -> Result<bool, CarrierError> {
        let position = self.read_actor_position(actor)?;
        if position.context() != self.pinned_movement_context() {
            return Err(CarrierError::PositionContextMismatch);
        }
        Ok(self.current_top_actor_on_cell(position.position())? == Some(actor))
    }
}
