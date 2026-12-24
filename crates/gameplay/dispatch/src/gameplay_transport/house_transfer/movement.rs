//! Native STEP while the existing actor is in named House custody.
//! Current session, equipment and floor items are read under their original
//! owners; movement never constructs a Channel actor or substitutes its fence.
use super::*;
use crate::content::{CollisionClass, LogicalCell, NativeEntryMovementCells};
use crate::durability::house_interior::{HouseDoorAccess, HouseStepReadRequest, HouseStepSnapshot};
use crate::foundation::{
    ChannelRuntimeV1, ExactActorRef, GameSessionId, GameSessionState, MovementFacing,
    MovementLocalPosition,
};
use crate::gameplay_transport::AdmissionRetryBudget;
use crate::gameplay_transport::actor_spell::ChannelSpellStates;
use crate::gameplay_transport::connection::{AdmissionRefusal, StepOutcome};
use crate::gameplay_transport::paced_movement::{movement_failure, unmoved_step_at_deadline};
use crate::gameplay_transport::world_spatial::{StepDirection, StepDisposition};
use crate::map::floor::CellBlocker;
use crate::movement::speed::{EngineeringGroundSpeed, QualifiedCellGroundSpeed};
use crate::movement::{CardinalStep, MovementError};
use oteryn_gameplay_entities::carrier::house_custody::HouseMovementSnapshot;
use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

#[cfg(test)]
tokio::task_local! {
    pub(in crate::gameplay_transport) static HOUSE_STEP_BUSY:
        std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
}

type Reply = (StepOutcome, Option<Duration>);
type ItemCells = BTreeMap<LogicalCell, Option<FloorItems>>;

#[derive(Default)]
struct FloorItems {
    blocked: bool,
    height: u16,
}

