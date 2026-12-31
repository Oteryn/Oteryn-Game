use super::*;

#[path = "positions/m40.rs"]
mod m40;

/// Lossless, private 32-byte position namespace. Both identifier kinds are
/// UUIDv7, so their fixed version nibble can carry the kind without growing
/// every actor slot. This is never a wire, database or canonical identity key.
/// Channel bytes retain version 7; Instance bytes use the internal tag 15 and
/// restore version 7 before constructing the typed scope. No Instance becomes
/// a ChannelId. The explicit local Slot budget remains 176 bytes.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct PositionScope {
    world: WorldId,
    tagged_local: [u8; 16],
}

impl PositionScope {
    pub(super) const fn channel(world: WorldId, channel: ChannelId) -> Self {
        Self {
            world,
            tagged_local: *channel.as_bytes(),
        }
    }

    // Only immutable runtime bindings validated by `new` reach this non-fallible path.
    pub(super) const fn from_validated_scope(scope: RuntimeScopeRefV1) -> Self {
        match scope {
            RuntimeScopeRefV1::Channel {
                world_id,
                channel_id,
            } => Self::channel(world_id, channel_id),
            RuntimeScopeRefV1::Instance {
                world_id,
                mut instance_id,
            } => {
                instance_id[6] |= 0x80;
                Self {
                    world: world_id,
                    tagged_local: instance_id,
                }
            }
        }
    }

    pub(super) fn new(scope: RuntimeScopeRefV1) -> Result<Self, CarrierError> {
        match scope {
            RuntimeScopeRefV1::Channel {
                world_id,
                channel_id,
            } => Ok(Self::channel(world_id, channel_id)),
            RuntimeScopeRefV1::Instance {
                world_id,
                instance_id,
            } => {
                RuntimeScopeRefV1::instance(world_id, instance_id)
                    .map_err(|_| CarrierError::WrongScope)?;
                let mut tagged_local = instance_id;
                tagged_local[6] |= 0x80;
                Ok(Self {
                    world: world_id,
                    tagged_local,
                })
            }
        }
    }

    pub(super) fn runtime_scope(self) -> Result<RuntimeScopeRefV1, CarrierError> {
        match self.tagged_local[6] >> 4 {
            7 => Ok(RuntimeScopeRefV1::channel(
                self.world,
                ChannelId::decode(&self.tagged_local).map_err(|_| CarrierError::WrongScope)?,
            )),
            15 => {
                let mut instance = self.tagged_local;
                instance[6] &= 0x7f;
                RuntimeScopeRefV1::instance(self.world, instance)
                    .map_err(|_| CarrierError::WrongScope)
            }
            _ => Err(CarrierError::WrongScope),
        }
    }
}

impl MovementPositionSnapshot {
    pub const fn facing(self) -> Option<MovementFacing> {
        self.0.version.facing
    }
    pub const fn position(self) -> MovementLocalPosition {
        let position = self.0.version.position;
        MovementLocalPosition {
            x: position.x,
            y: position.y,
            floor: position.floor,
        }
    }

    pub const fn context(self) -> MovementPositionContext {
        MovementPositionContext(self.0.version.context)
    }

    pub const fn revision(self) -> u64 {
        self.0.version.revision
    }

    /// The position revision of this actor's latest coordinate or floor change,
    /// or zero if it has not moved since admission. Turns and same-cell commits
    /// do not change it. Compare only within the same exact actor and context.
    pub const fn last_translation_revision(self) -> u64 {
        self.0.version.last_translation_revision
    }

    pub const fn world_id(self) -> WorldId {
        self.0.actor_ref.runtime_scope.world_id()
    }
}

impl CurrentOwnerMovementPosition<'_> {
    /// Turn in place through the same exact-snapshot owner fence as a cardinal step.
    pub fn commit_turn(
        &mut self,
        expected: MovementPositionSnapshot,
        facing: MovementFacing,
    ) -> Result<MovementPositionSnapshot, CarrierError> {
        let index = self
            .carrier
            .validate_ref(self.continuity, expected.0.actor_ref)?;
        if let Slot::NpcOccupied {
            position,
            hireling: None,
            ..
        } = &mut self.carrier.slots[index]
        {
            // `validate_ref` proved the exact occupied generation.
            if *position != expected.0.version {
                return Err(CarrierError::PositionSnapshotMismatch);
            }
            position.revision = position
                .revision
                .checked_add(1)
                .ok_or(CarrierError::PositionRevisionExhausted)?;
            position.facing = Some(facing);
            return Ok(MovementPositionSnapshot(PositionSnapshot {
                actor_ref: expected.0.actor_ref,
                version: *position,
            }));
        }
        let mut committed = self.carrier.compare_commit_position(
            self.continuity,
            expected.0,
            expected.0.version.context,
            expected.0.version.position,
        )?;
        committed.version.facing = Some(facing);
        match &mut self.carrier.slots[index] {
            Slot::Occupied { position, .. } | Slot::CreatureOccupied { position, .. } => {
                *position = Some(committed.version);
            }
            _ => unreachable!("position commit proved occupied exact slot"),
        }
        Ok(MovementPositionSnapshot(committed))
    }

    pub fn commit_spell_relocation<P: SpellRelocationProof>(
        &mut self,
        proof: P,
    ) -> Result<MovementPositionSnapshot, CarrierError> {
        let (actor, expected, next) = proof.parts();
        if actor.0 != expected.0.actor_ref {
            return Err(CarrierError::PositionSnapshotMismatch);
        }
        let snapshot = self.carrier.compare_commit_position(
            self.continuity,
            expected.0,
            expected.0.version.context,
            LocalPosition {
                x: next.x,
                y: next.y,
                floor: next.floor,
            },
        )?;
        Ok(MovementPositionSnapshot(snapshot))
    }
    pub fn read(&self, actor: ExactActorRef) -> Result<MovementPositionSnapshot, CarrierError> {
        self.carrier
            .read_movement_position(self.continuity, actor.0)
    }

    /// One same-floor adjacent grid move. The existing cardinal API keeps its
    /// four-neighbour contract; diagonals use the same exact-owner CAS for
    /// player/creature slots and never acquire NPC relocation authority.
    pub fn commit_grid_step(
        &mut self,
        expected: MovementPositionSnapshot,
        next: MovementLocalPosition,
    ) -> Result<MovementPositionSnapshot, CarrierError> {
        let before = expected.position();
        let (Some(dx), Some(dy)) = (next.x.checked_sub(before.x), next.y.checked_sub(before.y))
        else {
            return Err(CarrierError::MovementNonCardinal);
        };
        if next.floor != before.floor
            || !(-1..=1).contains(&dx)
            || !(-1..=1).contains(&dy)
            || (dx == 0 && dy == 0)
        {
            return Err(CarrierError::MovementNonCardinal);
        }
        if dx == 0 || dy == 0 {
            return self.commit_cardinal(expected, next);
        }
        let index = self
            .carrier
            .validate_ref(self.continuity, expected.0.actor_ref)?;
        let mut committed = self.carrier.compare_commit_position(
            self.continuity,
            expected.0,
            expected.0.version.context,
            LocalPosition {
                x: next.x,
                y: next.y,
                floor: next.floor,
            },
        )?;
        committed.version.facing = Some(if dx > 0 {
            MovementFacing::East
        } else {
            MovementFacing::West
        });
        match &mut self.carrier.slots[index] {
            Slot::Occupied { position, .. } | Slot::CreatureOccupied { position, .. } => {
                *position = Some(committed.version)
            }
            _ => unreachable!("exact grid commit proved a player or creature slot"),
        }
        Ok(MovementPositionSnapshot(committed))
    }

    pub fn commit_cardinal(
        &mut self,
        expected: MovementPositionSnapshot,
        next: MovementLocalPosition,
    ) -> Result<MovementPositionSnapshot, CarrierError> {
        let before = expected.position();
        let east = before.x.checked_add(1).is_some_and(|x| x == next.x) && next.y == before.y;
        let west = before.x.checked_sub(1).is_some_and(|x| x == next.x) && next.y == before.y;
        let south = before.y.checked_add(1).is_some_and(|y| y == next.y) && next.x == before.x;
        let north = before.y.checked_sub(1).is_some_and(|y| y == next.y) && next.x == before.x;
        if next.floor != before.floor || !(east || west || south || north) {
            return Err(CarrierError::MovementNonCardinal);
        }
        self.commit_adjacent(expected, next)
    }

    /// Commit one same-floor adjacent step, including a diagonal, against the exact snapshot.
    pub fn commit_adjacent(
        &mut self,
        expected: MovementPositionSnapshot,
        next: MovementLocalPosition,
    ) -> Result<MovementPositionSnapshot, CarrierError> {
        let before = expected.position();
        let dx = before.x.abs_diff(next.x);
        let dy = before.y.abs_diff(next.y);
        if next.floor != before.floor || dx > 1 || dy > 1 || (dx == 0 && dy == 0) {
            return Err(CarrierError::MovementNonCardinal);
        }
        self.carrier.commit_movement_position(
            self.continuity,
            expected.0,
            LocalPosition {
                x: next.x,
                y: next.y,
                floor: next.floor,
            },
        )
    }
}

