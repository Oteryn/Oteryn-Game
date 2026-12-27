//! MAP-ITEM-REF-1 (ARCH-MAP-TRACK-PACKETS-V1 §1.6): the production fresh admission's capability 4
//! offer and its domain 9 read. Capability 4 is offered only once [`ITEM_VIEW_OFFERED`] is set and
//! only when the active generation pins a non-empty Item key set. Domain 9 names each durable backpack definition by that generation's
//! Item definition index, read only while the Channel content pin is the same generation; any
//! definition the index does not name fails closed.
//!
//! The index is read from the active generation rather than carried on `ChannelContentPin`:
//! `foundation` is also compiled into the durability integration tests without `content`.

use super::ComposedFreshAdmission;
use super::capabilities::{
    ITEM_VIEW_OFFERED_CAPABILITIES, OfferedCapability, PRODUCTION_OFFERED_CAPABILITIES,
};
use super::channel_journal::Corpses;
use super::connection::UseCommand;
use super::item_view::{
    InventoryItems, ItemKey, ItemTargetObservation, UseItemTarget, ViewItem,
    inventory_from_backpack,
};
use super::world_spatial::{ActorPosition, ChannelEntity, VisibleKind};
use super::{
    AdmissionRefusal, AdmissionRetryBudget, FreshAdmissionStore, GameSessionId, GameSessionState,
};
use crate::content::ActiveGeneration;
use crate::content::item_ref::ItemDefinitionIndex;
use crate::content::native_gameplay::NativeGameplayState;
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::item_transfer::{
    ItemStackClass, ItemTransferDestination, ItemTransferError, ItemTransferOutcome,
    ItemTransferRequest, ItemWeightLookup, ItemWeightRefused,
};
use crate::durability::{CheckoutOutcome, DurabilityError};
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, VisibleRuntimeCorpse};
use crate::gameplay_transport::item_move::CorpsePickupError;
use std::num::NonZeroU32;

/// The non-empty Item definition index of the active generation, if it pins one.
fn item_index(generation: Option<&ActiveGeneration>) -> Option<&ItemDefinitionIndex> {
    generation?
        .native_gameplay()?
        .item_index()
        .map(|index| &**index)
        .filter(|index| !index.is_empty())
}

/// MAP-ITEM-REF-1 Part B: set atomically with the composed corpse observation
/// ([`visible_corpses_near`]), [`observe_item_target`] and [`take_corpse_entry`] (CP ruling on Codex
/// 4201178872).
const ITEM_VIEW_OFFERED: bool = true;

pub(super) fn offered_capabilities(
    active_generation: Option<&ActiveGeneration>,
) -> &'static [OfferedCapability] {
    offered_capabilities_when(ITEM_VIEW_OFFERED, active_generation)
}

fn offered_capabilities_when(
    item_view_offered: bool,
    active_generation: Option<&ActiveGeneration>,
) -> &'static [OfferedCapability] {
    if item_view_offered && item_index(active_generation).is_some() {
        ITEM_VIEW_OFFERED_CAPABILITIES
    } else {
        PRODUCTION_OFFERED_CAPABILITIES
    }
}

/// The Item definition index of `admission`'s generation while the Channel content pin is that
/// same generation; `None` otherwise, and then no item is named at all.
pub(super) fn pinned_index<'g>(
    runtime: &ChannelRuntimeV1,
    generation: Option<&'g ActiveGeneration>,
) -> Option<&'g ItemDefinitionIndex> {
    let generation = generation?;
    let index = item_index(Some(generation))?;
    (runtime.content_pin().server_artifact_digest()
        == generation.identity().server_artifact_digest())
    .then_some(index)
}

pub(super) use oteryn_gameplay_items::item_ref_admission::{
    definition_ref, generation_inbox_item_facts, generation_item_facts,
};

pub(super) async fn is_projected_non_container(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    definition: NonZeroU32,
) -> bool {
    let runtime = admission.runtime.lock().await;
    let Some((key, revision)) = pinned_index(&runtime, admission.active_generation)
        .and_then(|index| index.definition_at(definition))
    else {
        return false;
    };
    admission
        .active_generation
        .and_then(ActiveGeneration::native_gameplay)
        .and_then(|native| native.item_policy(key, revision))
        .is_some_and(|policy| {
            use crate::content::{ReferenceItemConsumption, ReferenceItemField};
            let semantics = &policy.record().semantics;
            // Source potion profiles prove their consumption type but may leave
            // the separate container field unset.
            matches!(
                (&semantics.container, &semantics.consumption),
                (ReferenceItemField::NotApplicable, _)
                    | (
                        ReferenceItemField::Unknown,
                        ReferenceItemField::Known(ReferenceItemConsumption::Potion(_))
                    )
            )
        })
}

