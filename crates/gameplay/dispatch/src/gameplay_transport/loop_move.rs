//! ITEM-LOOP-1 (CP D1438): the production item loop of command 9 and its views.
//!
//! - **Moves.** [`move_loop_item`] decides the Channel half of one [`LoopMove`] under the spell
//!   lane and the runtime lock: a living actor with no pending spell commit, the Channel content
//!   pin of the active generation and, for a bundle World, the actor's native position. A pickup
//!   names the Ground cell the map view shows the item on and must be in reach (Chebyshev
//!   distance <= 1 on the actor's floor), as must a drop's cell, which must also be a base tile.
//!   The loop owner (`durability::item_loop_move`) decides the rest in one transaction.
//! - **Ground view.** The loop Ground items of the Channel are read from the item owner into a
//!   [`LoopGroundCache`], which every committed drop or pickup invalidates; the map view
//!   (domain 17) shows them over the bundle map, each with its definition's facts. An item whose
//!   `map_revision` is not the bundle's, or whose definition the pinned index does not name, is
//!   not shown. A failed durable read fails the first map view of a session closed. While
//!   [`live_ground`] keeps the Ground read in the background, a live poll shows what memory has.
//! - **Containers (capability 14).** [`observe_container`] reads carried containers and proven
//!   Ground container trees within one tile on the actor's floor, under the Channel lane.

pub(super) mod elemental_arrival;
mod from_memory;
pub(super) mod live_ground;
#[path = "loop_map_pickup.rs"]
pub(super) mod map_pickup;

use super::ComposedFreshAdmission;
use super::channel_journal::Corpses;
use super::connection::UseCommand;
use super::container_view::ContainerObservation;
use super::equipment_move::native_for_move;
use super::item_move::{LoopMove, LoopMoveRefusal, LoopMoveResult, LoopTarget};
use super::item_ref_admission::{
    NativeItemWeights, definition_ref, generation_item_facts, pinned_index,
};
use super::item_view::ItemKey;
use crate::content::item_ref::ItemDefinitionIndex;
use crate::durability::item_loop_move::{
    ItemLoopContent, LoopDestination, LoopGround, LoopMoveRequest,
};
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::item_transfer::{CurrentCharacterItemFence, ItemDefinitionFacts};
use crate::foundation::{ChannelRuntimeV1, CommandId, CommandRef, ExactActorRef};
use crate::map::WorldBase;
use crate::map::overlay::{TilePos, map_revision};
use crate::map::view;
use oteryn_protocol_oteryn::item_view::WorldTilePosition;
use std::sync::Arc;

pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::loop_move::{
    LaneGroundError, SourceRelocationControlLost, retryable_move_error,
};
pub use oteryn_gameplay_dispatch_core::gameplay_transport::loop_move::{
    LoopGroundCache, LoopGroundFacts, LoopGroundOverlay,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::loop_move::{ground_cell, sha256_revision};
use oteryn_gameplay_dispatch_movement::gameplay_transport::loop_move as package;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_movement::gameplay_transport::loop_move::{
    BEFORE_FRESH_CORPSE_PUBLICATION, CONTAINER_USE_CHECKOUT_PROBE, DOOR_RELOCATION_PROOF,
    DREAMER_REPLAY_OFFERING_READ, FAIL_GROUND_MOVE_READ_ONCE, GROUND_MOVE_READ,
    HOUSE_MOVE_COMMIT_FAULT, HouseMoveCommitFault, fail_next_herald_projection,
    foreground_projection_read, projection_read,
};
pub(super) use oteryn_gameplay_dispatch_movement::gameplay_transport::loop_move::{
    GroundChange, SourceItemOrigin, checked_source_drop_cell, source_drop_cell,
};
use oteryn_gameplay_dispatch_movement::gameplay_transport::loop_move::{
    TILE_ITEMS_MAX, dreamer_ring, floor_assembly, ground_add, ground_teleport, in_reach,
    items_on_tile, seed_drop,
};

pub(super) async fn refresh_herald_rune_fields(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
) -> Option<()> {
    package::refresh_herald_rune_fields(&owner.movement()).await
}

pub(super) async fn reconcile_cask_collision(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
) -> super::CheckoutOutcome<(), crate::durability::map_item_mint::MapItemMintError> {
    package::reconcile_cask_collision(&owner.movement()).await
}

pub async fn loop_ground(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    base: &Arc<WorldBase>,
    index: Option<&ItemDefinitionIndex>,
) -> Option<Arc<LoopGroundOverlay>> {
    package::loop_ground(&owner.movement(), base, index).await
}

pub(super) async fn loop_ground_in_lane(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    permit: &crate::durability::spell_owner_commit::SpellLanePermit,
    base: &Arc<WorldBase>,
    index: &ItemDefinitionIndex,
) -> Result<Arc<LoopGroundOverlay>, LaneGroundError> {
    package::loop_ground_in_lane(&owner.movement(), permit, base, index).await
}

pub(super) async fn poll_ground_in_lane(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    permit: &crate::durability::spell_owner_commit::SpellLanePermit,
    base: &Arc<WorldBase>,
    index: &ItemDefinitionIndex,
) -> Result<Arc<LoopGroundOverlay>, LaneGroundError> {
    package::poll_ground_in_lane(&owner.movement(), permit, base, index).await
}

pub(super) async fn committed_loop_move(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    command: UseCommand,
) -> super::ReceiptOutcome<oteryn_protocol_oteryn::item_view::ItemMoveOutcome> {
    package::committed_loop_move(&owner.movement(), command).await
}

pub(super) async fn probe_loop_move_receipt(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    command: UseCommand,
) -> Result<
    super::ReceiptOutcome<oteryn_protocol_oteryn::item_view::ItemMoveOutcome>,
    super::HolderBusy,
> {
    package::probe_loop_move_receipt(&owner.movement(), command).await
}

#[cfg(test)]
pub(super) async fn move_loop_item(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    command: UseCommand,
    request: LoopMove,
) -> LoopMoveResult {
    package::move_loop_item(&owner.movement(), actor, command, request).await
}

pub(super) async fn move_loop_item_with_house_capacity(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    command: UseCommand,
    request: LoopMove,
    house_capacity_v2: bool,
    binding: Option<crate::durability::item_loop_move::HouseMoveBinding<'_>>,
    equipped_slot: Option<u8>,
) -> LoopMoveResult {
    package::move_loop_item_with_house_capacity(
        &owner.movement(),
        actor,
        command,
        request,
        house_capacity_v2,
        binding,
        equipped_slot,
    )
    .await
}

pub(super) async fn reconcile_drag_equipment(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    command: UseCommand,
) -> Result<bool, super::HolderBusy> {
    package::reconcile_drag_equipment(&owner.movement(), actor, command).await
}

fn item_move_current(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    runtime: &ChannelRuntimeV1,
    states: &super::actor_spell::ChannelSpellStates,
    actor: ExactActorRef,
    fence: CurrentCharacterItemFence,
    native: &crate::content::native_gameplay::NativeGameplayState,
    encounter_pending: bool,
) -> bool {
    package::item_move_current(
        &owner.movement(),
        runtime,
        states,
        actor,
        fence,
        native,
        encounter_pending,
    )
}

pub(super) async fn relocate_source_item(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    permit: &crate::durability::spell_owner_commit::SpellLanePermit,
    actor: ExactActorRef,
    command: UseCommand,
    item: ItemKey,
    origin: SourceItemOrigin,
    to: TilePos,
) -> Result<LoopMoveResult, SourceRelocationControlLost> {
    package::relocate_source_item(&owner.movement(), permit, actor, command, item, origin, to).await
}

#[cfg(test)]
pub(super) async fn observe_container(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    fence: Option<CurrentCharacterItemFence>,
    target: ItemKey,
) -> Option<ContainerObservation> {
    package::observe_container(&owner.movement(), actor, fence, target).await
}

pub(super) async fn observe_container_with_house_capacity(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    fence: Option<CurrentCharacterItemFence>,
    target: ItemKey,
    house_capacity_v2: bool,
) -> Option<ContainerObservation> {
    package::observe_container_with_house_capacity(
        &owner.movement(),
        actor,
        fence,
        target,
        house_capacity_v2,
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map::overlay::ChannelOverlay;
    use std::collections::{HashMap, HashSet};

    #[tokio::test]
    async fn forge_world_open_projection_handles_cold_held_and_parked_states()
    -> Result<(), Box<dyn std::error::Error>> {
        use crate::durability::spell_owner_commit::SpellLane;
        use crate::gameplay_transport::{
            actor_spell::tests::runtime_with_player, forge_world_open::stack_projection,
        };
        use oteryn_protocol_oteryn::forge_world_open::Status;

        let (runtime, _, session) = runtime_with_player(0x57);
        let scope = runtime.binding().runtime_scope();
        let lane = SpellLane::for_scope(scope);
        let (bytes, pins) = crate::map::boot::tests::bundle();
        let base = Arc::new(crate::map::load(&bytes, &pins)?);
        let cache = LoopGroundCache::default();
        let lookup = || stack_projection(&lane, &runtime, &cache, &base);
        assert_eq!(lookup().err(), Some(Status::Busy), "cold cache");
        assert!(lane.try_acquire_unparked().is_some());

        let pin = runtime.content_pin();
        let projection = Arc::new(LoopGroundOverlay {
            rows: Arc::default(),
            seal_reset_at: None,
            drops_lost: 0,
            overlay: ChannelOverlay::for_scope(base.clone(), scope),
            facts: HashMap::new(),
            ordinals: HashMap::new(),
            native_pickup_cells: HashMap::new(),
            ground_corpses: HashSet::new(),
            player_corpses: HashSet::new(),
            field_pin: (
                pin.server_artifact_digest(),
                pin.frame_binding_digest(),
                runtime.binding().scope_generation().get(),
            ),
            taken_sources: Default::default(),
            ground_push_definition: None,
        });
        cache.store(cache.epoch().ok_or("cache epoch")?, &projection);
        let (observation, current) =
            lookup().map_err(|status| format!("warm cache: {status:?}"))?;
        assert!(Arc::ptr_eq(&current, &projection));
        drop(observation);

        let mut permit = lane.try_acquire_unparked().ok_or("free writer lane")?;
        assert_eq!(lookup().err(), Some(Status::Busy), "held lane");
        let attempt = CommandRef::new(session, CommandId::new(1)?);
        permit
            .open_commit_window(attempt, |attempt| Box::new(attempt))
            .park();
        drop(permit);

        assert_eq!(lookup().err(), Some(Status::Busy), "parked lane");
        let Err(unresolved) =
            tokio::time::timeout(std::time::Duration::from_secs(1), lane.acquire()).await?
        else {
            return Err("Forge lookup consumed the parked attempt".into());
        };
        let (_, parked) = unresolved.into_resolution();
        assert_eq!(parked.downcast_ref(), Some(&attempt));
        Ok(())
    }
}