#[cfg(any(test, feature = "test-support"))]
impl PreProductionPositionContext {
    /// Test builds only: a synthetic position context for the named scope. Production
    /// contexts come only from the runtime's pinned assignment.
    pub const fn for_test(
        world_id: WorldId,
        channel_id: ChannelId,
        scope_generation: ScopeOwnershipGeneration,
        coordinate_frame_marker: u64,
        map_revision_marker: u64,
        content_generation_marker: u64,
    ) -> Self {
        Self {
            scope: PositionScope::channel(world_id, channel_id),
            scope_generation,
            coordinate_frame_marker,
            map_revision_marker,
            content_generation_marker,
        }
    }
}

/// One positioned committed player of a census.
pub type PositionedPlayer = (ExactActorRef, MovementPositionSnapshot, GameSessionId);

/// One positioned actor of a census; a creature has no session.
pub type PositionedActor = (
    ExactActorRef,
    MovementPositionSnapshot,
    Option<GameSessionId>,
);

/// The rows of one [`ChannelRuntimeV1::positioned_actor_census`] around one place, with the place
/// they were asked for: the same question can be put again to see whether anything there changed.
#[derive(Debug, Clone)]
pub struct PositionedActorsNear {
    centre: MovementLocalPosition,
    reach: u16,
    rows: Vec<PositionedActor>,
}

impl PositionedActorsNear {
    pub fn centre(&self) -> MovementLocalPosition {
        self.centre
    }
}

impl std::ops::Deref for PositionedActorsNear {
    type Target = [PositionedActor];

    fn deref(&self) -> &Self::Target {
        &self.rows
    }
}

impl ChannelRuntimeV1 {
    /// The Movement owner context of this runtime's fixed Content pin; a step is eligible only
    /// for a position initialized under exactly this context.
    pub fn pinned_movement_context(&self) -> MovementPositionContext {
        MovementPositionContext(self.pinned_position_context())
    }
    /// Current-owner census (#162 5868482467, shared-lease P1 repair r4121956127): the local
    /// positions of every committed, currently-present player actor under this runtime's pinned
    /// Movement context — the same per-slot position this type's own `read()` reads for one
    /// actor, read here for all of them in one Channel-owner work item. No parallel tracking of
    /// actor positions is introduced: this reads the existing `slots` store directly, exactly as
    /// the existing test-only census methods below do, and reveals no slot index or generation to
    /// its caller. A world-object occupancy check intersects these positions' cells with a
    /// LocalObject's own collision footprint; it must read them under the same runtime lock and
    /// the same work item as the transition it gates, so the check is TOCTOU-free.
    /// Actual fixed-slot occupancy, including living creatures. Missing/foreign-context
    /// positions are unknown and refuse traversal; they are never interpreted as clear.
    pub fn position_occupied_by_other(
        &self,
        actor: ExactActorRef,
        destination: MovementLocalPosition,
    ) -> Result<bool, CarrierError> {
        self.position_occupied_excluding(Some(actor), destination)
    }
    /// Crystal Monster::isPushable checks the exact monster's base speed and authored policy.
    pub fn monster_is_pushable(
        &self,
        native: &oteryn_gameplay_content::content::native_gameplay::NativeGameplayState,
        actor: ExactActorRef,
    ) -> bool {
        native.source_digest() == self.content_pin().server_artifact_digest()
            && self.companion_snapshot(actor).is_ok_and(|snapshot| {
                snapshot.state.policy.base_speed != 0
                    && super::native_callback_placement::native_source_monster_movement(
                        native,
                        &snapshot.state.policy,
                    )
                    .is_some_and(|movement| movement.pushable)
            })
    }

    pub fn kill_blocking_monster(
        &mut self,
        pusher: ExactActorRef,
        target: ExactActorRef,
        now: u64,
    ) -> Result<bool, CarrierError> {
        let creature = self.companion_snapshot(target)?;
        let mut occurrence = b"monster-push:".to_vec();
        occurrence.extend_from_slice(&pusher.placement_identity());
        occurrence.extend_from_slice(&creature.position_revision.to_be_bytes());
        let damage = self.borrow_exact_actor_commit_at_us(now).commit_damage(
            target,
            OwnerDamageCommand {
                target: creature.state.policy.definition_key.as_bytes(),
                occurrence: &occurrence,
                binding: &occurrence,
                damage: creature.health,
            },
        )?;
        Ok(damage.applied && damage.health_after == 0)
    }

    /// Walkthrough applies only to committed players at the step destination.
    pub fn player_step_occupied(
        &self,
        actor: ExactActorRef,
        destination: MovementLocalPosition,
        can_walk_through: impl Fn(ExactActorRef, Option<GameSessionId>) -> bool,
    ) -> Result<bool, CarrierError> {
        self.position_occupied_with_walkthrough(
            Some(actor),
            destination,
            self.pinned_position_context(),
            true,
            Some(&can_walk_through),
            Some(actor),
        )
    }

    pub(super) fn position_occupied_excluding(
        &self,
        actor: Option<ExactActorRef>,
        destination: MovementLocalPosition,
    ) -> Result<bool, CarrierError> {
        self.position_occupied_excluding_in_context(
            actor,
            destination,
            self.pinned_position_context(),
            true,
        )
    }
    pub(super) fn position_occupied_excluding_in_context(
        &self,
        actor: Option<ExactActorRef>,
        destination: MovementLocalPosition,
        context: PreProductionPositionContext,
        require_position: bool,
    ) -> Result<bool, CarrierError> {
        self.position_occupied_with_walkthrough(
            actor,
            destination,
            context,
            require_position,
            None,
            actor,
        )
    }

    /// Check the physical Channel owner for a usable House exit cell.
    pub fn house_exit_cell_clear(&self, position: LocalPosition) -> Result<bool, CarrierError> {
        self.house_exit_cell_clear_except(position, None)
    }