#[cfg(test)]
tokio::task_local! {
    pub(in crate::gameplay_transport) static HOUSE_STEP_PREPARED_LANE:
        std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn plan_house_podium_approach(
        &self,
        admitted: AdmittedSession,
        item: [u8; 16],
    ) -> crate::gameplay_transport::house_podium::Approach {
        use crate::gameplay_transport::house_podium::Approach;
        self.read_house_podium_route(admitted, item)
            .await
            .unwrap_or(Approach::Unavailable)
    }

    async fn read_house_podium_route(
        &self,
        admitted: AdmittedSession,
        item: [u8; 16],
    ) -> Option<crate::gameplay_transport::house_podium::Approach> {
        use crate::gameplay_transport::house_podium::Approach;
        use crate::movement::path_search::{
            CHASE_SEARCH_DISTANCE, chebyshev, measured_creature_route, route_next_to,
        };

        let actor = admitted.runtime_actor?;
        let fence = admitted.item_fence?;
        let session = admitted.game_session_id;
        let state = self
            .runtime
            .lock()
            .await
            .house_actor_state(actor, session)
            .ok()?;
        if state.scope != fence.runtime_scope
            || state.generation != fence.scope_ownership_generation
        {
            return None;
        }
        let house = HouseId::new(self.world_id, &state.house)?;
        let Some(bytes) = self
            .root
            .house_podium_target(self.holder, fence, house.clone(), item)
            .await
            .ok()?
        else {
            // A current read with no matching item still has the existing empty projection.
            return Some(Approach::Ready);
        };
        let coord = |i| Some(i32::from_be_bytes(bytes.get(i..i + 4)?.try_into().ok()?));
        let target = MovementLocalPosition {
            x: coord(0)?,
            y: coord(4)?,
            floor: i16::try_from(coord(8)?).ok()?,
        };
        let start = movement(state.position);
        if start.floor != target.floor {
            return Some(Approach::NoPath);
        }
        if chebyshev(start, target) <= 1 {
            return Some(Approach::Ready);
        }

        let request = HouseStepReadRequest {
            fence,
            origin_channel: *self.channel_id.as_bytes(),
            house,
            bundle: self.bundle_map().map(|map| map.overlay.base().digest()),
            content_digest: self
                .runtime
                .lock()
                .await
                .content_pin()
                .server_artifact_digest(),
        };
        let diagonal = admitted
            .continuity
            .selected_capabilities
            .contains(oteryn_protocol_oteryn::world_spatial::CAPABILITY_DIAGONAL_MOVEMENT_V1);
        let retry = AdmissionRetryBudget::for_command(self.root);
        let mut context = (self, state, Approach::Unavailable, false);
        loop {
            context.3 = false;
            let result = self
                .root
                .with_house_step_read(
                    self.character,
                    self.holder,
                    request.clone(),
                    &mut context,
                    move |read, (owner, state, route, busy)| {
                        let (Ok(runtime), Ok(doors)) =
                            (owner.runtime.try_lock(), owner.door.try_lock())
                        else {
                            *busy = true;
                            return false;
                        };
                        if !runtime
                            .house_actor_state(actor, session)
                            .is_ok_and(|current| current == *state)
                        {
                            return false;
                        }
                        let Some(items) = owner
                            .active_generation
                            .and_then(crate::content::ActiveGeneration::native_gameplay)
                            .and_then(|content| item_cells(&read.interior.items, content))
                        else {
                            return false;
                        };
                        let cells = owner.movement_cells();
                        let blocker = HouseBlocker {
                            door_access: &read.door_access,
                            cells,
                            bundle: owner.bundle_map(),
                            house: &state.house,
                            items: &items,
                            doors: doors.blocking_cells(),
                            released_solids: &read.released_solids,
                        };
                        let tile_cost = |at| {
                            let tile = cell(at);
                            (!blocker.blocks(tile)
                                && (cells.index().lookup(cells.scope(), tile)
                                    == Ok(CollisionClass::Walkable)
                                    || blocker.permits_house_door(tile)
                                    || blocker.releases_static_blocker(tile))
                                && !runtime
                                    .house_cell_occupied_except(
                                        actor,
                                        session,
                                        LocalPosition {
                                            x: at.x,
                                            y: at.y,
                                            floor: at.floor,
                                        },
                                    )
                                    .unwrap_or(true))
                            .then_some(0)
                        };
                        let path = if diagonal {
                            route_next_to(start, target, CHASE_SEARCH_DISTANCE, tile_cost)
                        } else {
                            measured_creature_route(start, target, false, tile_cost).0
                        };
                        *route = path.map_or(Approach::NoPath, |steps| {
                            Approach::Walk(steps.into_iter().map(step_direction).collect())
                        });
                        false
                    },
                )
                .await;
            if !context.3
                && !result
                    .as_ref()
                    .is_err_and(|error| error.is_holder_unavailable())
            {
                return result.ok().map(|()| context.2);
            }
            if !retry
                .retries_unavailable(AdmissionRefusal::Unavailable)
                .await
            {
                if let Err(error) = &result
                    && let Some(busy) = error.holder_busy()
                {
                    crate::gameplay_transport::park_command(busy);
                }
                return None;
            }
        }
    }

    pub(in crate::gameplay_transport) async fn house_paced_step(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        direction: StepDirection,
    ) -> Reply {
        let prepare = Box::pin(async {
            // An uncertain native food commit must settle before movement reads its
            // SPEED predecessor. The resolver takes and releases this same lane.
            if !crate::gameplay_transport::hireling::resolve_pending_lamp(self, actor, session)
                .await
                || !crate::gameplay_transport::item_use::gourmet::resolve(self, actor, session)
                    .await
            {
                return Err("pending_use");
            }
            if !self.ensure_source_map_initialized().await {
                return Err("source_map");
            }
            let current = FreshAdmissionStore::from_root(self.root.clone())
                .current_session_at(session)
                .await;
            let (current, _) = crate::gameplay_transport::flag_lane_checkout(
                crate::gameplay_transport::CheckoutResult::classify(current).checkout_outcome(),
            )
            .ok_or("session")?;
            if current.session_state() != GameSessionState::Active {
                return Err("session");
            }
            let fence = crate::gameplay_transport::item_fence_of(current).ok_or("session")?;
            let _lane = crate::gameplay_transport::flag_lane_checkout(
                self.try_spell_lane_permit().await.checkout_outcome(),
            )
            .ok_or("lane")?;
            #[cfg(test)]
            if let Ok(barrier) = HOUSE_STEP_PREPARED_LANE.try_with(std::sync::Arc::clone) {
                barrier.0.notify_one();
                barrier.1.notified().await;
            }
            let (runtime, states) = self.runtime_with_spell_states().await;
            let expected = runtime
                .read_house_movement(actor, session)
                .map_err(|_| "actor")?;
            let state = expected.state();
            if state.scope != fence.runtime_scope
                || state.generation != fence.scope_ownership_generation
                || state.lease.character_id().as_bytes() != fence.character_id.as_bytes()
                || state.lease.generation() != fence.character_lease_generation
                || !states.current_cooldown_transport(
                    actor,
                    session,
                    fence.connection_generation.get(),
                )
                || states.is_dead(actor)
                || states.has_pending_spell_commit(actor, session)
                || self.movement_cells().scope().world_id != self.world_id
                || self.movement_cells().scope().generation_digest
                    != runtime.content_pin().server_artifact_digest()
                || crate::gameplay_transport::item_ref_admission::pinned_index(
                    &runtime,
                    self.active_generation,
                )
                .is_none()
            {
                return Err("state");
            }
            let house = HouseId::new(self.world_id, &state.house).ok_or("house")?;
            let request = HouseStepReadRequest {
                fence,
                origin_channel: *self.channel_id.as_bytes(),
                house,
                content_digest: runtime.content_pin().server_artifact_digest(),
                bundle: self.bundle_map().map(|map| map.overlay.base().digest()),
            };
            Ok((request, expected, fence))
        });
        let limit = crate::durability::holder_deadline();
        let prepared = match limit {
            Some(limit) => match tokio::time::timeout_at(limit, prepare).await {
                Ok(prepared) => prepared,
                Err(_) => return unmoved_step_at_deadline(),
            },
            None => prepare.await,
        };
        let (request, expected, fence) = match prepared {
            Ok(prepared) => prepared,
            Err(stage) => {
                // A busy holder has already parked this step; it is repeated, not refused.
                if !crate::gameplay_transport::pending_holder_busy() {
                    crate::gameplay_transport::operator_event(&format!(
                        "event=step_rejected_house_prepare stage={stage}"
                    ));
                }
                return (StepOutcome::rejected(), None);
            }
        };
        let retry = AdmissionRetryBudget::for_command(self.root);
        let mut context = (self, expected, (StepOutcome::rejected(), None), false);
        loop {
            // Only a pass that moved nothing comes back here.
            if limit.is_some_and(|limit| tokio::time::Instant::now() >= limit) {
                return unmoved_step_at_deadline();
            }
            context.3 = false;
            let result = self
                .root
                .try_house_step_read(
                    self.character,
                    self.holder,
                    request.clone(),
                    &mut context,
                    move |read, (owner, expected, outcome, busy)| {
                        let Some(_lane) = owner.spell_lane.try_acquire() else {
                            *busy = true;
                            return false;
                        };
                        let (Ok(mut runtime), Ok(mut states), Ok(doors)) = (
                            owner.runtime.try_lock(),
                            owner.states.spell_states.try_lock(),
                            owner.door.try_lock(),
                        ) else {
                            *busy = true;
                            return false;
                        };
                        let mut turn = Turn {
                            owner,
                            runtime: &mut runtime,
                            states: &mut states,
                            actor,
                            session,
                            fence,
                            expected: expected.clone(),
                            direction,
                            doors: doors.blocking_cells(),
                            outcome: (StepOutcome::rejected(), None),
                        };
                        if limit.is_some_and(|limit| tokio::time::Instant::now() >= limit) {
                            *busy = true;
                            return false;
                        }
                        let moved = turn.apply(read);
                        *outcome = turn.outcome;
                        if moved {
                            owner.states.chat.close_out_of_range(&runtime, session);
                            owner
                                .states
                                .server_modals
                                .release_unreachable_beds(&runtime, fence.runtime_scope);
                        }
                        moved
                    },
                )
                .await;
            #[cfg(test)]
            let _ = HOUSE_STEP_BUSY.try_with(|signals| {
                if matches!(result, Ok(false)) {
                    signals.0.notify_one();
                } else if context.3 {
                    signals.1.notify_one();
                }
            });
            if context.3 || matches!(result, Ok(false)) {
                // This pass returned its holder. Back off without joining the
                // holder queue so a Channel command can use the next turn.
                let delay = crate::gameplay_transport::HOLDER_RETRY_FLOOR;
                if tokio::time::Instant::now() + delay >= retry.deadline {
                    return unmoved_step_at_deadline();
                }
                tokio::time::sleep(delay).await;
            } else if !result
                .as_ref()
                .is_err_and(|error| error.is_holder_unavailable())
                || !retry
                    .retries_unavailable(AdmissionRefusal::Unavailable)
                    .await
            {
                if let Err(error) = &result {
                    if let Some(busy) = error.holder_busy() {
                        crate::gameplay_transport::park_command(busy);
                    } else if context.2.0.disposition == StepDisposition::Rejected {
                        crate::gameplay_transport::operator_event("event=step_rejected_house_read");
                    }
                }
                return context.2;
            }
        }
    }
}