fn native_corpse_appearance(
    runtime: &ChannelRuntimeV1,
    generation: Option<&ActiveGeneration>,
    index: &ItemDefinitionIndex,
    reference: std::num::NonZeroU32,
) -> Option<std::num::NonZeroU16> {
    let generation = generation?;
    let native = generation.native_gameplay()?;
    let pin = runtime.content_pin();
    if generation.identity().server_artifact_digest() != pin.server_artifact_digest()
        || generation.identity().client_artifact_digest() != pin.client_artifact_digest()
    {
        return None;
    }
    let (key, revision) = index.definition_at(reference)?;
    native_item_appearance(native, key, revision)
}

pub(super) fn native_item_appearance(
    native: &crate::content::native_gameplay::NativeGameplayState,
    key: &str,
    revision: &str,
) -> Option<std::num::NonZeroU16> {
    let policy = native.item_policy(key, revision)?;
    if policy.source_digest() != native.source_digest() {
        return None;
    }
    // Native policy qualification proves the source binding, including aliases.
    // A generation-local ordinal is never interpreted as an appearance number.
    let id = policy
        .record()
        .production_binding
        .external_id
        .parse::<u16>()
        .ok()?;
    std::num::NonZeroU16::new(id)
}

/// MAP-ITEM-REF-1 Part B: the bound corpses of the Channel as D85 objects (entity generation 0),
/// read under the caller's runtime lock. Positions are in the runtime movement frame.
/// A corpse whose definition the pinned index does not name
/// is left out; with capability 4 not offered, or no pinned index, there are none.
#[cfg(test)]
pub(super) fn visible_corpses(
    runtime: &ChannelRuntimeV1,
    generation: Option<&ActiveGeneration>,
) -> Vec<ChannelEntity> {
    corpse_entities(runtime, generation, ChannelRuntimeV1::visible_corpses)
}

/// The part of [`visible_corpses`] at most `reach` columns and rows from `centre`.
pub(super) fn visible_corpses_near(
    runtime: &ChannelRuntimeV1,
    generation: Option<&ActiveGeneration>,
    centre: crate::foundation::MovementLocalPosition,
    reach: u16,
) -> Vec<ChannelEntity> {
    corpse_entities(runtime, generation, |runtime| {
        runtime.visible_corpses_near(centre, reach)
    })
}

fn corpse_entities(
    runtime: &ChannelRuntimeV1,
    generation: Option<&ActiveGeneration>,
    corpses: impl FnOnce(&ChannelRuntimeV1) -> Vec<VisibleRuntimeCorpse>,
) -> Vec<ChannelEntity> {
    if !ITEM_VIEW_OFFERED {
        return Vec::new();
    }
    let Some(index) = pinned_index(runtime, generation) else {
        return Vec::new();
    };
    corpses(runtime)
        .into_iter()
        .filter_map(|corpse| {
            let item_definition_ref = index.definition_ref(
                &corpse.item.family,
                &corpse.item.production_key,
                &corpse.item.revision_ref,
            )?;
            Some(ChannelEntity {
                source_icons:
                    oteryn_protocol_oteryn::world_spatial_entities::NativeCreatureIcons::default(),
                motion: None,
                display_name: None,
                health_percent: 100,
                direction: oteryn_protocol_oteryn::world_spatial::StepDirection::South,
                kind: VisibleKind::Corpse {
                    native_appearance_id: native_corpse_appearance(
                        runtime,
                        generation,
                        index,
                        item_definition_ref,
                    ),
                    item_definition_ref,
                },
                identity: corpse.identity,
                generation: 0,
                position: ActorPosition {
                    x: corpse.position.x,
                    y: corpse.position.y,
                    floor: corpse.position.floor,
                },
                revision: corpse.revision,
            })
        })
        .collect()
}

/// Resolve either the spatial entity key or the world-map instance key against live custody.
pub(super) fn bound_corpse_for_key(
    runtime: &ChannelRuntimeV1,
    key: ItemKey,
) -> Option<VisibleRuntimeCorpse> {
    match key {
        ItemKey::Entity(identity) => runtime.bound_corpse(identity),
        ItemKey::Instance(item_id) => runtime.visible_corpse_item(item_id),
        _ => None,
    }
}