    pub(super) fn house_exit_cell_clear_except(
        &self,
        position: LocalPosition,
        reserved_by: Option<ExactActorRef>,
    ) -> Result<bool, CarrierError> {
        let context = self.pinned_position_context();
        if self.carrier.slots.player_indexes().any(|index| {
            matches!(&self.carrier.slots[index], Slot::Occupied { committed: false, position: Some(held), .. }
                if held.context == context && held.position == position)
        }) {
            return Ok(false);
        }
        // A House resident has no Channel position to exclude. Ignore only
        // its own exit reservation while rechecking this Channel cell.
        self.position_occupied_with_walkthrough(
            None,
            MovementLocalPosition {
                x: position.x,
                y: position.y,
                floor: position.floor,
            },
            context,
            false,
            None,
            reserved_by,
        )
        .map(|occupied| !occupied)
    }

    fn position_occupied_with_walkthrough(
        &self,
        actor: Option<ExactActorRef>,
        destination: MovementLocalPosition,
        context: PreProductionPositionContext,
        require_position: bool,
        can_walk_through: Option<&dyn Fn(ExactActorRef, Option<GameSessionId>) -> bool>,
        except_house_exit: Option<ExactActorRef>,
    ) -> Result<bool, CarrierError> {
        let source_index = actor
            .map(|actor| {
                let index = self.carrier.validate_ref(&self.continuity, actor.0)?;
                // Companion validation also excludes its already-validated future free-head slot.
                if !require_position && (matches!(&self.carrier.slots[index], Slot::CreatureReserved { generation, .. }
                    if *generation == actor.0.actor_local_generation.0)
                    || matches!(&self.carrier.slots[index], Slot::VacantReusable { generation, .. }
                        if generation.checked_add(1) == Some(actor.0.actor_local_generation.0))) {
                    Ok(index)
                } else {
                    self.carrier.current_slot_index(&self.continuity, actor.0)
                }
            })
            .transpose()?;
        let cell = LocalPosition {
            x: destination.x,
            y: destination.y,
            floor: destination.floor,
        };
        if self
            .carrier
            .house_exit_reserves(cell, except_house_exit.map(|actor| actor.0))
        {
            return Ok(true);
        }
        if source_index.is_some_and(|index| matches!(&self.carrier.slots[index], Slot::Occupied { position: Some(_), lifecycle, .. } if lifecycle.staff_ghost))
        {
            return Ok(false);
        }
        for (index, slot) in self.carrier.slots.slots_at(context, cell) {
            if Some(index) == source_index
                || matches!(slot, Slot::Occupied { lifecycle, .. } if lifecycle.staff_ghost)
            {
                continue;
            }
            let spell_combat = match slot {
                Slot::Occupied { spell_combat, .. }
                | Slot::CreatureOccupied { spell_combat, .. } => Some(spell_combat),
                _ => None,
            };
            if spell_combat
                .and_then(|state| state.pending_owner.as_ref())
                .and_then(|reservation| reservation.destination())
                .is_some_and(|(relocated, reserved)| {
                    Some(relocated) != actor && reserved == destination
                })
            {
                return Ok(true);
            }
            let version = match slot {
                Slot::Occupied {
                    committed: true,
                    position,
                    ..
                } => *position,
                Slot::CreatureOccupied {
                    health, position, ..
                } if *health > 0 => *position,
                Slot::CreatureReserved { planned, .. } => match planned.as_ref() {
                    Slot::CreatureOccupied { position, .. } => *position,
                    _ => return Err(CarrierError::PlanConflict),
                },
                Slot::NpcOccupied {
                    position,
                    hireling: None,
                    ..
                } => Some(*position),
                _ => continue,
            };
            let Some(version) = version else {
                if matches!(slot, Slot::Occupied { .. })
                    && self
                        .carrier
                        .house_custody
                        .iter()
                        .any(|resident| resident.actor.actor_local_id() as usize - 1 == index)
                {
                    continue;
                }
                if require_position {
                    return Err(CarrierError::PositionSnapshotMismatch);
                }
                continue;
            };
            if version.context != context {
                if require_position {
                    return Err(CarrierError::PositionContextMismatch);
                }
                continue;
            }
            if version.position == cell {
                if let (
                    Some(can_walk_through),
                    Slot::Occupied {
                        committed: true,
                        game_session_id,
                        ..
                    },
                ) = (can_walk_through, slot)
                    && can_walk_through(
                        ExactActorRef(ActorRef::from_scoped_owner_parts(
                            self.binding.runtime_scope,
                            self.binding.scope_generation,
                            version.actor_local_id,
                            version.actor_local_generation,
                        )),
                        *game_session_id,
                    )
                {
                    continue;
                }
                return Ok(true);
            }
        }
        Ok(false)
    }
    /// Whether `actor`'s own unresolved spell reservation relocates somebody into `cell`.
    /// `position_occupied_by_other` skips the issuer's slot, so a world-object gate that must
    /// not close a tile onto the issuer's pending destination asks this as well.
    pub fn reserved_into_by_own_pending(
        &self,
        actor: ExactActorRef,
        cell: MovementLocalPosition,
    ) -> Result<bool, CarrierError> {
        let index = self.carrier.current_slot_index(&self.continuity, actor.0)?;
        Ok(match self.carrier.slots.get(index) {
            Some(
                Slot::Occupied { spell_combat, .. } | Slot::CreatureOccupied { spell_combat, .. },
            ) => spell_combat
                .pending_owner
                .as_ref()
                .and_then(|reservation| reservation.destination())
                .is_some_and(|(_, reserved)| reserved == cell),
            _ => false,
        })
    }
    pub fn committed_player_positions(&self) -> Vec<MovementLocalPosition> {
        let context = self.pinned_position_context();
        self.carrier
            .slots
            .iter()
            .filter_map(|slot| match slot {
                Slot::Occupied {
                    game_session_id: Some(_),
                    committed: true,
                    position: Some(version),
                    lifecycle,
                    ..
                } if version.context == context && !lifecycle.staff_ghost => {
                    Some(MovementLocalPosition {
                        x: version.position.x,
                        y: version.position.y,
                        floor: version.position.floor,
                    })
                }
                _ => None,
            })
            .collect()
    }
    /// The carrier's slots: every actor of this runtime, of any kind, takes one. A ledger with
    /// at most one entry per slot is bounded by it.
    pub fn actor_slot_capacity(&self) -> usize {
        self.carrier.slots.len()
    }
    /// AI-4 (GAME-AI-01 slice §4.6): true only while `actor` names a live (`health > 0`)
    /// creature generation of this runtime. A player, a stale or dead generation, a vacant slot
    /// or another scope is false.
    pub fn contains_live_creature(&self, actor: ExactActorRef) -> bool {
        let Ok(index) = self.carrier.validate_ref(&self.continuity, actor.0) else {
            return false;
        };
        matches!(
            &self.carrier.slots[index],
            Slot::CreatureOccupied { generation, health, .. }
                if *generation == actor.0.actor_local_generation.0 && *health > 0
        )
    }
    /// AI-4 (§4.6): the current position of a live creature or committed player actor, read in
    /// the owner work item that uses it. A value snapshot, never an authority token.
    pub fn read_actor_position(
        &self,
        actor: ExactActorRef,
    ) -> Result<MovementPositionSnapshot, CarrierError> {
        self.carrier
            .read_position(&self.continuity, actor.0)
            .map(MovementPositionSnapshot)
    }
    /// Read the existing Movement position of any currently placed role,
    /// including NPCs. This grants no combat eligibility or mutation authority;
    /// the combat/AI reader above deliberately continues to exclude NPCs.
    pub fn read_movement_actor_position(
        &self,
        actor: ExactActorRef,
    ) -> Result<MovementPositionSnapshot, CarrierError> {
        self.carrier
            .read_movement_position(&self.continuity, actor.0)
    }
    /// Complete bounded census of the owner's positioned committed players and
    /// live creatures. These current value snapshots grant no mutation authority;
    /// each consumer must revalidate exact actors, session and positions at commit.
    pub fn positioned_actor_census(
        &self,
    ) -> Result<
        Vec<(
            ExactActorRef,
            MovementPositionSnapshot,
            Option<GameSessionId>,
        )>,
        CarrierError,
    > {
        self.census(false)
    }
    /// ATTACK0-RL-03: the creature melee census. It also lists committed players whose control
    /// was lost and who stay positioned; the consumer admits only those still in fight.
    pub fn positioned_melee_census(
        &self,
    ) -> Result<
        Vec<(
            ExactActorRef,
            MovementPositionSnapshot,
            Option<GameSessionId>,
        )>,
        CarrierError,
    > {
        self.census(true)
    }
    /// The rows of [`Self::positioned_melee_census`] that a pass over the played areas needs, in
    /// the same order: every player, the creatures at most `reach` columns and rows from one of
    /// `centres`, some farther ones, and the `also` named creatures wherever they stand.
    pub fn positioned_melee_census_near(
        &self,
        centres: impl IntoIterator<Item = MovementLocalPosition>,
        reach: u16,
        also: impl IntoIterator<Item = ExactActorRef>,
    ) -> Result<
        Vec<(
            ExactActorRef,
            MovementPositionSnapshot,
            Option<GameSessionId>,
        )>,
        CarrierError,
    > {
        let slots = &self.carrier.slots;
        let mut indexes = slots
            .player_indexes()
            .collect::<std::collections::BTreeSet<_>>();
        for centre in centres {
            let centre = LocalPosition {
                x: centre.x,
                y: centre.y,
                floor: centre.floor,
            };
            indexes.extend(slots.indexes_near(self.pinned_position_context(), centre, reach));
        }
        indexes.extend(
            also.into_iter()
                .filter_map(|actor| usize::try_from(actor.actor_local_id()).ok()?.checked_sub(1)),
        );
        self.census_of(indexes.into_iter(), true)
    }
    /// The live creatures standing on `cell`, with their positions, in the order of
    /// [`Self::positioned_melee_census`]. Only that cell's slots are read.
    pub fn positioned_creatures_at(
        &self,
        cell: MovementLocalPosition,
    ) -> Vec<(ExactActorRef, MovementPositionSnapshot)> {
        let at = LocalPosition {
            x: cell.x,
            y: cell.y,
            floor: cell.floor,
        };
        let indexes = self
            .carrier
            .slots
            .indexes_at(self.pinned_position_context(), at);
        self.census_of(indexes, true)
            .unwrap_or_default()
            .into_iter()
            .filter(|(_, position, session)| session.is_none() && position.position() == cell)
            .map(|(actor, position, _)| (actor, position))
            .collect()
    }
    /// Whether the Channel holds any positioned live creature. The first one answers.
    pub fn any_positioned_live_creature(&self) -> bool {
        self.carrier.slots.iter().any(|slot| {
            matches!(slot, Slot::CreatureOccupied { health, position: Some(_), .. } if *health > 0)
        })
    }
    /// The players of [`Self::positioned_melee_census`], in the same order, without reading the
    /// position of every creature of the World first.
    pub fn positioned_player_sessions(
        &self,
    ) -> Result<Vec<(ExactActorRef, GameSessionId)>, CarrierError> {
        self.carrier.validate_current_continuity(&self.continuity)?;
        self.owner_fence()?;
        let mut players = Vec::new();
        for index in self.carrier.slots.player_indexes() {
            if let Some(Slot::Occupied {
                generation,
                game_session_id: Some(session),
                committed: true,
                position: Some(_),
                ..
            }) = self.carrier.slots.get(index)
            {
                players.push((index, *generation, *session));
            }
        }
        players
            .into_iter()
            .map(|(index, generation, session)| {
                let actor = ExactActorRef(ActorRef::from_scoped_owner_parts(
                    self.binding.runtime_scope,
                    self.binding.scope_generation,
                    ActorLocalId(
                        u32::try_from(index + 1)
                            .map_err(|_| CarrierError::CapacityArithmeticOverflow)?,
                    ),
                    ActorLocalGeneration(generation),
                ));
                if self.read_actor_position(actor)?.context() != self.pinned_movement_context() {
                    return Err(CarrierError::PositionContextMismatch);
                }
                Ok((actor, session))
            })
            .collect()
    }
    fn census(
        &self,
        include_control_lost: bool,
    ) -> Result<
        Vec<(
            ExactActorRef,
            MovementPositionSnapshot,
            Option<GameSessionId>,
        )>,
        CarrierError,
    > {
        // SPAWN-CEILINGS-1 (Codex 4242381774): the census reads the occupied index in slot order,
        // so a pass costs the actors present, not the capacity, and its order is unchanged.
        let mut indexes = Vec::new();
        indexes
            .try_reserve_exact(self.carrier.occupied.len())
            .map_err(|_| CarrierError::AllocationFailed)?;
        for &index in &self.carrier.occupied {
            indexes.push(
                usize::try_from(index).map_err(|_| CarrierError::CapacityArithmeticOverflow)?,
            );
        }
        indexes.sort_unstable();
        self.census_of(indexes.into_iter(), include_control_lost)
    }
    /// The players of [`Self::positioned_actor_census`], in the same order, read without a visit
    /// to the World's creatures.
    pub fn positioned_player_census(&self) -> Result<Vec<PositionedPlayer>, CarrierError> {
        self.player_census(false)
    }
    /// The players of [`Self::positioned_melee_census`], in the same order, read without a visit
    /// to the World's creatures.
    pub fn positioned_melee_player_census(&self) -> Result<Vec<PositionedPlayer>, CarrierError> {
        self.player_census(true)
    }
    /// The players of [`Self::positioned_melee_player_census`] at most `reach` columns and rows
    /// from `centre`, on every floor, in the same order; without `include_control_lost` those of
    /// [`Self::positioned_player_census`]. What it costs follows the players there.
    pub fn positioned_players_near(
        &self,
        centre: MovementLocalPosition,
        reach: u16,
        include_control_lost: bool,
    ) -> Result<Vec<PositionedPlayer>, CarrierError> {
        let centre = LocalPosition {
            x: centre.x,
            y: centre.y,
            floor: centre.floor,
        };
        let slots = &self.carrier.slots;
        let players = slots
            .indexes_near(self.pinned_position_context(), centre, reach)
            .filter(|index| matches!(slots.get(*index), Some(Slot::Occupied { .. })));
        Ok(self
            .census_of(players, include_control_lost)?
            .into_iter()
            .filter_map(|(actor, position, session)| Some((actor, position, session?)))
            .collect())
    }
    /// The players and live creatures of [`Self::positioned_actor_census`] at most `reach` columns
    /// and rows from `centre`, on every floor, in the same order. What it costs follows the actors
    /// there, not the World's population.
    pub fn positioned_actors_near(
        &self,
        centre: MovementLocalPosition,
        reach: u16,
    ) -> Result<PositionedActorsNear, CarrierError> {
        let place = LocalPosition {
            x: centre.x,
            y: centre.y,
            floor: centre.floor,
        };
        let slots = &self.carrier.slots;
        let mut rows = self.census_of(
            slots.indexes_near(self.pinned_position_context(), place, reach),
            false,
        )?;
        rows.retain(|(_, position, _)| {
            let at = position.position();
            at.x.abs_diff(centre.x) <= u32::from(reach)
                && at.y.abs_diff(centre.y) <= u32::from(reach)
        });
        Ok(PositionedActorsNear {
            centre,
            reach,
            rows,
        })
    }
    /// The players and live creatures of [`Self::positioned_actor_census`] in the smallest
    /// rectangle that holds all of `cells` (column, row, floor), on every floor and in the same
    /// order; `include_control_lost` adds the players of [`Self::positioned_melee_census`].
    pub fn positioned_actors_around(
        &self,
        cells: impl IntoIterator<Item = (i32, i32, i16)>,
        include_control_lost: bool,
    ) -> Result<Vec<PositionedActor>, CarrierError> {
        let mut cells = cells.into_iter();
        let Some((x, y, floor)) = cells.next() else {
            return Ok(Vec::new());
        };
        let (mut low, mut high) = ((x, y), (x, y));
        for (x, y, _) in cells {
            low = (low.0.min(x), low.1.min(y));
            high = (high.0.max(x), high.1.max(y));
        }
        let half = |low: i32, high: i32| high.abs_diff(low).div_ceil(2);
        let (across, down) = (half(low.0, high.0), half(low.1, high.1));
        let slots = &self.carrier.slots;
        let mut rows = match u16::try_from(across.max(down)) {
            Ok(reach) => {
                let centre = LocalPosition {
                    x: low.0.saturating_add_unsigned(across),
                    y: low.1.saturating_add_unsigned(down),
                    floor,
                };
                self.census_of(
                    slots.indexes_near(self.pinned_position_context(), centre, reach),
                    include_control_lost,
                )?
            }
            Err(_) => self.census_of(0..slots.len(), include_control_lost)?,
        };
        rows.retain(|(_, position, _)| {
            let at = position.position();
            (low.0..=high.0).contains(&at.x) && (low.1..=high.1).contains(&at.y)
        });
        Ok(rows)
    }
    /// The rows of [`Self::positioned_melee_census`] that are players, so each has a session,
    /// read without a visit to the World's creatures.
    pub fn positioned_melee_player_rows(&self) -> Result<Vec<PositionedActor>, CarrierError> {
        self.census_of(self.carrier.slots.player_indexes(), true)
    }
    /// Refuses when anybody came to, left or moved within the place `expected` was read at.
    pub fn validate_positioned_actors_near(
        &self,
        expected: &PositionedActorsNear,
    ) -> Result<(), CarrierError> {
        let current = self.positioned_actors_near(expected.centre, expected.reach)?;
        if current.rows == expected.rows {
            Ok(())
        } else {
            Err(CarrierError::PlayerReservationMismatch)
        }
    }
    /// The session `actor` has in [`Self::positioned_melee_player_census`]. Reads one slot.
    pub fn positioned_player_session(&self, actor: ExactActorRef) -> Option<GameSessionId> {
        let index = usize::try_from(actor.actor_local_id())
            .ok()?
            .checked_sub(1)?;
        self.census_of(std::iter::once(index), true)
            .ok()?
            .into_iter()
            .find(|(found, ..)| *found == actor)?
            .2
    }
    fn player_census(
        &self,
        include_control_lost: bool,
    ) -> Result<Vec<PositionedPlayer>, CarrierError> {
        Ok(self
            .census_of(self.carrier.slots.player_indexes(), include_control_lost)?
            .into_iter()
            .filter_map(|(actor, position, session)| Some((actor, position, session?)))
            .collect())
    }
    fn census_of(
        &self,
        indexes: impl Iterator<Item = usize>,
        include_control_lost: bool,
    ) -> Result<
        Vec<(
            ExactActorRef,
            MovementPositionSnapshot,
            Option<GameSessionId>,
        )>,
        CarrierError,
    > {
        self.carrier.validate_current_continuity(&self.continuity)?;
        self.owner_fence()?;
        let context = self.pinned_movement_context();
        let mut result = Vec::new();
        result
            .try_reserve(indexes.size_hint().0)
            .map_err(|_| CarrierError::CapacityArithmeticOverflow)?;
        for index in indexes {
            let Some(slot) = self.carrier.slots.get(index) else {
                continue;
            };
            let (generation, session) = match slot {
                Slot::Occupied {
                    generation,
                    game_session_id: Some(session),
                    committed: true,
                    lifecycle,
                    position: Some(_),
                    ..
                } if include_control_lost || lifecycle.control_loss.is_none() => {
                    (*generation, Some(*session))
                }
                Slot::CreatureOccupied {
                    generation,
                    health,
                    position: Some(_),
                    ..
                } if *health > 0 => (*generation, None),
                _ => continue,
            };
            let actor = ExactActorRef(ActorRef::from_scoped_owner_parts(
                self.binding.runtime_scope,
                self.binding.scope_generation,
                ActorLocalId(
                    u32::try_from(index + 1)
                        .map_err(|_| CarrierError::CapacityArithmeticOverflow)?,
                ),
                ActorLocalGeneration(generation),
            ));
            let position = self.read_actor_position(actor)?;
            if position.context() != context {
                return Err(CarrierError::PositionContextMismatch);
            }
            result.push((actor, position, session));
        }
        Ok(result)
    }
    /// Local, bounded owner lookup for an independently resolved current GameSession.
    /// Names and privacy permission are resolved by their owners before using this read.
    pub fn positioned_player_for_session(
        &self,
        session: GameSessionId,
    ) -> Result<Option<(ExactActorRef, MovementPositionSnapshot)>, CarrierError> {
        self.carrier.validate_current_continuity(&self.continuity)?;
        let mut result = None;
        for (index, slot) in self.carrier.slots.player_slots() {
            let Slot::Occupied {
                generation,
                game_session_id: Some(current),
                committed: true,
                lifecycle,
                position: Some(_),
                ..
            } = slot
            else {
                continue;
            };
            if lifecycle.control_loss.is_some() || *current != session {
                continue;
            }
            if result.is_some() {
                return Err(CarrierError::PlayerReservationMismatch);
            }
            let actor = ExactActorRef(ActorRef::from_scoped_owner_parts(
                self.binding.runtime_scope,
                self.binding.scope_generation,
                ActorLocalId(
                    u32::try_from(index + 1)
                        .map_err(|_| CarrierError::CapacityArithmeticOverflow)?,
                ),
                ActorLocalGeneration(*generation),
            ));
            let position = self.read_actor_position(actor)?;
            if position.context() != self.pinned_movement_context() {
                return Err(CarrierError::PositionContextMismatch);
            }
            result = Some((actor, position));
        }
        Ok(result)
    }
    /// What [`Self::positioned_player_for_session`] finds for each session that has a player here,
    /// read in one pass over the players. A session it refuses is left out.
    pub fn positioned_players_by_session(
        &self,
    ) -> Result<std::collections::HashMap<GameSessionId, MovementPositionSnapshot>, CarrierError>
    {
        self.carrier.validate_current_continuity(&self.continuity)?;
        let context = self.pinned_movement_context();
        let mut found = std::collections::HashMap::new();
        for (index, slot) in self.carrier.slots.player_slots() {
            let Slot::Occupied {
                generation,
                game_session_id: Some(session),
                committed: true,
                lifecycle,
                position: Some(_),
                ..
            } = slot
            else {
                continue;
            };
            if lifecycle.control_loss.is_some() {
                continue;
            }
            let actor = ExactActorRef(ActorRef::from_scoped_owner_parts(
                self.binding.runtime_scope,
                self.binding.scope_generation,
                ActorLocalId(
                    u32::try_from(index + 1)
                        .map_err(|_| CarrierError::CapacityArithmeticOverflow)?,
                ),
                ActorLocalGeneration(*generation),
            ));
            let position = self
                .read_actor_position(actor)
                .ok()
                .filter(|position| position.context() == context);
            found
                .entry(*session)
                .and_modify(|held| *held = None)
                .or_insert(position);
        }
        Ok(found
            .into_iter()
            .filter_map(|(session, position)| Some((session, position?)))
            .collect())
    }
    /// The compact position context of this runtime's fixed Content pin.
    pub(super) fn pinned_position_context(&self) -> PreProductionPositionContext {
        let prefix = |digest: &[u8; 32]| {
            u64::from_be_bytes([
                digest[0], digest[1], digest[2], digest[3], digest[4], digest[5], digest[6],
                digest[7],
            ])
        };
        PreProductionPositionContext {
            scope: positions::PositionScope::from_validated_scope(self.binding.runtime_scope),
            scope_generation: self.binding.scope_generation,
            coordinate_frame_marker: prefix(&self.content.frame_binding_digest()),
            map_revision_marker: prefix(&self.content.map_revision_digest()),
            content_generation_marker: self.content.activation_sequence(),
        }
    }
    /// #935 first-entry position initialization: the Channel owner writes the
    /// pinned generation's start cell for one committed, unpositioned player
    /// actor. The context comes only from this runtime's assignment binding and
    /// Content pin. An exact retry reconciles the completed initialization
    /// without another write (later Movement is not undone); a stale or
    /// recycled actor, or one positioned under another context, gets no write.
    pub fn initialize_first_entry_position(
        &mut self,
        actor: ExactActorRef,
    ) -> Result<FirstEntryPosition, CarrierError> {
        self.initialize_first_entry_position_at(actor, self.content.entry_start())
    }