struct Turn<'turn, 'root, 'authority, 'scope> {
    owner: &'turn ComposedFreshAdmission<'root, 'authority, 'scope>,
    runtime: &'turn mut ChannelRuntimeV1,
    states: &'turn mut ChannelSpellStates,
    actor: ExactActorRef,
    session: GameSessionId,
    fence: crate::durability::item_transfer::CurrentCharacterItemFence,
    expected: HouseMovementSnapshot,
    direction: StepDirection,
    doors: &'turn BTreeSet<LogicalCell>,
    outcome: Reply,
}

impl Turn<'_, '_, '_, '_> {
    fn apply(&mut self, read: HouseStepSnapshot) -> bool {
        match self.commit(read) {
            Ok((position, duration)) => {
                self.outcome = (
                    StepOutcome {
                        disposition: StepDisposition::Moved,
                        moved_to: Some(ComposedFreshAdmission::observation(self.runtime, position)),
                    },
                    Some(duration),
                )
            }
            Err(error) => self.outcome = movement_failure(error),
        }
        self.outcome.0.disposition == StepDisposition::Moved
    }

    fn commit(
        &mut self,
        read: HouseStepSnapshot,
    ) -> Result<(MovementLocalPosition, Duration), MovementError> {
        let failure = MovementError::NotQualified;
        let now = self.owner.owner_now();
        let content = self
            .owner
            .active_generation
            .and_then(crate::content::ActiveGeneration::native_gameplay)
            .ok_or(failure)?;
        let current = self
            .runtime
            .read_house_movement(self.actor, self.session)
            .map_err(MovementError::Actor)?;
        if current != self.expected
            || !self.states.current_cooldown_transport(
                self.actor,
                self.session,
                self.fence.connection_generation.get(),
            )
            || read.interior.house.house_key() != current.state().house.as_str()
            || read.interior.ownership_generation != current.state().generation.get()
            || read.equipment.character != *self.fence.character_id.as_bytes()
            || read.equipment.content_digest != self.runtime.content_pin().server_artifact_digest()
            || content.source_digest() != read.equipment.content_digest
            || self
                .states
                .has_pending_spell_commit(self.actor, self.session)
        {
            return Err(MovementError::NotQualified);
        }
        let items = item_cells(&read.interior.items, content).ok_or(MovementError::NotQualified)?;
        // This is the native bounded projection read under the same property
        // lock as placement/return. A delayed transport refresh cannot let a
        // step enter a Hireling cell that is already durably occupied.
        let projections = read
            .hirelings
            .into_iter()
            .map(|hireling| {
                if hireling.house.as_deref() != Some(current.state().house.as_str())
                    || hireling.world != *self.fence.runtime_scope.world_id().as_bytes()
                {
                    return None;
                }
                let (x, y, floor) = hireling.position?;
                Some(crate::foundation::HirelingProjection {
                    key: hireling.npc_key(),
                    name: hireling.name,
                    placement: crate::foundation::NpcPlacement {
                        x,
                        y,
                        floor,
                        direction: MovementFacing::South,
                    },
                    look_type: hireling.look_type,
                    colors: hireling.colors,
                })
            })
            .collect::<Option<Vec<_>>>()
            .ok_or(MovementError::NotQualified)?;
        self.runtime
            .reconcile_house_hirelings(self.actor, self.session, &projections)
            .map_err(|_| MovementError::NotQualified)?;
        let origin = movement(current.state().position);
        let (direction, facing) = cardinal(self.direction);
        let cells = self.owner.movement_cells();
        let blocker = HouseBlocker {
            door_access: &read.door_access,
            cells,
            bundle: self.owner.bundle_map(),
            house: &current.state().house,
            items: &items,
            doors: self.doors,
            released_solids: &read.released_solids,
        };
        let pvp = crate::gameplay_transport::pvp_live::PvpBlocker {
            inner: &blocker,
            cells,
            blocked: crate::gameplay_transport::pvp_live::pz_blocked(
                self.states,
                self.actor,
                self.session,
                now,
            ),
        };
        let (destination, stairhop) = resolve_destination(cells, origin, direction, &pvp, &items)?;
        if pvp.blocks(cell(destination)) {
            return Err(MovementError::Blocked);
        }
        // As in the existing movement owner, creature occupancy is checked on
        // the resolved landing, after static floor/teleport destination queries.
        if self
            .runtime
            .house_cell_occupied_except(
                self.actor,
                self.session,
                LocalPosition {
                    x: destination.x,
                    y: destination.y,
                    floor: destination.floor,
                },
            )
            .map_err(MovementError::Actor)?
        {
            return Err(MovementError::Blocked);
        }
        let equipment =
            crate::gameplay_transport::equipment_move::equipment_effects_owner::speed_term_with_imbuements(
                &read.equipment,
                content,
                &read.imbuements,
                self.owner.imbuement_availability(Some(self.session)),
            )
            .ok_or(MovementError::NotQualified)?;
        let delta = self
            .runtime
            .house_actor_conditions_at(self.actor, self.session, now.get())
            .map_err(|_| MovementError::NotQualified)?
            .speed_delta_at(now.get());
        let state = self
            .states
            .house_state_mut(self.runtime, self.actor, self.session, self.fence)
            .ok_or(MovementError::NotQualified)?;
        if !state.owned_conditions().accepts_time(now.get()) {
            return Err(MovementError::NotQualified);
        }
        let speed = crate::spell::actor_conditions::movement_speed_with_worn_equipment(
            state,
            now.get(),
            delta,
            equipment.current()
                + i64::from(
                    self.runtime
                        .house_actor_motion(self.actor, self.session)
                        .map_or(0, |motion| motion.3),
                ),
        );
        let duration = house_step_duration(cells, destination, speed, direction)
            .ok_or(MovementError::NotQualified)?;
        let cooldowns = if stairhop {
            use oteryn_gameplay_spell_rules::cast::{STAIRHOP_COOLDOWN_KEY, STAIRHOP_MICROS};
            let until = now
                .get()
                .checked_add(STAIRHOP_MICROS)
                .ok_or(MovementError::NotQualified)?;
            let mut next = state.cooldowns.clone();
            next.groups.insert(
                STAIRHOP_COOLDOWN_KEY.into(),
                oteryn_simulation_determinism::SemanticTimeMicros::from_micros(until),
            );
            Some(next)
        } else {
            None
        };
        let moved = self
            .runtime
            .compare_move_house(
                &current,
                LocalPosition {
                    x: destination.x,
                    y: destination.y,
                    floor: destination.floor,
                },
                facing,
            )
            .map_err(MovementError::Actor)?;
        // The resolver flags both a floor change and a successful bundle teleport.
        // Keep STEP pacing, but leave the new translation revision without a walk.
        if !stairhop {
            self.runtime
                .record_house_walk(self.actor, self.session, &moved, duration);
        }
        if let Some(cooldowns) = cooldowns {
            state.cooldowns = cooldowns;
        }
        Ok((destination, duration))
    }
}

