//! ITEM-LOOK-1 examination called by the connection's capability-28 LOOK arm.
//!
//! The composed authority refreshes durable item facts and current runtime visibility
//! before examination. Handles alone never establish an item's continued availability.

use super::ComposedFreshAdmission;
#[cfg(test)]
use super::item_ref_admission::pinned_index;
#[cfg(test)]
use super::item_view::ViewItem;
use super::item_view::{ItemKey, SessionItemView};
#[cfg(test)]
use super::world_spatial::ActorPosition;
#[cfg(test)]
use crate::content::ActiveGeneration;
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::item_transfer::CurrentCharacterItemFence;
#[cfg(test)]
use crate::foundation::ChannelRuntimeV1;
use crate::foundation::{ExactActorRef, GameSessionId};
#[cfg(test)]
use crate::map::view;
#[cfg(test)]
use crate::spell::Carrier;
#[cfg(test)]
use crate::spell::Vocation;
#[cfg(test)]
use oteryn_protocol_oteryn::item_look::MAX_ITEM_LOOK_TEXT_BYTES;
use oteryn_protocol_oteryn::item_look::{ItemLookRefusal, ItemLookResult};
use oteryn_protocol_oteryn::item_view::ItemHandle;
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
#[cfg(test)]
use sha2::Digest;
#[cfg(test)]
use tokio::time::{Duration, Instant};

pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::item_look::typed_definition;
#[cfg(test)]
pub use oteryn_gameplay_dispatch_core::gameplay_transport::item_look::{
    ITEM_LOOK_COMMANDS_PER_SECOND, LookWindow,
};

pub use oteryn_gameplay_dispatch_core::gameplay_transport::item_look::LookReply;
#[cfg(test)]
use oteryn_gameplay_dispatch_core::gameplay_transport::item_look::bounded_text;
#[cfg(test)]
use oteryn_gameplay_dispatch_core::gameplay_transport::item_look::in_view;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::item_look::{Looked, look_text};
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::item_look::{
    RuntimeLook, runtime_look_creature,
};
#[cfg(test)]
pub use oteryn_gameplay_dispatch_items::gameplay_transport::item_look::ItemLookOutcome;
pub(super) use oteryn_gameplay_dispatch_items::gameplay_transport::item_look::ItemObservationError;
#[cfg(test)]
pub use oteryn_gameplay_dispatch_items::gameplay_transport::item_look::ObservedLookItem;
#[cfg(test)]
use oteryn_gameplay_dispatch_items::gameplay_transport::item_look::{
    content_generation, examine_observed_item, examine_qualified_item, examine_world_object,
    look_distance, revalidate_look_player,
};
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_items::gameplay_transport::item_look::{
    is_spellbook, map_look_target, spellbook_text, vocation_name,
};

// The examine text is mounted here, not in `interaction/mod.rs`: the test targets that recompile
// `interaction/mod.rs` carry no `crate::content` (the `item_view::corpse_open` pattern).

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "item_look_tests.rs"]
mod tests;

pub(super) async fn look_item(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    session: GameSessionId,
    fence: Option<CurrentCharacterItemFence>,
    views: &SessionItemView,
    target: ItemHandle,
) -> LookReply {
    oteryn_gameplay_dispatch_items::gameplay_transport::item_look::look_item(
        &admission.items(),
        actor,
        session,
        fence,
        views,
        target,
    )
    .await
}

#[cfg(test)]
pub(super) async fn observe_item(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    session: GameSessionId,
    fence: Option<CurrentCharacterItemFence>,
    views: &SessionItemView,
    target: ItemHandle,
) -> Result<(TypedDefinitionRef, u32, i32), ItemObservationError> {
    oteryn_gameplay_dispatch_items::gameplay_transport::item_look::observe_item(
        &admission.items(),
        actor,
        session,
        fence,
        views,
        target,
    )
    .await
}

pub(super) async fn look_world_object(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    session: GameSessionId,
    target: &oteryn_protocol_oteryn::world_object::WorldObjectTarget,
) -> LookReply {
    oteryn_gameplay_dispatch_items::gameplay_transport::item_look::look_world_object(
        &admission.items(),
        actor,
        session,
        target,
    )
    .await
}

#[cfg(test)]
pub(super) async fn observe_map_look(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    key: ItemKey,
) -> Result<(TypedDefinitionRef, u32, i32), ItemLookRefusal> {
    oteryn_gameplay_dispatch_items::gameplay_transport::item_look::observe_map_look(
        &admission.items(),
        actor,
        key,
    )
    .await
}

pub(super) async fn look_creature(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    target: EntityRef,
) -> ItemLookResult {
    oteryn_gameplay_dispatch_items::gameplay_transport::item_look::look_creature(
        &admission.items(),
        actor,
        target,
    )
    .await
}