    pub(super) fn initialize_first_entry_position_at(
        &mut self,
        actor: ExactActorRef,
        position: LocalPosition,
    ) -> Result<FirstEntryPosition, CarrierError> {
        let context = self.pinned_position_context();
        match self
            .carrier
            .initialize_position(&self.continuity, actor.0, context, position)
        {
            Ok(snapshot) => Ok(FirstEntryPosition::Initialized(MovementPositionSnapshot(
                snapshot,
            ))),
            Err(CarrierError::PositionAlreadyInitialized) => {
                let current = self.carrier.read_position(&self.continuity, actor.0)?;
                if current.version.context == context {
                    Ok(FirstEntryPosition::Reconciled(MovementPositionSnapshot(
                        current,
                    )))
                } else {
                    Err(CarrierError::PositionAlreadyInitialized)
                }
            }
            Err(error) => Err(error),
        }
    }
}

impl ChannelActorCarrier {
    pub(super) fn current_slot_index(
        &self,
        continuity: &NamespaceContinuityGuard,
        actor: ActorRef,
    ) -> Result<usize, CarrierError> {
        let index = self.validate_ref(continuity, actor)?;
        match &self.slots[index] {
            Slot::Occupied { generation, .. }
            | Slot::CreatureOccupied { generation, .. }
            | Slot::NpcOccupied { generation, .. }
                if *generation == actor.actor_local_generation.0 =>
            {
                Ok(index)
            }
            _ => Err(CarrierError::StaleActorGeneration),
        }
    }