fn movement(position: LocalPosition) -> MovementLocalPosition {
    MovementLocalPosition {
        x: position.x,
        y: position.y,
        floor: position.floor,
    }
}
fn cell(position: MovementLocalPosition) -> LogicalCell {
    LogicalCell {
        x: position.x,
        y: position.y,
        z: i32::from(position.floor),
    }
}
fn cardinal(direction: StepDirection) -> (CardinalStep, MovementFacing) {
    match direction {
        StepDirection::North => (CardinalStep::North, MovementFacing::North),
        StepDirection::East => (CardinalStep::East, MovementFacing::East),
        StepDirection::South => (CardinalStep::South, MovementFacing::South),
        StepDirection::West => (CardinalStep::West, MovementFacing::West),
        StepDirection::NorthEast => (CardinalStep::NorthEast, MovementFacing::East),
        StepDirection::SouthEast => (CardinalStep::SouthEast, MovementFacing::East),
        StepDirection::SouthWest => (CardinalStep::SouthWest, MovementFacing::West),
        StepDirection::NorthWest => (CardinalStep::NorthWest, MovementFacing::West),
    }
}

fn step_direction(step: CardinalStep) -> StepDirection {
    match step {
        CardinalStep::North => StepDirection::North,
        CardinalStep::East => StepDirection::East,
        CardinalStep::South => StepDirection::South,
        CardinalStep::West => StepDirection::West,
        CardinalStep::NorthEast => StepDirection::NorthEast,
        CardinalStep::SouthEast => StepDirection::SouthEast,
        CardinalStep::SouthWest => StepDirection::SouthWest,
        CardinalStep::NorthWest => StepDirection::NorthWest,
    }
}