/// MAP-ITEM-REF-1 Part B: `USE` on a corpse projected by the spatial or world-map view.
/// A vanished spatial corpse is `Gone`; an instance outside the corpse bindings is unrecognized.
/// Its contents are the durable corpse entries, each named by the pinned index; any it does not
/// name is `None` (`STALE`). A failed durable read retains the corpse identity for refusal.
pub(super) async fn observe_item_target(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    target: ItemKey,
) -> Option<ItemTargetObservation> {
    if !matches!(target, ItemKey::Entity(_) | ItemKey::Instance(_)) {
        return None;
    }
    let actor_generation = actor.scope_generation().get();
    let (position, corpse, index, scope_generation) = {
        let mut runtime = admission.runtime.lock().await;
        let scope_generation = runtime.binding().scope_generation().get();
        let Some(index) = pinned_index(&runtime, admission.active_generation) else {
            log_corpse_observation_stale("content_pin", actor_generation, scope_generation, None);
            return None;
        };
        let Ok(position) = runtime.borrow_movement_position().read(actor) else {
            log_corpse_observation_stale(
                "actor_position",
                actor_generation,
                scope_generation,
                None,
            );
            return None;
        };
        (
            position.position(),
            bound_corpse_for_key(&runtime, target),
            index,
            scope_generation,
        )
    };
    let revision = corpse.as_ref().map(|corpse| corpse.revision);
    let log =
        |stage| log_corpse_observation_stale(stage, actor_generation, scope_generation, revision);
    let actor_position = ActorPosition {
        x: position.x,
        y: position.y,
        floor: position.floor,
    };
    let corpse = match (corpse, target) {
        (Some(corpse), _) => Some((
            corpse.item.item_instance_id,
            ActorPosition {
                x: corpse.position.x,
                y: corpse.position.y,
                floor: corpse.position.floor,
            },
        )),
        // A player corpse has no runtime projection; the loop Ground overlay places it.
        (None, ItemKey::Instance(item)) => player_corpse_position(admission, actor, item)
            .await
            .map(|position| (item, position)),
        (None, _) => None,
    };
    let Some((corpse_id, position)) = corpse else {
        if matches!(target, ItemKey::Entity(_)) {
            log("runtime_corpse_gone");
        }
        return matches!(target, ItemKey::Entity(_)).then_some(ItemTargetObservation {
            actor: actor_position,
            target: UseItemTarget::Gone,
        });
    };
    let unreadable = || {
        Some(ItemTargetObservation {
            actor: actor_position,
            target: UseItemTarget::UnreadableCorpse,
        })
    };
    let retry = AdmissionRetryBudget::for_command(admission.root);
    let entries = loop {
        match admission.read_shown_corpse(corpse_id).await {
            Ok(entries) => break entries,
            Err(ItemTransferError::Unavailable(error)) => {
                let busy = super::checkout_outcome(&error);
                if (busy.is_some() || matches!(error, DurabilityError::RootPassDeadlineExceeded))
                    && retry
                        .retries_unavailable(AdmissionRefusal::Unavailable)
                        .await
                {
                    continue;
                }
                if let Some(busy) = busy {
                    super::park_command(busy);
                }
                log("durable_contents_unavailable");
                return unreadable();
            }
            Err(_) => {
                log("durable_contents_refused");
                return unreadable();
            }
        }
    };
    let Some(entries) = entries else {
        log("durable_corpse_gone");
        return Some(ItemTargetObservation {
            actor: actor_position,
            target: UseItemTarget::Gone,
        });
    };
    let Some(contents) = entries
        .iter()
        .map(|entry| {
            Some(ViewItem {
                appearance_id: super::item_view::appearance_of(&entry.item.definition),
                key: ItemKey::Instance(entry.item.item_instance_id),
                item_definition_ref: definition_ref(index, &entry.item.definition)?,
                count: NonZeroU32::new(entry.item.quantity)?,
                sub_type: 0,
            })
        })
        .collect::<Option<Vec<_>>>()
    else {
        log("contents_definition");
        return None;
    };
    Some(ItemTargetObservation {
        actor: actor_position,
        target: UseItemTarget::Corpse { position, contents },
    })
}

async fn player_corpse_position(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    corpse: [u8; 16],
) -> Option<ActorPosition> {
    let (base, index) = {
        let mut runtime = admission.runtime.lock().await;
        let index = pinned_index(&runtime, admission.active_generation)?;
        let at = super::bundle_map_position(&mut runtime, admission.movement_cells(), actor)?;
        (at.map.overlay.base().clone(), index)
    };
    let ground = super::loop_move::loop_ground(admission, &base, Some(index)).await?;
    let cell = ground.player_corpse_cell(&corpse)?;
    Some(ActorPosition {
        x: cell.x,
        y: cell.y,
        floor: i16::try_from(cell.z).ok()?,
    })
}

/// D1211: resolve every locked carried definition from this exact admitted native generation.
pub(super) struct NativeItemWeights<'a>(pub(super) &'a NativeGameplayState);

