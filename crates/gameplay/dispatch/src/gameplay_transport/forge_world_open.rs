//! Read the clicked Forge object through the same stack composition as the map view.

use super::{
    ComposedFreshAdmission, bundle_map_position, capabilities::SelectedCapabilities,
    connection::AdmittedSession, item_ref_admission::pinned_index, loop_move::loop_ground,
};
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef};
use crate::map::{overlay::TilePos, view};
use std::future::Future;
use oteryn_protocol_oteryn::{
    forge_world_open::{CAPABILITY_FORGE_WORLD_OPEN_V1, Request, Status},
    item_forge::CAPABILITY_ITEM_FORGE_V1,
    world_map::MapDefinition,
    world_spatial::ActorPosition,
};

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
            forge_world_open::observe(self, admitted, request).await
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
    // Crystal 201189f8, src/lua/creature/actions.cpp:269–280.
    if at.floor != i16::from(request.z)
        || at.x.abs_diff(i32::from(request.x)) > 1
        || at.y.abs_diff(i32::from(request.y)) > 1
    {
        return Err(Status::OutOfReach);
    }
    super::world_map::tile_pos(ActorPosition {
        x: i32::from(request.x),
        y: i32::from(request.y),
        floor: -i16::from(request.z),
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

// A cache miss can wait on the shared database holder. Leave the Channel lane
// available for item moves until the projection read finishes.
pub(super) async fn projected_ground_permit<T>(
    read_ground: impl Future<Output = Option<T>>,
    acquire_lane: impl Future<Output = Option<SpellLanePermit>>,
) -> Option<SpellLanePermit> {
    read_ground.await?;
    acquire_lane.await
}

pub(super) async fn observe(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    request: Request,
) -> Option<Status> {
    let (base, index) = {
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
        if let Err(status) = reachable_tile(at.at, request) {
            return Some(status);
        }
        (
            at.map.overlay.base().clone(),
            pinned_index(&runtime, owner.active_generation),
        )
    };
    // The published stack includes durable Ground entries and suppressed base items.
    let Some(_permit) =
        projected_ground_permit(loop_ground(owner, &base, index), owner.spell_lane_permit()).await
    else {
        return Some(Status::Busy);
    };
    let Ok(mut runtime) = owner.runtime.try_lock() else {
        return Some(Status::Busy);
    };
    let actor = match current_actor(owner, &runtime, admitted) {
        Ok(actor) => actor?,
        Err(status) => return Some(status),
    };
    let at = bundle_map_position(&mut runtime, owner.movement_cells(), actor)?;
    // A writer may have invalidated the projection while the lane was free.
    let Some(ground) = owner
        .states
        .loop_ground
        .current_for(&runtime, at.map.overlay.base())
    else {
        return Some(Status::Busy);
    };
    let pos = match reachable_tile(at.at, request) {
        Ok(pos) => pos,
        Err(status) => return Some(status),
    };
    let pinned = at.map.facts.pinned();
    match view::compose_tile(ground.overlay(), &ground.facts(&pinned), pos) {
        Ok(tile) => Some(inspect_tile(tile.as_ref(), request)),
        Err(_) => Some(Status::NotAForge),
    }
}
