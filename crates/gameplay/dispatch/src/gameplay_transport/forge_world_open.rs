//! Read the clicked Forge object through the same stack composition as the map view.

use super::{
    ComposedFreshAdmission, bundle_map_position,
    capabilities::SelectedCapabilities,
    connection::AdmittedSession,
    loop_move::{LoopGroundCache, LoopGroundOverlay},
};
use crate::durability::spell_owner_commit::{SpellLane, SpellLaneObservation};
use crate::foundation::{ChannelRuntimeV1, ExactActorRef};
use crate::map::{WorldBase, overlay::TilePos, view};
use oteryn_protocol_oteryn::{
    forge_world_open::{CAPABILITY_FORGE_WORLD_OPEN_V1, Request, Status},
    item_forge::{CAPABILITY_ITEM_FORGE_V1, ForgePosition},
    world_map::MapDefinition,
    world_spatial::ActorPosition,
};

use std::sync::Arc;

// Crystal 201189f8, data/scripts/actions/objects/exaltation_forge.lua:8.
const FORGE_ITEMS: [u16; 8] = [37122, 37128, 37129, 37131, 37132, 37133, 37153, 37157];

macro_rules! authority_methods {
    () => {
        fn forge_world_open(
            &self,
            _admitted: AdmittedSession,
            _request: oteryn_protocol_oteryn::forge_world_open::Request,
        ) -> impl std::future::Future<Output = Option<oteryn_protocol_oteryn::forge_world_open::Status>>
        {
            async { None }
        }
    };
}
pub(super) use authority_methods;

macro_rules! composed_methods {
    () => {
        async fn forge_world_open(
            &self,
            admitted: AdmittedSession,
            request: oteryn_protocol_oteryn::forge_world_open::Request,
        ) -> Option<oteryn_protocol_oteryn::forge_world_open::Status> {
            forge_world_open::observe(self, admitted, request)
        }
    };
}
pub(super) use composed_methods;

pub(super) fn selected(capabilities: &SelectedCapabilities) -> bool {
    capabilities.contains(CAPABILITY_FORGE_WORLD_OPEN_V1)
        && capabilities.contains(CAPABILITY_ITEM_FORGE_V1)
}

fn runtime_actor(runtime: &ChannelRuntimeV1, admitted: AdmittedSession) -> Option<ExactActorRef> {
    let actor = admitted.runtime_actor?;
    let fence = admitted.item_fence?;
    let binding = runtime.binding();
    (fence.game_session_id == admitted.game_session_id
        && fence.connection_generation.get() == admitted.continuity.connection_generation
        && admitted.world_id == binding.world_id()
        && Some(admitted.channel_id) == binding.channel_id()
        && fence.runtime_scope == binding.runtime_scope()
        && fence.scope_ownership_generation == binding.scope_generation()
        && runtime.owner_fence().is_ok()
        && runtime
            .player_control_facts(actor, admitted.game_session_id)
            .is_ok_and(|facts| facts.control_loss.is_none())
        && runtime
            .bound_attacker_lease(actor, admitted.game_session_id)
            .is_ok_and(|lease| {
                lease.character_id().as_bytes() == fence.character_id.as_bytes()
                    && lease.generation() == fence.character_lease_generation
            }))
    .then_some(actor)
}

pub(super) fn reachable_tile(at: ActorPosition, request: Request) -> Result<TilePos, Status> {
    reachable_forge(
        at,
        ForgePosition {
            x: request.x,
            y: request.y,
            z: request.z,
        },
    )
}

pub(super) fn reachable_forge(
    at: ActorPosition,
    forge: ForgePosition,
) -> Result<TilePos, Status> {
    // Crystal 201189f8, src/lua/creature/actions.cpp:269–280.
    if at.floor != i16::from(forge.z)
        || at.x.abs_diff(i32::from(forge.x)) > 1
        || at.y.abs_diff(i32::from(forge.y)) > 1
    {
        return Err(Status::OutOfReach);
    }
    super::world_map::tile_pos(ActorPosition {
        x: i32::from(forge.x),
        y: i32::from(forge.y),
        floor: -i16::from(forge.z),
    })
    .ok_or(Status::OutOfReach)
}

pub(super) fn inspect_tile(tile: Option<&view::ComposedTile>, request: Request) -> Status {
    let Some(tile) = tile else {
        return Status::NotAForge;
    };
    let (mut indices, _) = view::cut_indices(tile.entries.len());
    let item = indices
        .nth(usize::from(request.stack_index))
        .and_then(|index| tile.entries.get(index));
    if item.is_some_and(|entry| {
        matches!(entry.facts.definition, MapDefinition::Item(_))
            && entry.facts.appearance_id == request.item_type_id
            && FORGE_ITEMS.contains(&entry.facts.appearance_id)
    }) {
        Status::Opened
    } else {
        Status::NotAForge
    }
}

fn current_actor(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    runtime: &ChannelRuntimeV1,
    admitted: AdmittedSession,
) -> Result<Option<ExactActorRef>, Status> {
    let Some(actor) = runtime_actor(runtime, admitted) else {
        return Ok(None);
    };
    let states = owner
        .states
        .spell_states
        .try_lock()
        .map_err(|_| Status::Busy)?;
    Ok(states
        .current_cooldown_transport(
            actor,
            admitted.game_session_id,
            admitted.continuity.connection_generation,
        )
        .then_some(actor))
}

pub(super) fn stack_projection(
    lane: &SpellLane,
    runtime: &ChannelRuntimeV1,
    cache: &LoopGroundCache,
    base: &Arc<WorldBase>,
) -> Result<(SpellLaneObservation, Arc<LoopGroundOverlay>), Status> {
    // Observe without taking a writer permit or invoking its recovery. Both
    // lane checks are try-locks, including while the runtime lock is held.
    let fence = lane.try_observe_read_fence().ok_or(Status::Busy)?;
    let observation = lane.try_observe_unchanged(&fence).ok_or(Status::Busy)?;
    let ground = cache.current_for(runtime, base).ok_or(Status::Busy)?;
    Ok((observation, ground))
}

pub(super) fn observe(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    request: Request,
) -> Option<Status> {
    let Ok(mut runtime) = owner.runtime.try_lock() else {
        return Some(Status::Busy);
    };
    let actor = match current_actor(owner, &runtime, admitted) {
        Ok(actor) => actor?,
        Err(status) => return Some(status),
    };
    let Some(at) = bundle_map_position(&mut runtime, owner.movement_cells(), actor) else {
        return Some(Status::NotAForge);
    };
    // The map view uses native floors, while the Forge request uses wire z.
    let wire_position = ActorPosition {
        floor: oteryn_protocol_oteryn::world_spatial::runtime_floor(at.at.floor),
        ..at.at
    };
    let pos = match reachable_tile(wire_position, request) {
        Ok(pos) => pos,
        Err(status) => return Some(status),
    };
    // The published stack includes durable Ground entries and suppressed base items.
    let (_observation, ground) = match stack_projection(
        &owner.spell_lane,
        &runtime,
        &owner.states.loop_ground,
        at.map.overlay.base(),
    ) {
        Ok(projection) => projection,
        Err(status) => return Some(status),
    };
    let pinned = at.map.facts.pinned();
    match view::compose_tile(ground.overlay(), &ground.facts(&pinned), pos) {
        Ok(tile) => Some(inspect_tile(tile.as_ref(), request)),
        Err(_) => Some(Status::NotAForge),
    }
}