#[path = "item_ref_admission/wheel_capacity.rs"]
mod wheel_capacity;

impl ItemWeightLookup for NativeItemWeights<'_> {
    fn generation_digest(&self) -> [u8; 32] {
        self.0.source_digest()
    }

    fn weight_of(&self, definition: &TypedDefinitionRef) -> Result<u32, ItemWeightRefused> {
        let facts = generation_item_facts(self.0, definition)
            .map_err(|_| ItemWeightRefused::DefinitionMismatch)?;
        if facts.stack == ItemStackClass::Unknown {
            return Err(ItemWeightRefused::DefinitionMismatch);
        }
        facts.weight.ok_or(ItemWeightRefused::Unknown)
    }
}

/// Inbox custody admits the pinned immovable Hireling lamp without widening
/// ordinary carried-item admission. Existing carried definitions keep their facts.
pub(super) struct NativeInboxItemWeights<'a> {
    native: &'a NativeGameplayState,
    premium: Option<&'a super::spell_premium_coordinator::SpellPremiumCoordinator>,
    imbuements: super::imbuement_clock::ImbuementAvailability,
}

impl<'a> NativeInboxItemWeights<'a> {
    pub(super) fn new(
        native: &'a NativeGameplayState,
        owner: &ComposedFreshAdmission<'a, '_, '_>,
    ) -> Self {
        Self {
            native,
            premium: owner.premium_coordinator,
            imbuements: owner.imbuement_availability(None),
        }
    }
}

impl ItemWeightLookup for NativeInboxItemWeights<'_> {
    fn generation_digest(&self) -> [u8; 32] {
        self.native.source_digest()
    }

    fn weight_of(&self, definition: &TypedDefinitionRef) -> Result<u32, ItemWeightRefused> {
        let facts = generation_inbox_item_facts(self.native, definition)
            .map_err(|_| ItemWeightRefused::DefinitionMismatch)?;
        if facts.stack == ItemStackClass::Unknown {
            return Err(ItemWeightRefused::DefinitionMismatch);
        }
        facts.weight.ok_or(ItemWeightRefused::Unknown)
    }

    fn imbuement_suspended(&self, occurrence: &str) -> bool {
        self.imbuements.is_suspended(occurrence)
    }

    fn wheel_premium_current(&self, account: [u8; 16]) -> bool {
        self.premium
            .is_some_and(|owner| owner.view(account).premium_gate().premium_current())
    }
}

/// The Channel half of a corpse take, decided before any durable call: the corpse is a live
/// binding and the entry an Item instance, and a dead actor takes nothing. Gives the corpse's
/// bound Item id and the entry id. An unbound corpse is refused as `AuthorityRejected`; no Item
/// id is ever derived for it.
fn corpse_for_take(
    runtime: &ChannelRuntimeV1,
    dead: bool,
    corpse: ItemKey,
    entry: ItemKey,
) -> Result<([u8; 16], [u8; 16]), CorpsePickupError> {
    let rejected = || CorpsePickupError::Transfer(ItemTransferError::AuthorityRejected);
    let ItemKey::Instance(entry_id) = entry else {
        return Err(rejected());
    };
    if dead {
        return Err(rejected());
    }
    let corpse = bound_corpse_for_key(runtime, corpse).ok_or_else(rejected)?;
    Ok((corpse.item.item_instance_id, entry_id))
}

/// Where the corpse of the take lies now. The loop Ground overlay places a player corpse; the
/// runtime has no projection of it, so only a creature corpse is read from the runtime again.
fn take_position(
    runtime: &ChannelRuntimeV1,
    dead: bool,
    corpse: ItemKey,
    entry: ItemKey,
    ids: ([u8; 16], [u8; 16]),
    player_corpse: Option<ActorPosition>,
) -> Result<ActorPosition, CorpsePickupError> {
    let rejected = || CorpsePickupError::Transfer(ItemTransferError::AuthorityRejected);
    if let Some(at) = player_corpse {
        return if dead { Err(rejected()) } else { Ok(at) };
    }
    if corpse_for_take(runtime, dead, corpse, entry)? != ids {
        return Err(rejected());
    }
    let at = bound_corpse_for_key(runtime, corpse)
        .ok_or_else(rejected)?
        .position;
    Ok(ActorPosition {
        x: at.x,
        y: at.y,
        floor: at.floor,
    })
}

#[cfg(test)]
tokio::task_local! {
    pub(super) static CORPSE_PICKUP_LANE_BARRIER:
        std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
}

