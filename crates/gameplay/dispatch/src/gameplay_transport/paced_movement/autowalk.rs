//! Item-action walks reuse Movement's bounded cardinal A* and the ordinary paced step.
use super::*;
use crate::foundation::{MovementLocalPosition, MovementPositionSnapshot};
use crate::movement::path_search::{
    CHASE_SEARCH_DISTANCE, PathOccupancy, ROUTE_STEPS, chebyshev, measured_route_with_distance,
    route_next_to,
};
use std::collections::VecDeque;

/// Server-resolved action target; coordinates from map views are converted before searching.
#[derive(Debug, Clone)]
pub enum AutoWalkTarget {
    Cell(oteryn_protocol_oteryn::world_spatial::ActorPosition),
    /// A Global Browse Field target. The route reaches any tile adjacent to its runtime cell.
    AdjacentCell(oteryn_protocol_oteryn::item_view::WorldTilePosition),
    Follow(oteryn_protocol_oteryn::world_spatial_entities::EntityRef),
    Item(item_view::ItemKey),
    Object(oteryn_protocol_oteryn::world_object::WorldObjectTarget),
}

/// Ephemeral queue owned by the running connection's Movement pacer, never resumed or persisted.
pub struct AutoWalkRoute {
    pub(in crate::gameplay_transport) deferred: bool,
    pub(in crate::gameplay_transport) follow: Option<(ExactActorRef, MovementPositionSnapshot)>,
    pub(in crate::gameplay_transport) expected: MovementPositionSnapshot,
    pub(in crate::gameplay_transport) steps: VecDeque<StepDirection>,
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn item_walk_route(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        target: AutoWalkTarget,
    ) -> Result<Option<AutoWalkRoute>, ()> {
        if !self.ensure_source_map_initialized().await {
            return Ok(None);
        }
        // Authored doors are fixed placements with their own live owner. Their route
        // must not wait for the separate inventory Ground projection.
        let map = self.bundle_map();
        let resolve_ground = match &target {
            AutoWalkTarget::Item(key) => !matches!(key, item_view::ItemKey::Entity(_)),
            AutoWalkTarget::Object(target) => !map.is_some_and(|map| {
                world_map::placement_key_for_target(map.overlay.base().digest(), target)
                    .is_ok_and(|key| map.facts.doors().contains(key))
            }),
            _ => false,
        };
        let ground = if resolve_ground && let Some(map) = map {
            let index = {
                let runtime = self.runtime.lock().await;
                item_ref_admission::pinned_index(&runtime, self.active_generation)
            };
            loop_move::loop_ground(self, map.overlay.base(), index).await
        } else {
            None
        };
        let mut runtime = self.runtime.lock().await;
        let states = self.states.spell_states.lock().await;
        if states.is_dead(actor)
            || !runtime
                .player_control_facts(actor, session)
                .is_ok_and(|facts| facts.control_loss.is_none())
        {
            return Ok(None);
        }
        let expected = runtime
            .borrow_movement_position()
            .read(actor)
            .map_err(|_| ())?;
        if expected.context() != runtime.pinned_movement_context() {
            return Ok(None);
        }
        let native = |pos: crate::map::overlay::TilePos| -> MovementLocalPosition {
            MovementLocalPosition {
                x: i32::from(pos.x),
                y: i32::from(pos.y),
                floor: self.runtime_floor(i16::from(pos.floor)),
            }
        };
        let explicit = matches!(target, AutoWalkTarget::Cell(_) | AutoWalkTarget::Follow(_));
        let exact = matches!(target, AutoWalkTarget::Cell(_));
        let mut follow = None;
        let position = match target {
            AutoWalkTarget::AdjacentCell(at) => self
                .wire_position_frame(&runtime)
                .and_then(|frame| {
                    frame.unproject(oteryn_protocol_oteryn::world_spatial::ActorPosition {
                        x: at.x,
                        y: at.y,
                        floor: at.floor,
                    })
                })
                .ok_or(())?,
            AutoWalkTarget::Cell(at) => self
                .wire_position_frame(&runtime)
                .and_then(|frame| frame.unproject(at))
                .ok_or(())?,
            AutoWalkTarget::Follow(target) => {
                let census = runtime.visible_entities_naming(actor, target.identity);
                let named = |other: ExactActorRef, generation| {
                    other != actor
                        && other.placement_identity() == target.identity
                        && generation == target.generation
                };
                let other = census
                    .players
                    .iter()
                    .find(|p| {
                        named(p.actor, p.generation)
                            && !states.player_hidden_from(
                                &runtime,
                                actor,
                                p.actor,
                                self.owner_now(),
                            )
                    })
                    .map(|p| p.actor)
                    .or_else(|| {
                        census
                            .creatures
                            .iter()
                            .find(|p| named(p.actor, p.generation))
                            .map(|p| p.actor)
                    });
                let Some(other) = other else {
                    return Ok(None);
                };
                if states.is_dead(other) {
                    return Ok(None);
                }
                let Ok(at) = runtime.borrow_movement_position().read(other) else {
                    return Ok(None);
                };
                if at.context() != expected.context()
                    || at.position().floor != expected.position().floor
                    || !super::super::attack::sees(expected.position(), at.position())
                {
                    return Ok(None);
                }
                follow = Some((other, at));
                at.position()
            }

            AutoWalkTarget::Item(item_view::ItemKey::Entity(identity)) => {
                let Some(corpse) = runtime.bound_corpse(identity) else {
                    return Ok(None);
                };
                MovementLocalPosition {
                    x: corpse.position.x,
                    y: corpse.position.y,
                    floor: corpse.position.floor,
                }
            }
            target => {
                if let Some(map) = self.bundle_map() {
                    let facts = map.facts.pinned();
                    let source = world_map::MapViewSource {
                        overlay: ground
                            .as_ref()
                            .map_or(&map.overlay, |ground| ground.overlay()),
                        facts: &facts,
                        content_generation: runtime.content_pin().client_artifact_digest(),
                        reset_epoch: self.reset_epoch,
                    };
                    let (pos, placement_key) = match target {
                        AutoWalkTarget::Item(key) => {
                            match world_map::resolve_map_handle(&source, key) {
                                Ok(world_map::MapHandleTarget::Base {
                                    pos, placement_key, ..
                                }) => (pos, Some(placement_key)),
                                Ok(
                                    world_map::MapHandleTarget::Added { pos, .. }
                                    | world_map::MapHandleTarget::Ground { pos, .. },
                                ) => (pos, None),
                                Err(_) => return Ok(None),
                            }
                        }
                        AutoWalkTarget::Cell(_)
                        | AutoWalkTarget::AdjacentCell(_)
                        | AutoWalkTarget::Follow(_) => {
                            unreachable!("explicit targets resolved above")
                        }
                        AutoWalkTarget::Object(target) => {
                            let Ok(target) =
                                world_map::resolve_map_target(&source, &target, |_| Some(()))
                            else {
                                return Ok(None);
                            };
                            (target.pos, Some(target.placement_key))
                        }
                    };
                    // Extended-range quest callbacks use the player's chosen position.
                    // A failed reach check must not walk into range and apply the callback.
                    if placement_key.is_some_and(|key| {
                        self.callback_content().iter().any(|callback| {
                            callback.use_range > 1
                                && super::super::quest_callbacks::matches(map, callback, key)
                        })
                    }) {
                        return Ok(None);
                    }
                    native(pos)
                } else if let AutoWalkTarget::Object(target) = target {
                    if let Some(chest) = Self::chest_target(self.chest, &target.placement) {
                        MovementLocalPosition {
                            x: chest.address.cell.x,
                            y: chest.address.cell.y,
                            floor: i16::try_from(chest.address.cell.z).map_err(|_| ())?,
                        }
                    } else if let Some((_, content)) =
                        self.daily_content().filter(|(_, content)| {
                            target.placement == content.entry_shrine.placement.as_bytes()
                        })
                    {
                        MovementLocalPosition {
                            x: content.entry_shrine.x,
                            y: content.entry_shrine.y,
                            floor: content.entry_shrine.floor,
                        }
                    } else {
                        let door = self.door.lock().await;
                        if target.placement != door.placement_key().as_str().as_bytes() {
                            return Ok(None);
                        }
                        let Some(cell) = door.collision_cells().iter().min_by_key(|cell| {
                            i64::from(cell.x).abs_diff(i64::from(expected.position().x))
                                + i64::from(cell.y).abs_diff(i64::from(expected.position().y))
                        }) else {
                            return Ok(None);
                        };
                        MovementLocalPosition {
                            x: cell.x,
                            y: cell.y,
                            floor: i16::try_from(cell.z).map_err(|_| ())?,
                        }
                    }
                } else {
                    return Ok(None);
                }
            }
        };
        // A move may be TooFar because of its destination. Only a distant source starts a
        // walk; in particular, do not step away from an item under the player's own feet.
        if !explicit
            && expected.position().floor == position.floor
            && chebyshev(expected.position(), position) <= 1
        {
            return Ok(None);
        }
        let (none, legacy, bundle_doors);
        let blocking: &dyn crate::map::floor::CellBlocker = if self
            .rooms()
            .gate_source_world()
            .is_some_and(|room| room.source_world().is_some())
        {
            none = std::collections::BTreeSet::<crate::content::LogicalCell>::new();
            &none
        } else if let Some(map) = self.bundle_map() {
            bundle_doors =
                super::player_bundle_doors(&map.facts, &states, &runtime, actor, session);
            &bundle_doors
        } else {
            legacy = self.door.lock().await.blocking_cells().clone();
            &legacy
        };
        let pvp_blocking = pvp_live::PvpBlocker {
            inner: blocking,
            cells: self.movement_cells(),
            blocked: pvp_live::pz_blocked(&states, actor, session, self.owner_now()),
        };
        let door_access = PlayerDoorAccess {
            inner: &pvp_blocking,
            level: states
                .get(&runtime, actor, session)
                .map(|state| state.character_facts().level),
            states: &self.states,
            session,
        };
        let occupancy = PathOccupancy::around(&runtime, expected.position(), CHASE_SEARCH_DISTANCE);
        if explicit
            && (expected.position().floor != position.floor
                || chebyshev(expected.position(), position) > i64::from(CHASE_SEARCH_DISTANCE))
        {
            return Err(());
        }
        let mut attack = self.states.attack.lock().await;
        if explicit
            && !attack
                .path_budget
                .admits(self.owner_now().get(), true, true)
        {
            // Capacity is a retryable wait, never a false no-path or target loss.
            return Ok(Some(AutoWalkRoute {
                expected,
                steps: VecDeque::new(),
                follow,
                deferred: true,
            }));
        }
        let tile_cost = |at: MovementLocalPosition| {
            use crate::map::floor::CellBlocker as _;
            let cell = crate::content::LogicalCell {
                x: at.x,
                y: at.y,
                z: i32::from(at.floor),
            };
            let cells = self.movement_cells();
            // Bundle spell facts deliberately become unknown over movable items and doors.
            // Movement instead owns complete floor-change facts in the booted floor table.
            let ordinary = if let Some(floors) = crate::map::floor::table_of(cells) {
                crate::content::bundle_spell_tiles::tile_pos(cell)
                    .is_some_and(|pos| !floors.contains(pos))
            } else {
                match cells.spell_tiles().lookup(cells.scope(), cell) {
                    Ok(tile) => !tile.flags().floor_change,
                    Err(crate::content::SpellTileLookupError::Unknown) => {
                        let entry = matches!(
                            cells.index(),
                            crate::content::native_cell_lookup::NativeMovementCollisionIndex::Entry(
                                _
                            )
                        );
                        entry && !crate::movement::source_floor_change::is_source_profile(cells)
                    }
                    Err(_) => false,
                }
            };
            (ordinary
                && cells.index().lookup(cells.scope(), cell)
                    == Ok(crate::content::CollisionClass::Walkable)
                && !door_access.blocks(cell)
                && !crate::map::floor::player_door_entry_blocked(cells, cell, &door_access)
                && !crate::map::floor::is_teleport(cells, cell))
            .then(|| occupancy.extra_cost(at, expected.position()))
        };
        let steps = if explicit {
            let (route, work) = measured_route_with_distance(
                expected.position(),
                position,
                exact,
                CHASE_SEARCH_DISTANCE,
                tile_cost,
            );
            attack.path_budget.charge(true, work);
            route
        } else {
            route_next_to(
                expected.position(),
                position,
                CHASE_SEARCH_DISTANCE,
                tile_cost,
            )
        }
        .ok_or(())?;
        debug_assert!(steps.len() <= ROUTE_STEPS);
        Ok(Some(AutoWalkRoute {
            deferred: false,
            follow,
            expected,
            steps: steps
                .into_iter()
                .map(|step| match step {
                    crate::movement::CardinalStep::North => StepDirection::North,
                    crate::movement::CardinalStep::East => StepDirection::East,
                    crate::movement::CardinalStep::South => StepDirection::South,
                    crate::movement::CardinalStep::West => StepDirection::West,
                    crate::movement::CardinalStep::NorthEast => StepDirection::NorthEast,
                    crate::movement::CardinalStep::SouthEast => StepDirection::SouthEast,
                    crate::movement::CardinalStep::SouthWest => StepDirection::SouthWest,
                    crate::movement::CardinalStep::NorthWest => StepDirection::NorthWest,
                })
                .collect(),
        }))
    }

    pub(in crate::gameplay_transport) async fn item_walk_step(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        expected: MovementPositionSnapshot,
        direction: StepDirection,
        follow: Option<(ExactActorRef, MovementPositionSnapshot)>,
    ) -> (
        StepOutcome,
        Option<Duration>,
        Option<MovementPositionSnapshot>,
    ) {
        let (outcome, duration) = self
            .tutorial_paced_step_from(
                actor,
                session,
                direction,
                Some(expected),
                follow.map(|(target, at)| MovementWitness::Follow(target, at)),
            )
            .await;
        let mut runtime = self.runtime.lock().await;
        let current = runtime
            .borrow_movement_position()
            .read(actor)
            .ok()
            .filter(|current| {
                let (dx, dy) = direction.delta();
                expected.revision().checked_add(1) == Some(current.revision())
                    && expected.context() == current.context()
                    && expected.position().x.checked_add(dx) == Some(current.position().x)
                    && expected.position().y.checked_add(dy) == Some(current.position().y)
                    && expected.position().floor == current.position().floor
                    && !self.states.newhaven_travel.held(session)
            });
        (outcome, duration, current)
    }
}