    pub(super) fn current_owner_movement_position<'a>(
        &'a mut self,
        continuity: &'a NamespaceContinuityGuard,
    ) -> CurrentOwnerMovementPosition<'a> {
        CurrentOwnerMovementPosition {
            carrier: self,
            continuity,
        }
    }
    /// GAME-AI-01-ACTION-INTEGRATION-FIRST-CREATURE-SLICE-V1 §4.5 ("Creature slots become
    /// Movement-capable actors of the same Movement owner"): a creature slot with a live
    /// (`health > 0`) generation reads exactly like a player slot here. `validate_ref` already
    /// rejects a stale generation, a vacant slot or an exhausted one before this is reached, and
    /// `read_position`/`compare_commit_position` already branch on `Slot::CreatureOccupied`
    /// identically to `Slot::Occupied` for position facts. NPC-BEHAVIOUR-0 §4.4 also admits
    /// the existing NPC slot to this Movement read; the separate combat/AI position read
    /// continues to exclude NPCs.
    pub(super) fn read_movement_position(
        &self,
        continuity: &NamespaceContinuityGuard,
        actor_ref: ActorRef,
    ) -> Result<MovementPositionSnapshot, CarrierError> {
        let index = self.validate_ref(continuity, actor_ref)?;
        if let Slot::NpcOccupied {
            generation,
            position,
            hireling: None,
            ..
        } = &self.slots[index]
        {
            if *generation != actor_ref.actor_local_generation.0 {
                return Err(CarrierError::StaleActorGeneration);
            }
            if position.actor_local_id != actor_ref.actor_local_id
                || position.actor_local_generation != actor_ref.actor_local_generation
            {
                return Err(CarrierError::PositionSnapshotMismatch);
            }
            return Ok(MovementPositionSnapshot(PositionSnapshot {
                actor_ref,
                version: *position,
            }));
        }
        self.read_position(continuity, actor_ref)
            .map(MovementPositionSnapshot)
    }
    /// See [`Self::read_movement_position`]: a creature slot commits its cardinal step through
    /// the same compare-commit path a player's does (§4.5). The NPC branch writes that
    /// actor's existing position only after current-owner, exact-snapshot and cardinal
    /// checks. It does not grant NPCs the spell relocation or combat position paths.
    fn commit_movement_position(
        &mut self,
        continuity: &NamespaceContinuityGuard,
        expected: PositionSnapshot,
        next: LocalPosition,
    ) -> Result<MovementPositionSnapshot, CarrierError> {
        let index = self.validate_ref(continuity, expected.actor_ref)?;
        if let Slot::NpcOccupied {
            generation,
            position,
            hireling: None,
            ..
        } = &self.slots[index]
        {
            if self.house_exit_reserves(next, Some(expected.actor_ref)) {
                return Err(CarrierError::PositionSnapshotMismatch);
            }
            self.validate_position_context(expected.version.context)?;
            if *generation != expected.actor_ref.actor_local_generation.0
                || position.actor_local_id != expected.actor_ref.actor_local_id
                || position.actor_local_generation != expected.actor_ref.actor_local_generation
                || *position != expected.version
            {
                return Err(CarrierError::PositionSnapshotMismatch);
            }
            let facing = match (
                next.floor == position.position.floor,
                next.x.checked_sub(position.position.x),
                next.y.checked_sub(position.position.y),
            ) {
                (true, Some(1), Some(-1..=1)) => MovementFacing::East,
                (true, Some(-1), Some(-1..=1)) => MovementFacing::West,
                (true, Some(0), Some(1)) => MovementFacing::South,
                (true, Some(0), Some(-1)) => MovementFacing::North,
                _ => return Err(CarrierError::MovementNonCardinal),
            };
            let order = self.next_tile_entry_order()?;
            let revision = position
                .revision
                .checked_add(1)
                .ok_or(CarrierError::PositionRevisionExhausted)?;
            let version = VersionedPosition {
                position: next,
                revision,
                last_translation_revision: revision,
                facing: Some(facing),
                ..*position
            };
            let Slot::NpcOccupied { position, .. } = &mut self.slots[index] else {
                unreachable!("exclusively borrowed NPC slot remains current");
            };
            *position = version;
            self.install_tile_entry_order(index, order);
            return Ok(MovementPositionSnapshot(PositionSnapshot {
                actor_ref: expected.actor_ref,
                version,
            }));
        }
        // An exclusive carrier borrow prevents a slot replacement between this check and
        // the existing private exact-snapshot/revision compare-commit.
        self.compare_commit_position(continuity, expected, expected.version.context, next)
            .map(MovementPositionSnapshot)
    }
    pub(super) fn validate_position_context(
        &self,
        context: PreProductionPositionContext,
    ) -> Result<(), CarrierError> {
        if context.scope != PositionScope::new(self.runtime_scope)?
            || context.scope_generation != self.scope_generation
            || context.coordinate_frame_marker == 0
            || context.map_revision_marker == 0
            || context.content_generation_marker == 0
        {
            return Err(CarrierError::InvalidPreProductionPositionContext);
        }
        Ok(())
    }
    /// Private preproduction-only initial binding; existing actor admission
    /// cannot silently invent a position or a Content activation context.
    pub fn initialize_position(
        &mut self,
        continuity: &NamespaceContinuityGuard,
        actor_ref: ActorRef,
        context: PreProductionPositionContext,
        position: LocalPosition,
    ) -> Result<PositionSnapshot, CarrierError> {
        if self.house_exit_reserves(position, Some(actor_ref)) {
            return Err(CarrierError::PositionSnapshotMismatch);
        }
        self.initialize_house_origin(continuity, actor_ref, context, position)
    }

    /// House recovery can seed the saved origin before taking House custody
    /// in the same runtime turn. Its saved origin is not a Channel placement.
    pub(super) fn initialize_house_origin(
        &mut self,
        continuity: &NamespaceContinuityGuard,
        actor_ref: ActorRef,
        context: PreProductionPositionContext,
        position: LocalPosition,
    ) -> Result<PositionSnapshot, CarrierError> {
        let index = self.validate_ref(continuity, actor_ref)?;
        self.assert_slot_spell_unreserved(index)?;
        self.validate_position_context(context)?;
        let order = self.next_tile_entry_order()?;
        let result = match &mut self.slots[index] {
            Slot::CreatureOccupied {
                generation,
                health: 0,
                ..
            } if *generation == actor_ref.actor_local_generation.0 => {
                Err(CarrierError::CreatureNotActionable)
            }
            Slot::Occupied {
                generation,
                committed: true,
                position: stored @ None,
                ..
            }
            | Slot::CreatureOccupied {
                generation,
                position: stored @ None,
                health: 1..,
                ..
            } if *generation == actor_ref.actor_local_generation.0 => {
                let version = VersionedPosition {
                    actor_local_id: actor_ref.actor_local_id,
                    actor_local_generation: actor_ref.actor_local_generation,
                    context,
                    position,
                    revision: 1,
                    last_translation_revision: 0,
                    facing: None,
                };
                *stored = Some(version);
                Ok(PositionSnapshot { actor_ref, version })
            }
            Slot::Occupied {
                generation,
                committed: true,
                position: Some(_),
                ..
            }
            | Slot::CreatureOccupied {
                generation,
                position: Some(_),
                ..
            } if *generation == actor_ref.actor_local_generation.0 => {
                Err(CarrierError::PositionAlreadyInitialized)
            }
            _ => Err(CarrierError::StaleActorGeneration),
        };
        if result.is_ok() {
            self.install_tile_entry_order(index, order);
        }
        result
    }
    /// One direct occupied-slot read under the independently current owner.
    pub fn read_position(
        &self,
        continuity: &NamespaceContinuityGuard,
        actor_ref: ActorRef,
    ) -> Result<PositionSnapshot, CarrierError> {
        let index = self.validate_ref(continuity, actor_ref)?;
        match &self.slots[index] {
            Slot::Occupied {
                generation,
                committed: true,
                position: Some(version),
                ..
            }
            | Slot::CreatureOccupied {
                generation,
                position: Some(version),
                ..
            } if *generation == actor_ref.actor_local_generation.0 => {
                if version.actor_local_id != actor_ref.actor_local_id
                    || version.actor_local_generation != actor_ref.actor_local_generation
                {
                    return Err(CarrierError::PositionSnapshotMismatch);
                }
                Ok(PositionSnapshot {
                    actor_ref,
                    version: *version,
                })
            }
            Slot::Occupied {
                generation,
                committed: true,
                position: None,
                ..
            }
            | Slot::CreatureOccupied {
                generation,
                position: None,
                ..
            } if *generation == actor_ref.actor_local_generation.0 => {
                Err(CarrierError::PositionUnavailable)
            }
            _ => Err(CarrierError::StaleActorGeneration),
        }
    }
    /// Compare and commit exactly one replacement in the same actor slot.
    /// All fallible checks run before the sole mutation and no alternate store
    /// or movement timing authority participates.
    pub fn compare_commit_position(
        &mut self,
        continuity: &NamespaceContinuityGuard,
        expected: PositionSnapshot,
        next_context: PreProductionPositionContext,
        next_position: LocalPosition,
    ) -> Result<PositionSnapshot, CarrierError> {
        self.compare_commit_position_with_summon_lifecycle(
            continuity,
            expected,
            next_context,
            next_position,
            false,
        )
    }
    pub(super) fn compare_commit_position_with_summon_lifecycle(
        &mut self,
        continuity: &NamespaceContinuityGuard,
        expected: PositionSnapshot,
        next_context: PreProductionPositionContext,
        next_position: LocalPosition,
        allow_self_removal: bool,
    ) -> Result<PositionSnapshot, CarrierError> {
        self.compare_commit_position_bounded(
            continuity,
            expected,
            next_context,
            next_position,
            allow_self_removal,
            false,
        )
    }
    pub(super) fn compare_commit_registered_source_position(
        &mut self,
        continuity: &NamespaceContinuityGuard,
        expected: PositionSnapshot,
        next_context: PreProductionPositionContext,
        next_position: LocalPosition,
    ) -> Result<PositionSnapshot, CarrierError> {
        let index = self.validate_ref(continuity, expected.actor_ref)?;
        if !matches!(&self.slots[index], Slot::CreatureOccupied { health: 0, committed, spell_combat, .. }
            if spell_combat.native_death_events.is_some() && !spell_combat.source_death_completed && committed.lethal().is_some())
        {
            return Err(CarrierError::CreatureNotActionable);
        }
        self.compare_commit_position_bounded(
            continuity,
            expected,
            next_context,
            next_position,
            false,
            true,
        )
    }
    #[allow(
        clippy::too_many_arguments,
        reason = "same canonical compare commit has separate closed retained-source and existing summon-lifecycle callers"
    )]
    fn compare_commit_position_bounded(
        &mut self,
        continuity: &NamespaceContinuityGuard,
        expected: PositionSnapshot,
        next_context: PreProductionPositionContext,
        next_position: LocalPosition,
        allow_self_removal: bool,
        registered_source: bool,
    ) -> Result<PositionSnapshot, CarrierError> {
        let index = self.validate_ref(continuity, expected.actor_ref)?;
        if self
            .jail_cell(expected.actor_ref)
            .is_some_and(|jail| jail != next_position)
        {
            return Err(CarrierError::PositionSnapshotMismatch);
        }
        self.assert_slot_spell_unreserved(index)?;
        if self.house_exit_reserves(next_position, Some(expected.actor_ref)) {
            return Err(CarrierError::PositionSnapshotMismatch);
        }
        // W17: the physical arena boundary prevents carrying a Drome exemption into
        // ordinary combat. Administrative return remains inside its original hall cell.
        if let Slot::Occupied { spell_combat, .. } = &self.slots[index]
            && let Some(origin) = spell_combat
                .tibiadrome_origin
                .filter(|_| spell_combat.tibiadrome)
            && (next_position.floor != origin.floor
                || next_position.x.abs_diff(origin.x) > 6
                || next_position.y.abs_diff(origin.y) > 6)
        {
            return Err(CarrierError::PositionSnapshotMismatch);
        }

        if !registered_source
            && matches!(
                &self.slots[index],
                Slot::CreatureOccupied {
                    generation,
                    health: 0,
                    ..
                } if *generation == expected.actor_ref.actor_local_generation.0
            )
        {
            return Err(CarrierError::CreatureNotActionable);
        }
        self.validate_position_context(next_context)?;
        if next_context != expected.version.context {
            return Err(CarrierError::PositionContextMismatch);
        }
        let (generation, current) = match &self.slots[index] {
            Slot::Occupied {
                generation,
                committed: true,
                position: Some(current),
                ..
            }
            | Slot::CreatureOccupied {
                generation,
                position: Some(current),
                ..
            } => (*generation, *current),
            _ => return Err(CarrierError::PositionSnapshotMismatch),
        };
        if generation != expected.actor_ref.actor_local_generation.0
            || current.actor_local_id != expected.actor_ref.actor_local_id
            || current.actor_local_generation != expected.actor_ref.actor_local_generation
            || current != expected.version
        {
            return Err(CarrierError::PositionSnapshotMismatch);
        }
        let separated_summons =
            self.summons_separated_by_move(continuity, expected.actor_ref, next_position)?;
        if !allow_self_removal
            && separated_summons
                .iter()
                .flatten()
                .any(|child| child.0 == expected.actor_ref)
        {
            return Err(CarrierError::MovementCreatureUnavailable);
        }
        // Restore every store administrative removal touches, including attacker ownership
        // (removal no longer writes the spawn cells, so they need no snapshot).
        let summon_rollback = if separated_summons.iter().any(Option::is_some) {
            Some((
                self.slots.clone(),
                self.free_head,
                self.occupied.clone(),
                self.native_summons.clone(),
                self.native_summon_deaths,
                self.native_summon_death_cursor,
                self.attackers.clone(),
            ))
        } else {
            None
        };
        let revision = current
            .revision
            .checked_add(1)
            .ok_or(CarrierError::PositionRevisionExhausted)?;
        let version = VersionedPosition {
            actor_local_id: expected.actor_ref.actor_local_id,
            actor_local_generation: expected.actor_ref.actor_local_generation,
            context: next_context,
            position: next_position,
            revision,
            last_translation_revision: if next_position != current.position {
                revision
            } else {
                current.last_translation_revision
            },
            facing: match (
                next_position.floor == current.position.floor,
                next_position.x.checked_sub(current.position.x),
                next_position.y.checked_sub(current.position.y),
            ) {
                (true, Some(1), Some(0)) => Some(MovementFacing::East),
                (true, Some(-1), Some(0)) => Some(MovementFacing::West),
                (true, Some(0), Some(1)) => Some(MovementFacing::South),
                (true, Some(0), Some(-1)) => Some(MovementFacing::North),
                _ => current.facing,
            },
        };
        let movement = (next_position != current.position).then(|| {
            native_translation_events::CommittedMovementOccurrence::from_commit(
                expected,
                version,
                self.movement_observed_us,
            )
        });
        if movement.is_some()
            && !self
                .movement_latest
                .iter()
                .any(|event| event.mover().0.actor_local_id == expected.actor_ref.actor_local_id)
        {
            self.movement_latest
                .try_reserve(1)
                .map_err(|_| CarrierError::CapacityExceeded)?;
        }
        let translation_events =
            self.stage_rotten_translation(continuity, expected, version, movement)?;
        let tile_entry = (next_position != current.position)
            .then(|| self.next_tile_entry_order())
            .transpose()?;
        match &mut self.slots[index] {
            Slot::Occupied { position, .. } | Slot::CreatureOccupied { position, .. } => {
                *position = Some(version)
            }
            _ => unreachable!("validated occupied slot"),
        }
        if let Err(error) = self.remove_separated_summons(continuity, separated_summons) {
            if let Some((slots, free, occupied, links, deaths, cursor, attackers)) = summon_rollback
            {
                self.slots = slots;
                self.free_head = free;
                self.occupied = occupied;
                self.native_summons = links;
                self.native_summon_deaths = deaths;
                self.native_summon_death_cursor = cursor;
                self.attackers = attackers;
            }
            return Err(error);
        }
        // Separation can retire the moving summon itself. It has no destination
        // tile membership after removal; preserve the typed removal outcome.
        // Namespace validation alone does not prove an occupied generation.
        if let Some(order) = tile_entry
            && self.read_position(continuity, expected.actor_ref).is_ok()
        {
            self.install_tile_entry_order(index, order);
        }
        if let Some(movement) = movement {
            if let Some(existing) = self
                .movement_latest
                .iter_mut()
                .find(|event| event.mover().0.actor_local_id == expected.actor_ref.actor_local_id)
            {
                *existing = movement;
            } else {
                self.movement_latest.push(movement);
            }
        }
        self.native_move_events.extend(translation_events);
        Ok(PositionSnapshot {
            actor_ref: expected.actor_ref,
            version,
        })
    }
}