/// MAP-ITEM-REF-1 Part B: command 9's corpse-entry TRANSFER into the main backpack, one durable
/// TRANSFER keyed by the command's CommandRef. A dead actor, an unbound corpse, a Channel content
/// pin of another generation or a session without an item fence is refused before any durable
/// write; an entry that is not in the corpse's durable contents is `SourceMismatch`. The facts of
/// the entry and of the equipped backpack are the pinned generation's ([`generation_item_facts`]).
pub(super) async fn take_corpse_entry(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    command: UseCommand,
    corpse: ItemKey,
    entry: ItemKey,
) -> Result<ItemTransferOutcome, CorpsePickupError> {
    use crate::interaction_chest_use::entry_chest;
    let rejected = || CorpsePickupError::Transfer(ItemTransferError::AuthorityRejected);
    if !admission
        .states
        .player_trades
        .physical(command.game_session_id, None)
    {
        return Err(rejected());
    }
    // A runtime-projected corpse keeps the ordinary path; only a player corpse
    // placed by the loop Ground overlay takes this branch.
    let player_corpse = match corpse {
        ItemKey::Instance(item) => player_corpse_position(admission, actor, item)
            .await
            .map(|at| (item, at)),
        _ => None,
    };
    let (corpse_id, entry_id, native) = {
        let runtime = admission.runtime.lock().await;
        let dead = admission.states.spell_states.lock().await.is_dead(actor);
        let (corpse, entry_id) = match (player_corpse, entry) {
            (Some((corpse, _)), ItemKey::Instance(entry)) if !dead => (corpse, entry),
            _ => corpse_for_take(&runtime, dead, corpse, entry)?,
        };
        pinned_index(&runtime, admission.active_generation).ok_or_else(rejected)?;
        let native = admission
            .active_generation
            .and_then(ActiveGeneration::native_gameplay)
            .ok_or_else(rejected)?;
        (corpse, entry_id, native)
    };
    let fence = command.item_fence.ok_or_else(rejected)?;
    // This loot commits by itself, so nobody may loot the corpse from memory meanwhile.
    let written = [corpse_id, entry_id];
    let Some(_corpse_write) = admission
        .states
        .corpse_write_when_saved(Corpses::These(&written))
        .await
    else {
        return Err(CorpsePickupError::Transfer(ItemTransferError::Unavailable(
            DurabilityError::RootNotReady,
        )));
    };
    let command_id = crate::foundation::CommandId::new(command.command_id)
        .map_err(|_| CorpsePickupError::Transfer(ItemTransferError::InvalidInput))?;
    let contents = admission
        .root
        .read_corpse_contents(admission.character, corpse_id)
        .await?
        .ok_or(CorpsePickupError::SourceMismatch)?;
    let source = contents
        .into_iter()
        .find(|candidate| candidate.item.item_instance_id == entry_id)
        .ok_or(CorpsePickupError::SourceMismatch)?;
    let item = generation_item_facts(native, &source.item.definition)
        .map_err(CorpsePickupError::Content)?;
    let backpack = match admission
        .root
        .read_character_backpack(admission.character, fence.character_id)
        .await?
    {
        Some(current) => Some(
            generation_item_facts(native, &current.backpack.definition)
                .map_err(CorpsePickupError::Content)?,
        ),
        None => None,
    };
    #[cfg(test)]
    if let Ok(barrier) = CORPSE_PICKUP_LANE_BARRIER.try_with(std::sync::Arc::clone) {
        barrier.0.notify_one();
        barrier.1.notified().await;
    }
    let checkout_permit = async || match admission.try_spell_lane_permit().await.checkout_outcome()
    {
        CheckoutOutcome::Acquired(permit) => Ok(permit),
        CheckoutOutcome::Busy(_) => Err(ItemTransferError::Unavailable(
            DurabilityError::RootNotReady,
        )),
        CheckoutOutcome::Failed(error) => Err(ItemTransferError::Unavailable(error)),
    };
    let session = command.game_session_id;
    let capture = |runtime: &ChannelRuntimeV1, states: &super::actor_spell::ChannelSpellStates| {
        let binding = runtime.binding();
        let target = take_position(
            runtime,
            states.is_dead(actor),
            corpse,
            entry,
            (corpse_id, entry_id),
            player_corpse.map(|(_, at)| at),
        )?;
        if pinned_index(runtime, admission.active_generation).is_none()
            || binding.runtime_scope() != fence.runtime_scope
            || binding.scope_generation() != fence.scope_ownership_generation
            || !states.current_cooldown_transport(actor, session, fence.connection_generation.get())
            || !runtime
                .unfenced_player_lease(actor, session)
                .is_ok_and(|lease| {
                    lease.is_none_or(|lease| {
                        lease.generation() == fence.character_lease_generation
                            && lease.character_id().as_bytes() == fence.character_id.as_bytes()
                    })
                })
        {
            return Err(rejected());
        }
        let snapshot = runtime.read_actor_position(actor).map_err(|_| rejected())?;
        let own = snapshot.position();
        if !super::item_view::corpse_open::within_reach(
            ActorPosition {
                x: own.x,
                y: own.y,
                floor: own.floor,
            },
            target,
        ) {
            return Err(CorpsePickupError::TooFar);
        }
        Ok((snapshot, target))
    };
    let expected = {
        let _lane = checkout_permit().await?;
        let (runtime, states) = admission.runtime_with_spell_states().await;
        capture(&runtime, &states)?
    };
    let weights = NativeItemWeights(native).for_pickup(admission, fence.game_session_id);
    let request = ItemTransferRequest {
        command: crate::foundation::CommandRef::new(command.game_session_id, command_id),
        source_item_instance_id: entry_id,
        weight_generation_digest: weights.generation_digest(),
        destination: ItemTransferDestination::MainBackpack,
        item,
        backpack,
        content_revision: entry_chest::CONTENT_REVISION.to_owned(),
        ruleset_revision: entry_chest::RULESET_REVISION.to_owned(),
        sim_revision: entry_chest::SIM_REVISION.to_owned(),
    };
    let mut candidate = admission
        .root
        .freeze_item_transfer(
            admission.character,
            admission.holder,
            fence,
            request,
            &weights,
        )
        .await?;
    let permit = checkout_permit().await?;
    {
        let (runtime, states) = admission.runtime_with_spell_states().await;
        if capture(&runtime, &states)? != expected
            || !admission.states.player_trades.physical(session, None)
        {
            return Err(rejected());
        }
    }
    Ok(admission
        .root
        .commit_item_transfer(
            &permit,
            admission.character,
            admission.holder,
            fence,
            &mut candidate,
            &weights,
        )
        .await?)
}