fn item_cells(
    items: &[crate::durability::house_interior::HouseInteriorLoadedItem],
    content: &crate::content::native_gameplay::NativeGameplayState,
) -> Option<ItemCells> {
    let mut cells = ItemCells::new();
    for item in items {
        if item.definition.family != "Item" || item.spatial_position.len() != 12 {
            return None;
        }
        let part = |index| {
            Some(i32::from_be_bytes(
                item.spatial_position
                    .get(index..index + 4)?
                    .try_into()
                    .ok()?,
            ))
        };
        let position = LogicalCell {
            x: part(0)?,
            y: part(4)?,
            z: part(8)?,
        };
        let current = cells
            .entry(position)
            .or_insert_with(|| Some(FloorItems::default()));
        // Collision facts may be incomplete for placeable items such as podiums.
        // A known location still lets us fence that cell during unrelated steps.
        *current = current.take().and_then(|mut stack| {
            let policy = content.item_policy(
                &item.definition.production_key,
                &item.definition.revision_ref,
            )?;
            if policy.source_digest() != content.source_digest() {
                return None;
            }
            let attributes = &policy.record().attributes;
            stack.blocked |= attributes.blocks_movement?;
            stack.height = stack
                .height
                .checked_add(u16::from(attributes.has_height?))?;
            Some(stack)
        });
    }
    Some(cells)
}

fn resolve_destination(
    cells: &NativeEntryMovementCells,
    origin: MovementLocalPosition,
    direction: CardinalStep,
    blocked: &dyn CellBlocker,
    items: &ItemCells,
) -> Result<(MovementLocalPosition, bool), MovementError> {
    if crate::map::floor::table_of(cells).is_some() {
        return crate::map::floor::resolve_house_step(cells, origin, direction, false, blocked);
    }
    if crate::movement::source_floor_change::is_source_profile(cells) {
        let destination = crate::movement::source_floor_change::resolve_house_step(
            cells,
            origin,
            direction,
            |at| {
                let height = match items.get(&cell(at)) {
                    Some(stack) => stack.as_ref()?.height,
                    None => 0,
                };
                Some((blocked.blocks(cell(at)), height))
            },
        )?;
        return Ok((destination, destination.floor != origin.floor));
    }
    let (dx, dy) = direction.delta();
    let destination = MovementLocalPosition {
        x: origin
            .x
            .checked_add(dx)
            .ok_or(MovementError::CoordinateOverflow)?,
        y: origin
            .y
            .checked_add(dy)
            .ok_or(MovementError::CoordinateOverflow)?,
        floor: origin.floor,
    };
    if blocked.blocks(cell(destination))
        || cells.index().lookup(cells.scope(), cell(destination)) != Ok(CollisionClass::Walkable)
    {
        return Err(MovementError::Blocked);
    }
    Ok((destination, false))
}

struct HouseBlocker<'a> {
    door_access: &'a HouseDoorAccess,
    cells: &'a NativeEntryMovementCells,
    bundle: Option<&'a crate::map::boot::BundleMap>,
    house: &'a str,
    items: &'a ItemCells,
    doors: &'a BTreeSet<LogicalCell>,
    released_solids: &'a [u64],
}
impl HouseBlocker<'_> {
    fn bundle_door(&self, cell: LogicalCell) -> Option<(crate::map::overlay::TilePos, u32)> {
        let facts = &self.bundle?.facts;
        let tile = crate::map::overlay::TilePos {
            x: u16::try_from(cell.x).ok()?,
            y: u16::try_from(cell.y).ok()?,
            floor: i8::try_from(cell.z).ok()?.checked_neg()?,
        };
        let house = crate::gameplay_transport::house_query::source_house_id(self.house)?;
        facts.house_door(tile, house)?;
        Some((tile, house))
    }

    fn door_allowed(&self, cell: LogicalCell) -> Option<bool> {
        if self.bundle.is_some() {
            let (tile, house) = self.bundle_door(cell)?;
            return Some(
                self.door_access.permits(tile.x, tile.y, tile.floor)
                    || self.bundle?.facts.house_door_is_authored_open(tile, house),
            );
        }
        let placement = self
            .cells
            .house_tiles()
            .house_at(self.cells.scope(), cell)
            .ok()??;
        if placement.house().key != self.house || placement.door_at(cell).is_none() {
            return None;
        }
        Some(self.door_access.permits(
            u16::try_from(cell.x).ok()?,
            u16::try_from(cell.y).ok()?,
            i8::try_from(cell.z).ok()?,
        ))
    }
}

impl CellBlocker for HouseBlocker<'_> {
    fn permits_house_door(&self, cell: LogicalCell) -> bool {
        let Some((tile, house)) = self.bundle_door(cell) else {
            return false;
        };
        self.door_access.permits(tile.x, tile.y, tile.floor)
            && self.bundle.is_some_and(|map| {
                map.facts
                    .house_threshold_walkable(map.overlay.base(), tile, house)
            })
    }

    fn blocks(&self, cell: LogicalCell) -> bool {
        self.blocks_with_entry_threshold(cell, false)
    }

    fn releases_static_blocker(&self, cell: LogicalCell) -> bool {
        if self.released_solids.is_empty()
            || !is_house_cell(self.cells, self.bundle, self.house, cell)
        {
            return false;
        }
        let (Ok(x), Ok(y), Some(floor)) = (
            u16::try_from(cell.x),
            u16::try_from(cell.y),
            i8::try_from(cell.z).ok().and_then(i8::checked_neg),
        ) else {
            return false;
        };
        self.bundle.is_some_and(|bundle| {
            bundle.facts.house_replacements_walkable(
                bundle.overlay.base(),
                crate::map::overlay::TilePos { x, y, floor },
                self.released_solids,
            )
        })
    }
}