impl ChannelRuntimeV1 {
    /// Native occupancy veto under the SAME owner turn. Conservatively include all positioned
    /// actors (even dead/uncontrolled or differently pinned); never infer emptiness from timers.
    pub fn current_cell_occupied_except(
        &self,
        cell: MovementLocalPosition,
        except: ExactActorRef,
    ) -> bool {
        let Ok(excluded) = self.carrier.current_slot_index(&self.continuity, except.0) else {
            return true;
        };
        if matches!(&self.carrier.slots[excluded], Slot::Occupied { lifecycle, .. } if lifecycle.staff_ghost)
        {
            return false;
        }
        if self
            .position_occupied_by_other(except, cell)
            .unwrap_or(true)
        {
            return true;
        }
        let place = LocalPosition {
            x: cell.x,
            y: cell.y,
            floor: cell.floor,
        };
        let context = self.pinned_position_context();
        self.carrier
            .slots
            .slots_at(context, place)
            .any(|(i, slot)| {
                if i == excluded
                    || matches!(slot, Slot::Occupied { lifecycle, .. } if lifecycle.staff_ghost)
                {
                    return false;
                }
                let position = match slot {
                    Slot::Occupied {
                        position: Some(p), ..
                    }
                    | Slot::CreatureOccupied {
                        position: Some(p), ..
                    } => p.position,
                    _ => return false,
                };
                position.x == cell.x && position.y == cell.y && position.floor == cell.floor
            })
    }
}