#[cfg(test)]
tokio::task_local! {
    pub(in crate::gameplay_transport) static USE_INVENTORY_CHECKOUT_PROBE:
        std::cell::Cell<Option<std::sync::Arc<super::composed_admission::HolderCheckoutProbe>>>;
}

impl ComposedFreshAdmission<'_, '_, '_> {
    /// The USE inventory read retries a contended holder instead of refusing the
    /// command. `outside_lane(false)` releases the caller's Channel spell lane
    /// before each holder wait and `outside_lane(true)` retakes and requalifies
    /// it after; a `false` answer ends the retry with the busy result.
    pub(super) async fn read_use_inventory(
        &self,
        fence: crate::durability::item_transfer::CurrentCharacterItemFence,
        mut outside_lane: impl AsyncFnMut(bool) -> bool,
    ) -> Result<
        std::sync::Arc<crate::durability::item_use::ItemUseInventory>,
        crate::durability::item_use::ItemUseError,
    > {
        #[cfg(test)]
        let probe = USE_INVENTORY_CHECKOUT_PROBE
            .try_with(std::cell::Cell::take)
            .ok()
            .flatten();
        #[cfg(test)]
        if let Some(probe) = &probe {
            probe.pause().await;
            // The probe contends this read, not the inventory that the first pass handed on.
            super::use_admission::forget_use_inventory();
        }
        let budget = super::AdmissionRetryBudget::for_command(self.root);
        loop {
            let result = self.use_inventory(fence).await;
            if !matches!(
                &result,
                Err(crate::durability::item_use::ItemUseError::Unavailable(error))
                    if error.is_holder_unavailable()
                        || matches!(error, crate::durability::DurabilityError::RootPassDeadlineExceeded)
            ) {
                return result;
            }
            #[cfg(test)]
            if matches!(&result, Err(crate::durability::item_use::ItemUseError::Unavailable(error)) if error.is_holder_unavailable())
                && let Some(probe) = &probe
            {
                probe.blocked();
            }
            if !outside_lane(false).await
                || !budget
                    .retries_unavailable(super::AdmissionRefusal::Unavailable)
                    .await
                || !outside_lane(true).await
            {
                return result;
            }
        }
    }
}

#[cfg(test)]
tokio::task_local! {
    pub(super) static BEFORE_CARRIED_INVENTORY_READ: std::cell::RefCell<Option<(
        std::sync::Arc<tokio::sync::Notify>,
        std::sync::Arc<tokio::sync::Notify>,
    )>>;
}