impl HouseBlocker<'_> {
    fn blocks_with_entry_threshold(&self, cell: LogicalCell, retain_entry_threshold: bool) -> bool {
        if i16::try_from(cell.z).is_err() {
            return true;
        }
        // A genuinely absent source cell must remain absent to the native
        // floor resolver (which may retain the entered tile). House membership
        // fences existing tiles; it never manufactures a solid tile in air.
        let outside = match self.cells.index().lookup(self.cells.scope(), cell) {
            Ok(_) => !is_house_cell(self.cells, self.bundle, self.house, cell),
            Err(crate::content::static_cell_engine::StaticCellEngineError::Absent) => false,
            Err(_) => true,
        };
        let allowed = self.door_allowed(cell);
        let door = !retain_entry_threshold
            && (allowed == Some(false)
                || (allowed.is_none()
                    && self.bundle.map_or_else(
                        || self.doors.contains(&cell),
                        |bundle| crate::map::floor::BundleDoors(&bundle.facts).blocks(cell),
                    )));
        outside
            || door
            || self
                .items
                .get(&cell)
                .is_some_and(|stack| stack.as_ref().is_none_or(|stack| stack.blocked))
    }
}

fn is_house_cell(
    cells: &NativeEntryMovementCells,
    bundle: Option<&crate::map::boot::BundleMap>,
    house: &str,
    cell: LogicalCell,
) -> bool {
    if let Some(bundle) = bundle {
        let (Ok(x), Ok(y), Ok(floor)) = (
            u16::try_from(cell.x),
            u16::try_from(cell.y),
            i8::try_from(cell.z),
        ) else {
            return false;
        };
        let Some(floor) = floor.checked_neg() else {
            return false;
        };
        let tile = crate::map::overlay::TilePos { x, y, floor };
        return crate::gameplay_transport::house_query::source_house_id(house)
            .is_some_and(|source| bundle.facts.house_id(tile) == Some(source));
    }
    cells
        .house_tiles()
        .house_at(cells.scope(), cell)
        .is_ok_and(|placement| placement.is_some_and(|placement| placement.house().key == house))
}