/// The first inventory of a session that played here before, from what memory holds. It makes
/// the runtime checks of [`observe_join_inventory`]. `None`: the stored rows decide.
pub(super) async fn join_inventory_from_memory(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    admitted: super::connection::AdmittedSession,
    view: &super::item_view::SessionItemView,
) -> Option<InventoryItems> {
    let session = admitted.game_session_id;
    let fence = admitted.item_fence.filter(|fence| {
        fence.game_session_id == session
            && fence.connection_generation.get() == admitted.continuity.connection_generation
    })?;
    let index = {
        let runtime = admission
            .root
            .without_holder_reservation(admission.runtime.lock())
            .await;
        if runtime.house_player_for_session(session).ok()?.is_some()
            || runtime.player_control_facts(actor, session).is_err()
            || runtime.binding().runtime_scope() != fence.runtime_scope
            || runtime.binding().scope_generation() != fence.scope_ownership_generation
        {
            return None;
        }
        pinned_index(&runtime, admission.active_generation)?
    };
    admission.joined_from_memory(&fence, index, view)
}

/// The newly admitted Channel carries an exact item fence. Use it for the
/// single-transaction snapshot; House and activity use their existing owners.
pub(super) async fn observe_join_inventory(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    admitted: super::connection::AdmittedSession,
    view: &super::item_view::SessionItemView,
) -> Option<InventoryItems> {
    use super::connection::AdmissionRefusal::{Rejected, Unavailable};
    let session = admitted.game_session_id;
    let fallback = || super::item_move::observe_inventory(admission, actor, session, view);
    let Some(fence) = admitted.item_fence else {
        return fallback().await;
    };
    if fence.game_session_id != session
        || fence.connection_generation.get() != admitted.continuity.connection_generation
    {
        #[cfg(test)]
        eprintln!("JOIN_INVENTORY refused: stale fence session or connection");
        return None;
    }
    if !matches!(
        fence.runtime_scope,
        crate::foundation::RuntimeScopeRefV1::Channel { .. }
    ) {
        return fallback().await;
    }
    let digest = {
        let runtime = admission
            .root
            .without_holder_reservation(admission.runtime.lock())
            .await;
        if runtime.house_player_for_session(session).ok()?.is_some() {
            drop(runtime);
            return fallback().await;
        }
        if runtime.player_control_facts(actor, session).is_err()
            || runtime.binding().runtime_scope() != fence.runtime_scope
            || runtime.binding().scope_generation() != fence.scope_ownership_generation
        {
            #[cfg(test)]
            eprintln!("JOIN_INVENTORY refused: runtime control or scope");
            return None;
        }
        pinned_index(&runtime, admission.active_generation)?;
        let digest = runtime.content_pin().server_artifact_digest();
        if view.equip_drop()
            && admission
                .active_generation?
                .native_gameplay()?
                .source_digest()
                != digest
        {
            #[cfg(test)]
            eprintln!("JOIN_INVENTORY refused: equip-drop source digest");
            return None;
        }
        digest
    };
    let (carried, equipment) = super::AdmissionRetryBudget::for_command(admission.root)
        .retry_unavailable(async || {
            // The picture of a joined session takes no lock and waits for no writer. Only the
            // layout of an old death needs the read that repairs it.
            let observed = admission
                .root
                .observe_carried_view(
                    admission.character,
                    admission.holder,
                    fence,
                    view.equip_drop().then_some(digest),
                )
                .await;
            match observed {
                Ok(Some(snapshot)) => return Ok(snapshot),
                Ok(None) => {}
                Err(crate::durability::item_use::ItemUseError::Unavailable(error)) => {
                    if super::transient_preparation(&error) {
                        return Err(Unavailable);
                    }
                    super::report_checkout_failure(&error);
                    return Err(Rejected);
                }
                Err(_) => return Err(Rejected),
            }
            match admission
                .root
                .checkout_initial_carried_view(
                    admission.character,
                    admission.holder,
                    fence,
                    view.equip_drop().then_some(digest),
                )
                .await
                .checkout_outcome()
            {
                CheckoutOutcome::Acquired(snapshot) => Ok(snapshot),
                CheckoutOutcome::Busy(_) => Err(Unavailable),
                CheckoutOutcome::Failed(
                    crate::durability::item_use::ItemUseError::Unavailable(error),
                ) if error.is_holder_unavailable() => Err(Unavailable),
                CheckoutOutcome::Failed(error) => {
                    #[cfg(test)]
                    eprintln!("JOIN_INVENTORY refused: checkout {error:?}");
                    if let crate::durability::item_use::ItemUseError::Unavailable(error) = &error {
                        super::report_checkout_failure(error);
                    }
                    Err(Rejected)
                }
            }
        })
        .await
        .ok()?;
    #[cfg(test)]
    eprintln!("JOIN_INVENTORY checkout acquired");
    let index = {
        let runtime = admission.runtime.lock().await;
        pinned_index(&runtime, admission.active_generation)?
    };
    let backpack = carried.into_backpack();
    let mut inventory = inventory_from_backpack(backpack.as_ref(), |definition| {
        definition_ref(index, definition)
    })?;
    #[cfg(test)]
    eprintln!("JOIN_INVENTORY backpack projected");
    if let Some(equipment) = equipment {
        inventory.equipment = super::equipment_move::equipment_view(admission, equipment).await?;
        #[cfg(test)]
        eprintln!("JOIN_INVENTORY equipment projected");
        if inventory.equipment.iter().any(|(_, worn)| {
            inventory
                .main_backpack
                .iter()
                .chain(&inventory.entries)
                .any(|entry| entry.key == worn.key)
        }) {
            return None;
        }
    }
    Some(inventory)
}

pub(super) async fn observe_character_inventory(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    game_session_id: GameSessionId,
) -> Option<InventoryItems> {
    use super::connection::AdmissionRefusal::{Rejected, Unavailable};
    use crate::durability::item_use::ItemUseError;
    // Without read connections these reads share the root's single holder with the node
    // cadence. A busy holder must not turn a valid join/resume into a missing inventory snapshot.
    let backpack = super::AdmissionRetryBudget::for_command(admission.root)
        .retry_unavailable(async || {
            let current = FreshAdmissionStore::from_root(admission.root.clone())
                .observe_current_session(game_session_id)
                .await
                .map_err(|error| match error {
                    error if super::transient_preparation(&error) => Unavailable,
                    _ => Rejected,
                })?;
            if current.session_state() != GameSessionState::Active
                || current.current_game_session_id() != game_session_id
            {
                return Err(Rejected);
            }
            let fence = super::item_fence_of(current).ok_or(Rejected)?;
            let in_house = admission
                .runtime
                .lock()
                .await
                .house_player_for_session(game_session_id)
                .map_err(|_| Rejected)?
                .is_some();
            if in_house {
                // Character-carried custody uses the existing current House
                // custody fence without adding a service ACL requirement.
                admission
                    .root
                    .read_house_carried_inventory(
                        admission.character,
                        admission.holder,
                        fence,
                        *admission.channel_id.as_bytes(),
                    )
                    .await
                    .map(crate::durability::item_use::ItemUseInventory::into_backpack)
                    .map_err(|error| match error {
                        error if super::transient_preparation(&error) => Unavailable,
                        _ => Rejected,
                    })
            } else {
                // Ordinary Channel and activity snapshots cross the current actor
                // fence before publishing inventory, including closed death bags.
                #[cfg(test)]
                if let Ok(Some((entered, proceed))) =
                    BEFORE_CARRIED_INVENTORY_READ.try_with(std::cell::RefCell::take)
                {
                    entered.notify_one();
                    proceed.notified().await;
                }
                let observed = admission
                    .root
                    .observe_carried_view(admission.character, admission.holder, fence, None)
                    .await;
                match observed {
                    Ok(Some((inventory, _))) => return Ok(inventory.into_backpack()),
                    // The layout of an old death: only the locked read repairs it.
                    Ok(None) => {}
                    Err(ItemUseError::Unavailable(error))
                        if super::transient_preparation(&error) =>
                    {
                        return Err(Unavailable);
                    }
                    Err(_) => return Err(Rejected),
                }
                admission
                    .root
                    .read_item_use_inventory(admission.character, admission.holder, fence)
                    .await
                    .map(crate::durability::item_use::ItemUseInventory::into_backpack)
                    .map_err(|error| match error {
                        ItemUseError::Unavailable(error)
                            if super::transient_preparation(&error) =>
                        {
                            Unavailable
                        }
                        _ => Rejected,
                    })
            }
        })
        .await
        .ok()?;
    let index = pinned_index(
        &*admission.runtime.lock().await,
        admission.active_generation,
    )?;
    inventory_from_backpack(backpack.as_ref(), |definition| {
        definition_ref(index, definition)
    })
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "item_ref_admission_tests.rs"]
mod tests;

fn log_corpse_observation_stale(
    stage: &str,
    actor_scope_generation: u64,
    scope_generation: u64,
    corpse_revision: Option<u64>,
) {
    let corpse_revision =
        corpse_revision.map_or_else(|| "none".to_owned(), |revision| revision.to_string());
    super::operator_event(&format!(
        "event=corpse_use_observation_stale stage={stage} actor_scope_generation={actor_scope_generation} scope_generation={scope_generation} corpse_revision={corpse_revision}"
    ));
}