/// Current House resume placement, including reconnectable residents. The caller
/// invokes this outside its own lane/runtime locks before restoring control.
impl ComposedFreshAdmission<'_, '_, '_> {
    #[cfg(test)]
    pub(in crate::gameplay_transport) async fn validate_house_resume(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> bool {
        matches!(self.read_house_resume(actor, session).await, Ok(true))
    }

    pub(in crate::gameplay_transport) async fn read_house_resume(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Result<bool, crate::durability::DurabilityError> {
        if !self.ensure_source_map_initialized().await {
            // Source readiness can change while the shared holder is busy.
            return Err(crate::durability::DurabilityError::RootNotReady);
        }
        let (current, _) = FreshAdmissionStore::from_root(self.root.clone())
            .current_session_at(session)
            .await?;
        if !matches!(
            current.session_state(),
            GameSessionState::Active | GameSessionState::Reconnectable
        ) {
            return Ok(false);
        }
        let Some(fence) = crate::gameplay_transport::item_fence_of(current) else {
            return Ok(false);
        };
        let lane = self
            .optional_spell_lane_permit()
            .await
            .ok_or(crate::durability::DurabilityError::Unavailable)?;
        let (runtime, states) = self.runtime_with_spell_states().await;
        let Ok(expected) = runtime.read_house_movement(actor, session) else {
            return Ok(false);
        };
        let state = expected.state();
        let generation = states.cooldown_transport_generation(actor, session);
        if state.scope != fence.runtime_scope
            || state.generation != fence.scope_ownership_generation
            || state.lease.character_id().as_bytes() != fence.character_id.as_bytes()
            || state.lease.generation() != fence.character_lease_generation
        {
            return Ok(false);
        }
        let Some(house) = HouseId::new(self.world_id, &state.house) else {
            return Ok(false);
        };
        let record = self
            .placed_record(&runtime, movement(state.position))
            .record;
        drop((states, runtime, lane));
        let request = HouseStepReadRequest {
            fence,
            origin_channel: *self.channel_id.as_bytes(),
            house,
            content_digest: record.server_artifact_digest,
            bundle: self.bundle_map().map(|map| map.overlay.base().digest()),
        };
        let mut context = (self, expected, record, None);
        let result = self
            .root
            .with_house_step_read(
                self.character,
                self.holder,
                request,
                &mut context,
                move |read, (owner, expected, record, valid)| {
                    let Some(_lane) = owner.spell_lane.try_acquire() else {
                        return false;
                    };
                    let (Ok(runtime), Ok(states), Ok(doors)) = (
                        owner.runtime.try_lock(),
                        owner.states.spell_states.try_lock(),
                        owner.door.try_lock(),
                    ) else {
                        #[cfg(test)]
                        let _ = HOUSE_RESUME_COLLISION_BUSY.try_with(|busy| busy.notify_one());
                        return false;
                    };
                    *valid = Some(
                        runtime
                            .read_house_movement(actor, session)
                            .is_ok_and(|held| held == *expected)
                            && states.cooldown_transport_generation(actor, session) == generation
                            && PlacementCheck {
                                owner,
                                runtime: &runtime,
                                candidate: expected.state(),
                                record,
                                doors: doors.blocking_cells(),
                                except: Some(actor),
                                retain_hireling_overlap: true,
                                allow_entry_threshold: true,
                            }
                            .validates(
                                &crate::durability::house_transfer::HouseAdmissionRead {
                                    interior: read.interior,
                                    hirelings: read.hirelings,
                                    door_access: read.door_access,
                                    released_solids: read.released_solids,
                                },
                            ),
                    );
                    false
                },
            )
            .await;
        match result {
            Err(crate::durability::DurabilityError::CommitRejected) => Ok(false),
            otherwise => otherwise.and(
                context
                    .3
                    .ok_or(crate::durability::DurabilityError::RootNotReady),
            ),
        }
    }
}

pub(super) struct PlacementCheck<'a, 'root, 'authority, 'scope> {
    pub owner: &'a ComposedFreshAdmission<'root, 'authority, 'scope>,
    pub runtime: &'a ChannelRuntimeV1,
    pub candidate: &'a oteryn_gameplay_entities::carrier::house_custody::HouseActorState,
    pub record: &'a LastPositionRecord,
    pub doors: &'a BTreeSet<LogicalCell>,
    pub except: Option<ExactActorRef>,
    pub retain_hireling_overlap: bool,
    pub allow_entry_threshold: bool,
}
impl PlacementCheck<'_, '_, '_, '_> {
    pub(super) fn validates(
        &self,
        read: &crate::durability::house_transfer::HouseAdmissionRead,
    ) -> bool {
        let Some(content) = self
            .owner
            .active_generation
            .and_then(crate::content::ActiveGeneration::native_gameplay)
        else {
            return false;
        };
        let pin = self.runtime.content_pin();
        if self.record.world_id != self.owner.world_id
            || self.record.coordinate_frame_digest != pin.frame_binding_digest()
            || self.record.server_artifact_digest != pin.server_artifact_digest()
            || self.record.map_revision_digest != self.runtime.map_revision_digest()
            || self.owner.movement_cells().scope().generation_digest != pin.server_artifact_digest()
            || content.source_digest() != pin.server_artifact_digest()
            || read.interior.house.house_key() != self.candidate.house
            || read.interior.house.runtime_scope().ok() != Some(self.candidate.scope)
            || read.interior.ownership_generation != self.candidate.generation.get()
        {
            return false;
        }
        let Some(items) = item_cells(&read.interior.items, content) else {
            return false;
        };
        let at = cell(movement(self.candidate.position));
        let cells = self.owner.movement_cells();
        let blocker = HouseBlocker {
            door_access: &read.door_access,
            cells,
            bundle: self.owner.bundle_map(),
            house: &self.candidate.house,
            items: &items,
            doors: self.doors,
            released_solids: &read.released_solids,
        };
        // ENTRY can place a resident on the closed threshold. The recorded
        // origin must still resolve to this exact door in the pinned content.
        let retain_entry_threshold = self.allow_entry_threshold
            && self
                .owner
                .house_door_destination(
                    &self.candidate.house,
                    movement(self.candidate.origin_position),
                )
                .map(|(position, _)| position)
                == Some(self.candidate.position);
        let walkable = match cells.index().lookup(cells.scope(), at) {
            Ok(CollisionClass::Walkable) => true,
            Ok(CollisionClass::Blocked) if blocker.releases_static_blocker(at) => true,
            Ok(CollisionClass::Blocked) if retain_entry_threshold => self
                .owner
                .bundle_map()
                .zip(super::super::house_query::source_house_id(
                    &self.candidate.house,
                ))
                .is_some_and(|(bundle, house)| {
                    let (Ok(x), Ok(y), Ok(floor)) = (
                        u16::try_from(at.x),
                        u16::try_from(at.y),
                        i8::try_from(-at.z),
                    ) else {
                        return false;
                    };
                    bundle.facts.house_threshold_walkable(
                        bundle.overlay.base(),
                        crate::map::overlay::TilePos { x, y, floor },
                        house,
                    )
                }),
            Ok(CollisionClass::Blocked) => blocker.permits_house_door(at),
            Err(_) => false,
        };
        if !walkable
            || blocker.blocks_with_entry_threshold(at, retain_entry_threshold)
            || !is_house_cell(cells, self.owner.bundle_map(), &self.candidate.house, at)
            || !self
                .runtime
                .house_placement_clear(self.candidate, self.except)
        {
            return false;
        }
        for hireling in &read.hirelings {
            if hireling.house.as_deref() != Some(self.candidate.house.as_str())
                || hireling.world != *self.owner.world_id.as_bytes()
            {
                return false;
            }
            let Some((x, y, floor)) = hireling.position else {
                return false;
            };
            if !self.retain_hireling_overlap
                && (i32::from(x), i32::from(y), -i16::from(floor))
                    == (at.x, at.y, self.candidate.position.floor)
            {
                return false;
            }
        }
        true
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    /// A saved House row names the content that wrote it. While its tile still exists and is
    /// still this House's, the place is kept under the current pin; `None` means the place is
    /// gone. The saved row itself stays the exact-row fence of the handoff.
    pub(super) fn repinned_house_record(
        &self,
        runtime: &ChannelRuntimeV1,
        house: &str,
        position: LocalPosition,
        saved: LastPositionRecord,
    ) -> Option<LastPositionRecord> {
        let cells = self.movement_cells();
        let at = cell(movement(position));
        if cells.index().lookup(cells.scope(), at).is_err()
            || !is_house_cell(cells, self.bundle_map(), house, at)
        {
            return None;
        }
        let pin = runtime.content_pin();
        Some(LastPositionRecord {
            coordinate_frame_digest: pin.frame_binding_digest(),
            map_revision_digest: runtime.map_revision_digest(),
            server_artifact_digest: pin.server_artifact_digest(),
            ..saved
        })
    }
}

fn house_step_duration(
    cells: &NativeEntryMovementCells,
    destination: MovementLocalPosition,
    speed: u16,
    direction: CardinalStep,
) -> Option<Duration> {
    use crate::content::{
        bundle_spell_tiles::tile_pos, native_cell_lookup::NativeMovementCollisionIndex,
    };
    use crate::map::boot::BundleCollisionIndexExt;

    if let NativeMovementCollisionIndex::Bundle(index) = cells.index() {
        let pos = tile_pos(cell(destination))?;
        return crate::gameplay_transport::actor_spell::actor_movement::bundle_duration_onto(
            index.map().house_ground_speed(pos),
            Some(speed),
            direction,
        )
        .ok();
    }
    if crate::movement::source_floor_change::is_source_profile(cells) {
        crate::movement::speed::player_directional_step_duration(
            &QualifiedCellGroundSpeed { cells },
            cell(destination),
            speed,
            direction,
        )
    } else {
        crate::movement::speed::player_directional_step_duration(
            &EngineeringGroundSpeed,
            cell(destination),
            speed,
            direction,
        )
    }
}

#[cfg(test)]
#[test]
fn review1_house_diagonal_pacing_applies_multiplier_once() -> Result<(), String> {
    let world = crate::foundation::WorldId::decode(&[
        1, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, 16,
    ])
    .map_err(|e| format!("{e:?}"))?;
    let room = crate::content::qualify_native_entry_room(world).map_err(|e| format!("{e:?}"))?;
    let cells = room.movement_cells();
    let destination = MovementLocalPosition {
        x: 1,
        y: 0,
        floor: 7,
    };
    let cardinal =
        house_step_duration(cells, destination, 220, CardinalStep::East).ok_or("cardinal")?;
    let diagonal =
        house_step_duration(cells, destination, 220, CardinalStep::NorthEast).ok_or("diagonal")?;
    assert_eq!(Some(diagonal), cardinal.checked_mul(3));
    Ok(())
}

#[cfg(test)]
#[test]
fn q_m01d_house_step_uses_the_published_ground_speed() -> Result<(), Box<dyn std::error::Error>> {
    use crate::content::native_cell_lookup::NativeMovementCollisionIndex;
    use crate::gameplay_transport::{
        item_view::SessionItemView,
        world_map::{MapUpdate, MapViewSource, SessionMapView},
        world_spatial::{ActorPosition, moved_step_wait_ms},
    };
    use crate::map::{
        boot::{self, BundleCollisionIndexExt},
        overlay::TilePos,
    };
    use oteryn_protocol_oteryn::world_map::decode_world_map_snapshot;
    let id = [1, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, 16];
    let world = crate::foundation::WorldId::decode(&id).map_err(|_| "world")?;
    let channel = crate::foundation::ChannelId::decode(&id).map_err(|_| "channel")?;
    let room = crate::content::qualify_native_entry_room(world).map_err(|_| "entry room")?;
    let (bytes, pins) = boot::tests::pacing_bundle();
    let start = TilePos {
        x: 32306,
        y: 32802,
        floor: -7,
    };
    let pins = boot::BootPins {
        start,
        ..boot::tests::floor_pins(pins)
    };
    let bundle = boot::boot(&bytes, &pins, world, channel, boot::tests::floor_items)?;
    let cells = bundle
        .movement_cells(room.movement_cells())
        .map_err(|_| "cells")?;
    let NativeMovementCollisionIndex::Bundle(index) = cells.index() else {
        return Err("bundle collision".into());
    };
    let map = index.map();
    let origin = MovementLocalPosition {
        x: i32::from(start.x),
        y: i32::from(start.y),
        floor: 7,
    };
    let direction = CardinalStep::East;
    let (onto, _) = resolve_destination(
        &cells,
        origin,
        direction,
        &BTreeSet::new(),
        &BTreeMap::new(),
    )
    .map_err(|_| "house destination")?;
    assert_eq!(onto.x, origin.x + 1);
    let mut items = SessionItemView::resume(Default::default()).with_map_view();
    let source = MapViewSource {
        overlay: &map.overlay,
        facts: &map.facts.base_only(),
        content_generation: [1; 32],
        reset_epoch: 0,
    };
    let Some(MapUpdate::Snapshot(snapshot)) = SessionMapView::default()
        .update_house(
            &mut items,
            &source,
            ActorPosition {
                x: onto.x,
                y: onto.y,
                floor: -onto.floor,
            },
            &[],
        )
        .map_err(|_| "house view")?
    else {
        return Err("house snapshot".into());
    };
    let view = decode_world_map_snapshot(&snapshot.payload).map_err(|_| "decode house snapshot")?;
    let tile = view
        .tiles
        .iter()
        .find(|tile| tile.position == view.header.origin)
        .ok_or("house tile")?;
    assert_eq!(tile.items[0].appearance_id, 408);
    assert_eq!(tile.ground_speed, 100);
    let duration = house_step_duration(&cells, onto, 110, direction).ok_or("house duration")?;
    assert_eq!(moved_step_wait_ms(Some(duration)), 400);
    Ok(())
}

#[cfg(test)]
tokio::task_local! {
    pub(in crate::gameplay_transport) static HOUSE_RESUME_COLLISION_BUSY: std::sync::Arc<tokio::sync::Notify>;
}
