//! ITEM-LOOK-1 examination called by the connection's capability-28 LOOK arm.
//!
//! The composed authority refreshes durable item facts and current runtime visibility
//! before examination. Handles alone never establish an item's continued availability.

use crate::content::ActiveGeneration;
use crate::content::ReferenceItemField::Known;
use crate::content::item_ref::ItemDefinitionIndex;
use crate::content::native_gameplay::{ItemProfileRecord, QualifiedItemPolicy};
use crate::durability::DurabilityError;
use crate::durability::inspection::ItemMetadata;
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::item_transfer::{CurrentCharacterItemFence, ItemTransferError};
use crate::foundation::{
    ChannelRuntimeV1, ExactActorRef, GameSessionId, RuntimeScopeRefV1, VisibleRuntimeCorpse,
};
use crate::gameplay_transport::host::{ItemsHost, ItemsOwner};
use crate::gameplay_transport::inspection::{imbuement_description, tier_description};
use crate::map::view;
use crate::map::view::{MapEntryKey, MapFacts};
use crate::spell::{Carrier, ManaCost, SpellBook, Vocation};
use oteryn_gameplay_dispatch_core::gameplay_transport::item_look::{
    LookReply, Looked, RuntimeLook, actor_position, bounded_text, in_view, look_text,
    runtime_look_creature, typed_definition,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::pinned_index;
use oteryn_gameplay_dispatch_core::gameplay_transport::item_use::SAVED_BEFORE_COMMAND;
use oteryn_gameplay_dispatch_core::gameplay_transport::item_use::from_memory::Remembered;
use oteryn_gameplay_dispatch_core::gameplay_transport::item_view::{
    ItemKey, SessionItemView, ViewItem,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::kill_reward::loot_notice::with_sourced_plural;
use oteryn_gameplay_items::look::{LiveItem, scenery_text};
use oteryn_protocol_oteryn::item_look::{
    ItemLookRefusal, ItemLookResult, MAX_ITEM_LOOK_TEXT_BYTES,
};
use oteryn_protocol_oteryn::item_view::ItemHandle;
use oteryn_protocol_oteryn::world_spatial::ActorPosition;
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use std::num::NonZeroU32;

#[cfg(any(test, feature = "test-support"))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ItemLookOutcome {
    Text(String),
    /// The same refusal for hidden, missing, stale, mismatched or unadmitted targets.
    Unavailable,
}

/// Fresh facts from the item owner; `item.key`, count and definition must belong to
/// the same observation. No instance identities or definition keys go on the wire.
pub struct ObservedLookItem<'a> {
    pub item: ViewItem,
    pub definition: &'a TypedDefinitionRef,
    /// Canary Chebyshev distance, plus 15 across floors; carried items use -1.
    pub look_distance: i32,
}

#[cfg(any(test, feature = "test-support"))]
pub fn examine_observed_item(
    runtime: &ChannelRuntimeV1,
    generation: Option<&ActiveGeneration>,
    views: &SessionItemView,
    target: ItemHandle,
    observed: Option<ObservedLookItem<'_>>,
) -> ItemLookOutcome {
    match describe_observed_item(runtime, generation, views, target, observed) {
        Some(LookReply {
            result: ItemLookResult::Text(text),
            ..
        }) => ItemLookOutcome::Text(text),
        _ => ItemLookOutcome::Unavailable,
    }
}

pub fn describe_observed_item(
    runtime: &ChannelRuntimeV1,
    generation: Option<&ActiveGeneration>,
    views: &SessionItemView,
    target: ItemHandle,
    observed: Option<ObservedLookItem<'_>>,
) -> Option<LookReply> {
    describe_live_item(runtime, generation, views, target, observed, None)
}

fn describe_live_item(
    runtime: &ChannelRuntimeV1,
    generation: Option<&ActiveGeneration>,
    views: &SessionItemView,
    target: ItemHandle,
    observed: Option<ObservedLookItem<'_>>,
    live: Option<&LiveItem>,
) -> Option<LookReply> {
    // A surviving content pin does not override locally known owner retirement.
    // This denial is not proof of current DB/session authority or fresh visibility.
    if runtime.owner_fence().is_err() {
        return None;
    }
    let key = views.resolve(target)?;
    let observed = observed.filter(|observed| observed.item.key == key)?;
    let generation = generation?;
    let pin = runtime.content_pin();
    if pin.world_id() != generation.identity().world_id()
        || pin.activation_sequence() != generation.activation_sequence()
    {
        return None;
    }
    let index = pinned_index(runtime, Some(generation))?;
    let definition = observed.definition;
    if index.definition_ref(
        &definition.family,
        &definition.production_key,
        &definition.revision_ref,
    ) != Some(observed.item.item_definition_ref)
    {
        return None;
    }
    let policy = generation
        .native_gameplay()?
        .item_policy(&definition.production_key, &definition.revision_ref)?;
    examine_live_item(policy, observed, live)
}

fn donor_item_id(production_key: &str) -> Option<u16> {
    production_key
        .strip_prefix("oteryn:item.tibia.i")
        .and_then(|id| id.parse().ok())
}

pub fn examine_qualified_item(
    policy: QualifiedItemPolicy<'_>,
    observed: ObservedLookItem<'_>,
) -> Option<LookReply> {
    examine_live_item(policy, observed, None)
}

fn examine_live_item(
    policy: QualifiedItemPolicy<'_>,
    observed: ObservedLookItem<'_>,
    live: Option<&LiveItem>,
) -> Option<LookReply> {
    let record = policy.record();
    let expected = observed.definition;
    let actual = &record.production_definition;
    if !record.admission.materializable
        || actual.family != expected.family
        || actual.production_key != expected.production_key
        || actual.revision_ref != expected.revision_ref
    {
        return None;
    }
    let id = donor_item_id(&expected.production_key);
    match live {
        Some(live) => oteryn_gameplay_items::look::describe_live_item(
            &record.semantics,
            observed.item.count,
            observed.look_distance,
            id,
            live,
        ),
        None => oteryn_gameplay_items::look::describe_item_of(
            &record.semantics,
            observed.item.count,
            observed.look_distance,
            id,
        ),
    }
    .map(|mut look| {
        look.text = with_sourced_plural(
            look.text,
            &expected.production_key,
            observed.item.count.get(),
        );
        LookReply::described(look)
    })
}

/// Whether an instance of this definition can differ from the definition's own look text.
fn has_live_facts(record: &ItemProfileRecord, distance: i32) -> bool {
    let semantics = &record.semantics;
    record.authoring.forge.is_some()
        || matches!(&semantics.charges, Known(charges) if matches!(charges.count, Known(_)))
        || matches!(&semantics.temporal, Known(temporal) if matches!(temporal.duration, Known(_)))
        || matches!(&semantics.imbuement, Known(imbuement) if matches!(imbuement.slot_count, Known(slots) if slots != 0))
        || distance <= 1 && matches!(semantics.container, Known(_))
}

fn live_item(
    record: &ItemProfileRecord,
    metadata: &ItemMetadata,
    unit_weight: impl Fn(&TypedDefinitionRef) -> Option<u32>,
) -> LiveItem {
    let imbuements = metadata.imbuements.iter().map(|row| {
        let tier = match row.tier {
            1 => "Basic",
            2 => "Intricate",
            3 => "Powerful",
            _ => return None,
        };
        let (name, _) = imbuement_description(row.category.checked_add(1)?, row.tier)?;
        Some((row.slot, format!("{tier} {name}"), row.remaining_ms))
    });
    // The contents hold the container itself; one unknown weight keeps the container's own.
    let weight = matches!(record.semantics.container, Known(_)).then(|| {
        metadata
            .contents
            .iter()
            .try_fold(0_u64, |total, (item, count)| {
                let weight = u64::from(unit_weight(item)?).checked_mul(u64::from(*count))?;
                total.checked_add(weight)
            })
    });
    LiveItem {
        key_number: None,
        charges: metadata.charges,
        remaining_ms: metadata.remaining_ms,
        imbuements: imbuements.collect(),
        classification: record
            .authoring
            .forge
            .as_ref()
            .filter(|forge| forge.classification != 0)
            .map(|forge| {
                (
                    forge.classification,
                    tier_description(record, metadata.tier),
                )
            }),
        weight: weight.flatten().filter(|weight| *weight != 0),
    }
}

/// The live facts of an observed item, from one snapshot of the read connections. They only add
/// to the look: without them the definition describes the item, and the writer is never taken.
async fn read_live_item(
    admission: &ItemsOwner<'_, '_, '_, '_, impl ItemsHost>,
    session: GameSessionId,
    key: ItemKey,
    definition: &TypedDefinitionRef,
    count: u32,
    distance: i32,
) -> Option<LiveItem> {
    let ItemKey::Instance(instance) = key else {
        return None;
    };
    let native = admission.active_generation?.native_gameplay()?;
    let policy =
        |item: &TypedDefinitionRef| native.item_policy(&item.production_key, &item.revision_ref);
    let qualified = policy(definition)?;
    let record = qualified.record();
    if !has_live_facts(record, distance)
        || !admission.root.has_read_connections()
        || !admission.saved_for_a_look(session).await
    {
        return None;
    }
    let metadata = admission
        .root
        .read_inspection_metadata(admission.character, admission.world_id, instance)
        .await
        .ok()??;
    if metadata.definition != *definition || metadata.quantity != count {
        return None;
    }
    Some(live_item(record, &metadata, |item| {
        match &policy(item)?.record().semantics.physical {
            Known(physical) => match physical.weight {
                Known(weight) => Some(weight),
                _ => None,
            },
            _ => None,
        }
    }))
}

pub fn is_readable_document(
    generation: Option<&ActiveGeneration>,
    definition: &TypedDefinitionRef,
) -> bool {
    // Stamping keeps the letter's inscription even when the stamped profile omits a read limit.
    definition.production_key == oteryn_gameplay_items::mail::STAMPED_LETTER_KEY
        || (definition.family == "Item"
            && LOOK_ITEMS.readable_documents.contains(&(
                definition.production_key.as_str(),
                definition.revision_ref.as_str(),
            )))
        || generation
            .and_then(ActiveGeneration::native_gameplay)
            .and_then(|native| native.item_policy(&definition.production_key, &definition.revision_ref))
            .is_some_and(|policy| {
                matches!(
                    &policy.record().semantics.readable_writeable,
                    Known(profile) if profile.readable == Known(true) || profile.distance_read == Known(true)
                )
            })
}

/// Crystal spellbook.lua:54.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ItemLookContent {
    #[serde(rename = "source")]
    pub _source: &'static str,
    pub readable_documents: Vec<(&'static str, &'static str)>,
    pub inscribed_items: [&'static str; 3],
    // Item, difficulty and the period after the inscription.
    pub arena_goblets: [(&'static str, &'static str, &'static str); 3],
    pub spellbook_item_ids: [u16; 19],
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static LOOK_ITEMS: std::sync::LazyLock<ItemLookContent> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../../../content/items/spellbooks.json"))
        .expect("invalid item look content")
});

#[test]
pub fn item_look_content_invariants() {
    assert_eq!(LOOK_ITEMS.arena_goblets.len(), 3);
    assert!(LOOK_ITEMS.arena_goblets.windows(2).all(|w| w[0].0 < w[1].0));
    assert_eq!(LOOK_ITEMS.inscribed_items.len(), 3);
    assert!(LOOK_ITEMS.inscribed_items.windows(2).all(|w| w[0] < w[1]));
    assert_eq!(LOOK_ITEMS.spellbook_item_ids.len(), 19);
    assert!(
        LOOK_ITEMS
            .spellbook_item_ids
            .iter()
            .enumerate()
            .all(|(i, row)| !LOOK_ITEMS.spellbook_item_ids[..i]
                .iter()
                .any(|prior| prior == row))
    );
}

pub static SPELLBOOK_ITEM_IDS: std::sync::LazyLock<&[u16]> =
    std::sync::LazyLock::new(|| &LOOK_ITEMS.spellbook_item_ids);

pub fn is_spellbook(production_key: &str) -> bool {
    production_key
        .strip_prefix("oteryn:item.tibia.i")
        .and_then(|id| id.parse::<u16>().ok())
        .is_some_and(|id| SPELLBOOK_ITEM_IDS.contains(&id))
}

// Canary Game::playerLookAt, game.cpp:6380-6387. Floor differences never reject a
// visible look, but they make it far for the description's near-only fields.
pub fn look_distance(actor: ActorPosition, target: ActorPosition) -> i32 {
    let distance = actor.x.abs_diff(target.x).max(actor.y.abs_diff(target.y));
    i32::try_from(distance)
        .unwrap_or(i32::MAX)
        .saturating_add(if actor.floor == target.floor { 0 } else { 15 })
}

pub fn vocation_name(vocation: Vocation) -> &'static str {
    match vocation {
        Vocation::None => "no vocation",
        Vocation::Druid => "druid",
        Vocation::ElderDruid => "elder druid",
        Vocation::Sorcerer => "sorcerer",
        Vocation::MasterSorcerer => "master sorcerer",
        Vocation::Knight => "knight",
        Vocation::EliteKnight => "elite knight",
        Vocation::Paladin => "paladin",
        Vocation::RoyalPaladin => "royal paladin",
        Vocation::Monk => "monk",
        Vocation::ExaltedMonk => "exalted monk",
    }
}

/// The generation identity is immutable for a runtime's lifetime; copy only the binding
/// needed to detect a runtime replacement while durable owner facts are being read.
pub fn content_generation(runtime: &ChannelRuntimeV1) -> (u64, [u8; 32]) {
    (
        runtime.content_pin().activation_sequence(),
        runtime.content_pin().server_artifact_digest(),
    )
}

/// The corpse binding and spatial predicate must survive the durable contents read.
pub fn corpse_for_look(
    runtime: &mut ChannelRuntimeV1,
    actor: ExactActorRef,
    corpse_key: ItemKey,
    entry: bool,
) -> Result<VisibleRuntimeCorpse, ItemLookRefusal> {
    let position = actor_position(runtime, actor).ok_or(ItemLookRefusal::NotAvailable)?;
    let refusal = if entry {
        ItemLookRefusal::NotReachable
    } else {
        ItemLookRefusal::NotVisible
    };
    let corpse =
        crate::gameplay_transport::item_ref_admission::bound_corpse_for_key(runtime, corpse_key)
            .ok_or(refusal)?;
    let target = ActorPosition {
        x: corpse.position.x,
        y: corpse.position.y,
        floor: corpse.position.floor,
    };
    if if entry {
        oteryn_gameplay_dispatch_core::gameplay_transport::item_view::corpse_open::within_reach(
            position, target,
        )
    } else {
        in_view(position, target)
    } {
        Ok(corpse)
    } else {
        Err(refusal)
    }
}

pub async fn look_item(
    admission: &ItemsOwner<'_, '_, '_, '_, impl ItemsHost>,
    actor: ExactActorRef,
    session: GameSessionId,
    fence: Option<CurrentCharacterItemFence>,
    views: &SessionItemView,
    target: ItemHandle,
) -> LookReply {
    let budget =
        oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget::for_command(
            admission.root,
        );
    loop {
        let (observed, busy) =
            oteryn_gameplay_dispatch_core::gameplay_transport::observe_parking(Box::pin(
                observe_look_item(admission, actor, session, fence, views, target),
            ))
            .await;
        // A busy holder says nothing about the item: look again before answering.
        let contended = match &observed {
            Ok(_) => false,
            Err(ItemObservationError::HolderBusy) => true,
            Err(ItemObservationError::Refused(_)) => busy.is_some(),
        };
        if contended
            && budget
                .retries_unavailable(oteryn_gameplay_dispatch_core::gameplay_transport::connection::AdmissionRefusal::Unavailable)
                .await
        {
            continue;
        }
        if let Some(busy) = busy {
            oteryn_gameplay_dispatch_core::gameplay_transport::flag_busy(busy);
        }
        return observed
            .unwrap_or_else(|error| LookReply::plain(ItemLookResult::Refused(error.into())));
    }
}

#[derive(Debug)]
pub enum ItemObservationError {
    Refused(ItemLookRefusal),
    HolderBusy,
}

impl ItemObservationError {
    pub fn carried_read(error: DurabilityError) -> Self {
        match error {
            error if error.is_holder_unavailable() => Self::HolderBusy,
            _ => Self::Refused(ItemLookRefusal::NotAvailable),
        }
    }

    pub fn corpse_read(error: ItemTransferError) -> Self {
        match error {
            ItemTransferError::Unavailable(error) => Self::carried_read(error),
            _ => Self::Refused(ItemLookRefusal::NotAvailable),
        }
    }
}

impl From<ItemLookRefusal> for ItemObservationError {
    fn from(refusal: ItemLookRefusal) -> Self {
        Self::Refused(refusal)
    }
}

impl From<ItemObservationError> for ItemLookRefusal {
    fn from(error: ItemObservationError) -> Self {
        match error {
            ItemObservationError::Refused(refusal) => refusal,
            ItemObservationError::HolderBusy => Self::NotAvailable,
        }
    }
}

pub async fn observe_item(
    admission: &ItemsOwner<'_, '_, '_, '_, impl ItemsHost>,
    actor: ExactActorRef,
    session: GameSessionId,
    fence: Option<CurrentCharacterItemFence>,
    views: &SessionItemView,
    target: ItemHandle,
) -> Result<(TypedDefinitionRef, u32, i32), ItemObservationError> {
    let unavailable = ItemLookRefusal::NotAvailable;
    let key = views.resolve(target).ok_or(unavailable)?;
    let pin = content_generation(
        &*admission
            .root
            .without_holder_reservation(admission.runtime.lock())
            .await,
    );
    let corpse_key = views
        .open_corpse_of(&key)
        .or_else(|| matches!(key, ItemKey::Entity(_)).then_some(key));
    let corpse = if let Some(corpse_key) = corpse_key {
        Some(corpse_for_look(
            &mut *admission
                .root
                .without_holder_reservation(admission.runtime.lock())
                .await,
            actor,
            corpse_key,
            key != corpse_key,
        )?)
    } else {
        None
    };
    let (definition, count, mut distance) = match key {
        ItemKey::Inbox | ItemKey::InboxEntry(_) | ItemKey::BrowseField { .. } => {
            return Err(unavailable.into());
        }
        ItemKey::Entity(_) => {
            let corpse = corpse.as_ref().ok_or(unavailable)?;
            (
                TypedDefinitionRef {
                    family: corpse.item.family.clone(),
                    production_key: corpse.item.production_key.clone(),
                    revision_ref: corpse.item.revision_ref.clone(),
                },
                1,
                -1,
            )
        }
        ItemKey::Instance(instance) => {
            if let Some(slot) = views.equipped_slot(&key) {
                if !admission.saved_for_a_look(session).await {
                    return Err(ItemObservationError::HolderBusy);
                }
                let equipment = admission
                    .host
                    .worn_equipment(actor, session)
                    .await
                    .ok_or(unavailable)?;
                let item = equipment
                    .items
                    .into_iter()
                    .find(|item| {
                        item.item_instance_id == instance
                            && oteryn_protocol_oteryn::item_view::wire_slot(item.slot) == Some(slot)
                    })
                    .ok_or(unavailable)?;
                (item.definition, item.quantity, -1)
            } else if let Some(corpse) = &corpse {
                let contents = admission
                    .read_shown_corpse(corpse.item.item_instance_id)
                    .await
                    .map_err(ItemObservationError::corpse_read)?
                    .ok_or(unavailable)?;
                let entry = contents
                    .into_iter()
                    .find(|entry| entry.item.item_instance_id == instance)
                    .ok_or(unavailable)?;
                (entry.item.definition, entry.item.quantity, -1)
            } else {
                // What the player did a moment ago may not be saved, so memory comes first.
                let remembered = match &fence {
                    Some(fence) => tokio::time::timeout(
                        SAVED_BEFORE_COMMAND,
                        admission.remembered_container(fence, instance),
                    )
                    .await
                    .unwrap_or(Remembered::Behind),
                    None => Remembered::Stored,
                };
                // This fenced owner read admits only the Character's carried tree, including
                // the main backpack. A handle may instead name a durable Ground item, which
                // needs no carried-item fence: without one the look goes straight to the map.
                let read = match (remembered, fence) {
                    (Remembered::Known(read), _) => Some(read),
                    (Remembered::Behind, _) => return Err(ItemObservationError::HolderBusy),
                    (Remembered::Stored, Some(fence)) => admission
                        .root
                        .read_item_loop_container(admission.character, fence.character_id, instance)
                        .await
                        .map_err(ItemObservationError::carried_read)?,
                    (Remembered::Stored, None) => None,
                };
                match read {
                    Some(read) => (read.container.definition, read.container.quantity, -1),
                    None => observe_map_look(admission, actor, key).await?,
                }
            }
        }
        ItemKey::MapBase { .. } | ItemKey::MapAdded(_) => {
            observe_map_look(admission, actor, key).await?
        }
    };
    let mut runtime = admission
        .root
        .without_holder_reservation(admission.runtime.lock())
        .await;
    if content_generation(&runtime) != pin {
        return Err(unavailable.into());
    }
    let position = actor_position(&mut runtime, actor).ok_or(unavailable)?;
    if let (Some(corpse_key), Some(previous)) = (corpse_key, corpse) {
        let current = corpse_for_look(&mut runtime, actor, corpse_key, key != corpse_key)?;
        if current.item != previous.item {
            return Err(unavailable.into());
        }
        distance = look_distance(
            position,
            ActorPosition {
                x: current.position.x,
                y: current.position.y,
                floor: current.position.floor,
            },
        );
    }
    Ok((definition, count, distance))
}

pub async fn observe_look_item(
    admission: &ItemsOwner<'_, '_, '_, '_, impl ItemsHost>,
    actor: ExactActorRef,
    session: GameSessionId,
    fence: Option<CurrentCharacterItemFence>,
    views: &SessionItemView,
    target: ItemHandle,
) -> Result<LookReply, ItemObservationError> {
    use oteryn_gameplay_items::item_ref_admission::definition_ref;
    let unavailable = ItemLookRefusal::NotAvailable;
    let key = views.resolve(target).ok_or(unavailable)?;
    let (definition, count, distance) =
        observe_item(admission, actor, session, fence, views, target).await?;
    let mut live = read_live_item(admission, session, key, &definition, count, distance).await;
    // The item may have left the player's reach during the read.
    if live.is_some()
        && observe_item(admission, actor, session, fence, views, target).await?
            != (definition.clone(), count, distance)
    {
        live = None;
    }
    // The number of a carried key is in the memory copy of the carried items.
    if distance < 0
        && let ItemKey::Instance(instance) = key
        && let Some(carried) = admission
            .remembered_session(session)
            .and_then(|(journal, session)| journal.carried(session))
        && let Some((_, number)) = carried.keys.iter().find(|(item, _)| *item == instance)
    {
        live.get_or_insert_default().key_number = Some(*number);
    }
    // The clock of a worn item runs in memory.
    if views.equipped_slot(&key).is_some()
        && let ItemKey::Instance(instance) = key
        && let Some(left) = admission.worn_time_left(session, instance)
    {
        live.get_or_insert_default().remaining_ms = Some(left);
    }
    let runtime = admission
        .root
        .without_holder_reservation(admission.runtime.lock())
        .await;
    let index = pinned_index(&runtime, admission.active_generation).ok_or(unavailable)?;
    let observed = ObservedLookItem {
        item: ViewItem {
            appearance_id:
                oteryn_gameplay_dispatch_core::gameplay_transport::item_view::appearance_of(
                    &definition,
                ),
            key,
            item_definition_ref: definition_ref(index, &definition).ok_or(unavailable)?,
            count: NonZeroU32::new(count).ok_or(unavailable)?,
            sub_type: 0,
        },
        definition: &definition,
        look_distance: distance,
    };
    let mut ordinary = describe_live_item(
        &runtime,
        admission.active_generation,
        views,
        target,
        Some(observed),
        live.as_ref(),
    )
    .ok_or(unavailable)?;
    // Prove the same scope owner and actor before a durable text read and before replying.
    let owner_is_current = |runtime: &ChannelRuntimeV1, fence: CurrentCharacterItemFence| {
        let binding = runtime.binding();
        fence.game_session_id == session
            && fence.runtime_scope == binding.runtime_scope()
            && fence.scope_ownership_generation == binding.scope_generation()
            && runtime.owner_fence().is_ok()
            && runtime
                .player_control_facts(actor, session)
                .is_ok_and(|facts| facts.control_loss.is_none())
    };
    if let ItemKey::MapAdded(id) = key
        && let Some((appearance, x, y, z)) =
            oteryn_gameplay_items::event_planting::world_change_item_source(id)
        && let Ok(callbacks) = oteryn_gameplay_quests::quest::lightbearer::callbacks()
        && let Some(index) = callbacks.iter().find_map(|callback| {
            use oteryn_gameplay_quests::quest::lightbearer::Action;
            use oteryn_gameplay_quests::quest::lightbearer::action;
            let position = callback.selector.position?;
            match action(&callback.key) {
                Some(Action::Basin(index))
                    if callback.selector.appearance == Some(appearance)
                        && (position.x, position.y, position.floor.unsigned_abs()) == (x, y, z) =>
                {
                    Some(index)
                }
                _ => None,
            }
        })
    {
        let world = runtime.binding().runtime_scope().world_id();
        drop(runtime);
        let Ok(Some(ms)) = admission
            .root
            .timed_world_object_remaining_ms(
                world,
                oteryn_gameplay_quests::quest::lightbearer::EVENT,
                index,
            )
            .await
        else {
            return Ok(ordinary);
        };
        let minutes = (ms + 59_999) / 60_000;
        return Ok(LookReply::plain(ItemLookResult::Text(bounded_text(
            format!(
                "You see a Lightbringer's Basin. It will burn for another {}h {}m.",
                minutes / 60,
                minutes % 60,
            ),
        ))));
    }
    // Crystal svargrond_arena.lua:175-190 and item.cpp:3265-3269.
    let arena_difficulty = LOOK_ITEMS
        .arena_goblets
        .iter()
        .find(|row| row.0 == definition.production_key)
        .map(|row| (row.1, row.2));
    if let ItemKey::Instance(instance) = key
        && (arena_difficulty.is_some()
            || LOOK_ITEMS
                .inscribed_items
                .contains(&definition.production_key.as_str()))
    {
        let item_fence = fence
            .filter(|fence| owner_is_current(&runtime, *fence))
            .ok_or(unavailable)?;
        let pin = content_generation(&runtime);
        drop(runtime);
        if !admission.saved_for_a_look(session).await {
            return Err(ItemObservationError::HolderBusy);
        }
        let inscription = admission
            .root
            .read_authored_item_text(
                admission.character,
                admission.holder,
                item_fence,
                instance,
                &definition,
            )
            .await
            .map_err(ItemObservationError::carried_read)?;
        let current = observe_item(admission, actor, session, fence, views, target).await?;
        let runtime = admission
            .root
            .without_holder_reservation(admission.runtime.lock())
            .await;
        if current != (definition, count, distance)
            || content_generation(&runtime) != pin
            || !owner_is_current(&runtime, item_fence)
        {
            return Err(unavailable.into());
        }
        if let Some(inscription) = inscription {
            let description = if let Some((difficulty, period)) = arena_difficulty
                && let Some(name) = inscription
                    .strip_prefix("Awarded to ")
                    .and_then(|name| name.strip_suffix('.'))
            {
                format!(
                    "It is given to the courageous victor of the barbarian arena in {difficulty} difficulty. Awarded to {name}{period}"
                )
            } else {
                inscription
            };
            ordinary.append_private_text(&description);
        }
        return Ok(ordinary);
    }
    if definition.production_key == crate::durability::npc_marriage::ENGRAVED
        && distance <= 4
        && let ItemKey::Instance(instance) = key
    {
        drop(runtime);
        let inscription = admission
            .root
            .read_marriage_inscription(
                admission.character,
                *admission.world_id.as_bytes(),
                instance,
            )
            .await
            .map_err(ItemObservationError::carried_read)?;
        if let Some(inscription) = inscription {
            let (current, _, current_distance) =
                observe_item(admission, actor, session, fence, views, target).await?;
            if current != definition || current_distance > 4 {
                return Err(unavailable.into());
            }
            ordinary.append_private_text(&inscription);
        }
        return Ok(ordinary);
    }
    if is_spellbook(&definition.production_key) {
        // The runtime and spell-state locks preserve the Channel owner's established order. The
        // state lookup rechecks the exact actor/session binding, so reconnect cannot expose a
        // previous incarnation's vocation-filtered list.
        let states = admission.states.spell_states.lock().await;
        let state = states.get(&runtime, actor, session).ok_or(unavailable)?;
        let list = spellbook_text(admission.spells, state.character_facts().vocation)
            .ok_or(unavailable)?;
        // The spells follow the ordinary description (name, defence, weight), as Crystal keeps
        // both: LOOK describes the item and `spellbook.lua` lists the spells.
        if let ItemLookResult::Text(text) = &ordinary.result
            && text.len() + 1 + list.len() <= MAX_ITEM_LOOK_TEXT_BYTES
        {
            ordinary.append_private_text(&list);
        }
        return Ok(ordinary);
    }
    // A House resident's item fence names the House Instance while this runtime is bound to
    // its origin Channel; the live House custody proves that owner instead.
    let carried_owner = |runtime: &ChannelRuntimeV1, fence: CurrentCharacterItemFence| {
        if owner_is_current(runtime, fence) {
            return Some(None);
        }
        let state = runtime.house_actor_state(actor, session).ok()?;
        (fence.game_session_id == session
            && matches!(fence.runtime_scope, RuntimeScopeRefV1::Instance { .. })
            && state.scope == fence.runtime_scope
            && state.generation == fence.scope_ownership_generation
            && state.lease.character_id().as_bytes() == fence.character_id.as_bytes()
            && state.lease.generation() == fence.character_lease_generation
            && runtime.owner_fence().is_ok())
        .then_some(Some(*admission.channel_id.as_bytes()))
    };
    // Only equipped items and the carried tree get a negative LOOK distance. The durable text is
    // an addition: when its owner cannot be proven the ordinary description is the reply.
    if distance < 0
        && let ItemKey::Instance(instance) = key
        && is_readable_document(admission.active_generation, &definition)
        && let ItemLookResult::Text(text) = &ordinary.result
        && let Some(item_fence) = fence
        && let Some(origin) = carried_owner(&runtime, item_fence)
    {
        let shown = text.len();
        let pin = content_generation(&runtime);
        drop(runtime);
        if !admission.saved_for_a_look(session).await {
            return Err(ItemObservationError::HolderBusy);
        }
        let Ok(Some((current_definition, inscription))) = admission
            .root
            .read_carried_item_text(
                admission.character,
                admission.holder,
                item_fence,
                origin,
                instance,
            )
            .await
        else {
            return Ok(ordinary);
        };
        let runtime = admission
            .root
            .without_holder_reservation(admission.runtime.lock())
            .await;
        if current_definition != definition
            || content_generation(&runtime) != pin
            || carried_owner(&runtime, item_fence) != Some(origin)
        {
            return Ok(ordinary);
        }
        let reading = format!("You read: {}", inscription.text);
        // The private text follows one separator; an inscription that would not fit is omitted.
        if !inscription.text.is_empty() && shown + 1 + reading.len() <= MAX_ITEM_LOOK_TEXT_BYTES {
            ordinary.append_private_text(&reading);
        }
    }
    Ok(ordinary)
}

/// LOOK serves every donor spellbook id with Crystal `spellbook.lua` instant spells for the
/// current vocation, grouped and sorted by required level, with percentage mana replacing the
/// fixed mana field. Oteryn has no instant-spell magic-level requirement; runes are excluded.
pub fn spellbook_text(book: &SpellBook, vocation: Vocation) -> Option<String> {
    let mut spells: Vec<_> = book
        .spells
        .iter()
        .enumerate()
        .filter(|(index, spell)| {
            !book.inactive_aliases.contains(index)
                && spell.vocations.contains(&vocation)
                && spell.level > 0
                && matches!(spell.carrier, Carrier::Instant { .. })
        })
        .map(|(_, spell)| spell)
        .collect();
    spells.sort_by_key(|spell| spell.level);
    if spells.is_empty() {
        return Some("\n".to_owned());
    }
    let mut text = String::new();
    let mut previous = None;
    for spell in spells {
        if previous != Some(spell.level) {
            if previous.is_some() {
                text.push('\n');
            }
            text.push_str(&format!("Spells for Level {}\n", spell.level));
            previous = Some(spell.level);
        }
        let Carrier::Instant { words, .. } = &spell.carrier else {
            unreachable!("filtered above")
        };
        let mana = match spell.mana {
            ManaCost::Fixed(mana) => mana.to_string(),
            ManaCost::PercentOfMaximum(percent) => format!("{percent}%"),
        };
        text.push_str(&format!("  {words} - {} : {mana}\n", spell.name));
    }
    // Crystal appends the separator before its (currently empty in Oteryn) magic-level group.
    text.push('\n');
    (text.len() <= MAX_ITEM_LOOK_TEXT_BYTES).then_some(text)
}

/// Read-only placement admission: exact bundle target, current revision, visible composed
/// base entry and known definition. Never passes through materializable handle admission.
pub fn examine_world_object<F: MapFacts>(
    source: &oteryn_gameplay_dispatch_core::gameplay_transport::world_map::MapViewSource<'_, F>,
    at: ActorPosition,
    target: &oteryn_protocol_oteryn::world_object::WorldObjectTarget,
    generation: &ActiveGeneration,
    index: &ItemDefinitionIndex,
) -> Result<LookReply, ItemLookRefusal> {
    use oteryn_protocol_oteryn::world_map::MapDefinition;
    let unavailable = ItemLookRefusal::NotAvailable;
    let resolved =
        oteryn_gameplay_dispatch_core::gameplay_transport::world_map::resolve_map_target(
            source,
            target,
            |_| None::<()>,
        )
        .map_err(|_| unavailable)?;
    let position = ActorPosition {
        x: i32::from(resolved.pos.x),
        y: i32::from(resolved.pos.y),
        floor: i16::from(resolved.pos.floor),
    };
    if !in_view(at, position) {
        return Err(ItemLookRefusal::NotVisible);
    }
    let tile = view::compose_tile(source.overlay, source.facts, resolved.pos)
        .map_err(|_| unavailable)?
        .ok_or(unavailable)?;
    let (stack_index, entry) = tile
        .entries
        .iter()
        .enumerate()
        .find(|(_, entry)| entry.source.key() == MapEntryKey::Base(resolved.placement_key))
        .ok_or(unavailable)?;
    // Only a published base ordinal can select this branch, including the stack cut.
    // Handle-bearing entries retain their separate materializable admission.
    if entry.source.handle_bearing() {
        return Err(unavailable);
    }
    if !view::cut_indices(tile.entries.len())
        .0
        .any(|index| index == stack_index)
    {
        return Err(ItemLookRefusal::NotVisible);
    }
    // Ground, borders and walls carry no item facts beside their name.
    let scenery = |id| LookReply::plain(ItemLookResult::Text(scenery_text(id)));
    let MapDefinition::Item(reference) = entry.facts.definition else {
        return match entry.facts.appearance_id {
            0 => Err(unavailable),
            id => Ok(scenery(id)),
        };
    };
    let definition = typed_definition(index, reference).ok_or(unavailable)?;
    let id = donor_item_id(&definition.production_key);
    let Some(policy) = generation.native_gameplay().and_then(|native| {
        native.item_policy(&definition.production_key, &definition.revision_ref)
    }) else {
        return id.map(scenery).ok_or(unavailable);
    };
    let record = policy.record();
    let actual = &record.production_definition;
    if actual.family != definition.family
        || actual.production_key != definition.production_key
        || actual.revision_ref != definition.revision_ref
    {
        return Err(unavailable);
    }
    let mut text = oteryn_gameplay_items::look::describe_item_with_reading(
        &record.semantics,
        NonZeroU32::new(entry.facts.count).ok_or(unavailable)?,
        look_distance(at, position),
        id,
        source.facts.base_text(resolved.placement_key).unwrap_or(""),
        MAX_ITEM_LOOK_TEXT_BYTES,
    )
    .ok_or(unavailable)?;
    text.text = with_sourced_plural(text.text, &definition.production_key, entry.facts.count);
    Ok(LookReply::described(text))
}

pub async fn look_world_object(
    admission: &ItemsOwner<'_, '_, '_, '_, impl ItemsHost>,
    actor: ExactActorRef,
    session: GameSessionId,
    target: &oteryn_protocol_oteryn::world_object::WorldObjectTarget,
) -> LookReply {
    let refused = ItemLookResult::Refused(ItemLookRefusal::NotAvailable);
    let mut runtime = admission.runtime.lock().await;
    if runtime.owner_fence().is_err()
        || !runtime
            .player_control_facts(actor, session)
            .is_ok_and(|facts| facts.control_loss.is_none())
    {
        return LookReply::plain(refused);
    }
    let Some(position) =
        oteryn_gameplay_dispatch_core::gameplay_transport::bundle_map_position::bundle_map_position(
            &mut runtime,
            admission.movement_cells(),
            actor,
        )
    else {
        return LookReply::plain(refused);
    };
    let Some(index) = pinned_index(&runtime, admission.active_generation) else {
        return LookReply::plain(refused);
    };
    let Some(generation) = admission.active_generation else {
        return LookReply::plain(refused);
    };
    if runtime.content_pin().world_id() != generation.identity().world_id()
        || runtime.content_pin().activation_sequence() != generation.activation_sequence()
    {
        return LookReply::plain(refused);
    }
    let facts = position.map.facts.pinned();
    let source = oteryn_gameplay_dispatch_core::gameplay_transport::world_map::MapViewSource {
        overlay: &position.map.overlay,
        facts: &facts,
        content_generation: position.content_generation,
        reset_epoch: admission.reset_epoch,
    };
    examine_world_object(&source, position.at, target, generation, index)
        .unwrap_or_else(|refusal| LookReply::plain(ItemLookResult::Refused(refusal)))
}

/// Resolve a current map entry using native floors for both observer and target.
pub fn map_look_target<F: MapFacts>(
    source: &oteryn_gameplay_dispatch_core::gameplay_transport::world_map::MapViewSource<'_, F>,
    at: ActorPosition,
    key: ItemKey,
    index: &ItemDefinitionIndex,
) -> Result<(TypedDefinitionRef, NonZeroU32, i32), ItemLookRefusal> {
    use oteryn_gameplay_dispatch_core::gameplay_transport::world_map::MapHandleTarget;
    use oteryn_gameplay_dispatch_core::gameplay_transport::world_map::resolve_map_handle;
    use oteryn_protocol_oteryn::world_map::MapDefinition;
    let unavailable = ItemLookRefusal::NotAvailable;
    let (pos, entry_key) = match resolve_map_handle(source, key).map_err(|_| unavailable)? {
        MapHandleTarget::Base {
            pos, placement_key, ..
        } => (pos, MapEntryKey::Base(placement_key)),
        MapHandleTarget::Added { pos, id } => {
            let entry = source
                .facts
                .movement_item(id)
                .filter(|(at, entry)| *at == pos && entry.get() == id)
                .map(|(_, entry)| entry)
                .or_else(|| {
                    source.overlay.tile(pos).and_then(|tile| {
                        tile.added()
                            .iter()
                            .find(|entry| ItemKey::MapAdded(entry.id().get()) == key)
                            .map(|entry| entry.id())
                    })
                })
                .ok_or(unavailable)?;
            (pos, MapEntryKey::Added(entry))
        }
        MapHandleTarget::Ground {
            pos,
            item_instance_id,
        } => (pos, MapEntryKey::Ground(item_instance_id)),
    };
    let target = ActorPosition {
        x: i32::from(pos.x),
        y: i32::from(pos.y),
        floor: i16::from(pos.floor),
    };
    if !in_view(at, target) {
        return Err(ItemLookRefusal::NotVisible);
    }
    let tile = view::compose_tile(source.overlay, source.facts, pos)
        .map_err(|_| unavailable)?
        .ok_or(unavailable)?;
    let entry = tile
        .entries
        .iter()
        .find(|entry| entry.source.key() == entry_key)
        .ok_or(unavailable)?;
    let MapDefinition::Item(reference) = entry.facts.definition else {
        return Err(unavailable);
    };
    Ok((
        typed_definition(index, reference).ok_or(unavailable)?,
        NonZeroU32::new(entry.facts.count).ok_or(unavailable)?,
        look_distance(at, target),
    ))
}

pub async fn observe_map_look(
    admission: &ItemsOwner<'_, '_, '_, '_, impl ItemsHost>,
    actor: ExactActorRef,
    key: ItemKey,
) -> Result<(TypedDefinitionRef, u32, i32), ItemLookRefusal> {
    use oteryn_gameplay_dispatch_core::gameplay_transport::world_map::MapViewSource;
    let unavailable = ItemLookRefusal::NotAvailable;
    let (at, index, pin) = {
        let mut runtime = admission.runtime.lock().await;
        let at = oteryn_gameplay_dispatch_core::gameplay_transport::bundle_map_position::bundle_map_position(&mut runtime, admission.movement_cells(), actor)
            .ok_or(unavailable)?;
        let index = pinned_index(&runtime, admission.active_generation).ok_or(unavailable)?;
        (at, index, content_generation(&runtime))
    };
    let ground = admission
        .host
        .loop_ground(at.map.overlay.base(), Some(index))
        .await;
    // Re-read the actor's native position and pin after the durable Ground observation.
    let mut runtime = admission.runtime.lock().await;
    if content_generation(&runtime) != pin
        || !pinned_index(&runtime, admission.active_generation)
            .is_some_and(|current| std::ptr::eq(current, index))
    {
        return Err(unavailable);
    }
    let current = oteryn_gameplay_dispatch_core::gameplay_transport::bundle_map_position::bundle_map_position(&mut runtime, admission.movement_cells(), actor)
        .ok_or(unavailable)?;
    let facts = at.map.facts.pinned();
    let (definition, count, distance) = match ground.as_deref() {
        Some(ground) => {
            let facts = ground.facts(&facts);
            let source = MapViewSource {
                overlay: ground.overlay(),
                facts: &facts,
                content_generation: at.content_generation,
                reset_epoch: admission.reset_epoch,
            };
            map_look_target(&source, current.at, key, index)?
        }
        None => {
            let source = MapViewSource {
                overlay: &at.map.overlay,
                facts: &facts,
                content_generation: at.content_generation,
                reset_epoch: admission.reset_epoch,
            };
            map_look_target(&source, current.at, key, index)?
        }
    };
    Ok((definition, count.get(), distance))
}

pub fn creature_inspection<'a>(
    runtime: &ChannelRuntimeV1,
    generation: Option<&'a ActiveGeneration>,
    viewer: ExactActorRef,
    target: EntityRef,
) -> Option<&'a str> {
    use crate::content::ProjectV2AuthoringProfileData;
    let generation = generation?;
    if runtime.content_pin().world_id() != generation.identity().world_id()
        || runtime.content_pin().activation_sequence() != generation.activation_sequence()
    {
        return None;
    }
    pinned_index(runtime, Some(generation))?;
    let visible = runtime.visible_entities_naming(viewer, target.identity);
    let creature = visible.creatures.iter().find(|entry| {
        entry.actor.placement_identity() == target.identity && entry.generation == target.generation
    })?;
    let snapshot = runtime.companion_snapshot(creature.actor).ok()?;
    let policy = &snapshot.state.policy;
    let record = generation
        .native_gameplay()?
        .creature_record_at(&policy.definition_key, &policy.definition_revision)?;
    let ProjectV2AuthoringProfileData::Creature(profile) = &record.profile.data else {
        return None;
    };
    let name = &profile.details.as_ref()?.inspection;
    (!name.trim().is_empty()).then_some(name.as_str())
}

pub async fn look_creature(
    admission: &ItemsOwner<'_, '_, '_, '_, impl ItemsHost>,
    actor: ExactActorRef,
    target: EntityRef,
) -> ItemLookResult {
    let (target_actor, session, yourself, vocation) = {
        let mut runtime = admission.runtime.lock().await;
        match runtime_look_creature(
            &mut runtime,
            admission.states.chat.npc_talk(),
            actor,
            target,
        ) {
            Err(refusal) => return ItemLookResult::Refused(refusal),
            Ok(RuntimeLook::Text(text)) => {
                // Runtime policy owns identity/visibility; the same pinned content generation
                // supplies the source inspection (including its article), never a guessed one.
                if let Some(name) =
                    creature_inspection(&runtime, admission.active_generation, actor, target)
                {
                    return look_text(Looked::Creature { name });
                }
                return text;
            }
            Ok(RuntimeLook::Player {
                actor,
                session,
                yourself,
            }) => {
                // Lock order runtime -> spell_states. Vocation is optional, so never await a
                // contended spell-state lock while holding the runtime.
                let vocation = admission
                    .states
                    .spell_states
                    .try_lock()
                    .ok()
                    .and_then(|states| {
                        states
                            .get(&runtime, actor, session)
                            .map(|state| vocation_name(state.character_facts().vocation))
                    });
                (actor, session, yourself, vocation)
            }
        }
    };
    // Each of current_session_at, chat-name and progression reads runs in the root's bounded
    // semantic pass (including holder acquisition and PostgreSQL statement/lock deadlines).
    let Some((name, _, level)) = admission.chat_speaker_name(session).await else {
        return ItemLookResult::Refused(ItemLookRefusal::NotAvailable);
    };
    {
        let mut runtime = admission.runtime.lock().await;
        if let Err(refusal) = revalidate_look_player(
            &mut runtime,
            admission.states.chat.npc_talk(),
            actor,
            target,
            target_actor,
            session,
        ) {
            return ItemLookResult::Refused(refusal);
        }
    }
    look_text(if yourself {
        Looked::Yourself { level, vocation }
    } else {
        Looked::Player {
            name: &name,
            level,
            vocation,
        }
    })
}

/// The visible actor and its session must survive the durable player-details read.
pub fn revalidate_look_player(
    runtime: &mut ChannelRuntimeV1,
    npcs: Option<&oteryn_gameplay_npc::npc_talk::NpcTalkBook>,
    actor: ExactActorRef,
    target: EntityRef,
    expected_actor: ExactActorRef,
    expected_session: GameSessionId,
) -> Result<(), ItemLookRefusal> {
    match runtime_look_creature(runtime, npcs, actor, target) {
        Ok(RuntimeLook::Player { actor, session, .. })
            if actor == expected_actor && session == expected_session =>
        {
            Ok(())
        }
        _ => Err(ItemLookRefusal::NotAvailable),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod live_item_tests {
    use super::*;
    use crate::durability::imbuement::StoredImbuement;

    fn hat() -> ItemProfileRecord {
        let document: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../content/items/definitions/starting-loadout-profiles.json"
        ))
        .unwrap();
        let record = document["records"]
            .as_array()
            .unwrap()
            .iter()
            .find(|record| {
                record["production_definition"]["production_key"] == "oteryn:item.tibia.i7992"
            })
            .unwrap();
        serde_json::from_value(record.clone()).unwrap()
    }

    fn definition(key: &str) -> TypedDefinitionRef {
        TypedDefinitionRef {
            family: "Item".into(),
            production_key: key.into(),
            revision_ref: "definition-r1".into(),
        }
    }

    fn metadata() -> ItemMetadata {
        ItemMetadata {
            definition: definition("bag"),
            quantity: 1,
            tier: 1,
            imbuements: vec![StoredImbuement {
                slot: 1,
                category: 0,
                tier: 1,
                remaining_ms: 60_000,
            }],
            contents: vec![(definition("bag"), 1), (definition("coin"), 50)],
            charges: Some(3),
            remaining_ms: None,
        }
    }

    #[test]
    fn the_metadata_snapshot_becomes_the_live_look_facts() {
        let mut record = hat();
        assert!(has_live_facts(&record, 7));
        let live = live_item(&record, &metadata(), |_| Some(10));
        assert_eq!(live.charges, Some(3));
        let (family, _) = imbuement_description(1, 1).unwrap();
        assert_eq!(
            live.imbuements,
            Some(vec![(1, format!("Basic {family}"), 60_000)])
        );
        assert_eq!(live.classification, Some((1, tier_description(&record, 1))));
        assert_eq!(live.weight, None, "only a container weighs its contents");

        record.semantics.container = serde_json::from_value(serde_json::json!({
            "state": "KNOWN",
            "value": { "capacity": { "state": "KNOWN", "value": 8 } }
        }))
        .unwrap();
        let weight =
            |of: fn(&TypedDefinitionRef) -> Option<u32>| live_item(&record, &metadata(), of).weight;
        assert_eq!(weight(|_| Some(10)), Some(510));
        assert_eq!(
            weight(|item| (item.production_key == "bag").then_some(10)),
            None,
            "an unknown child weight keeps the container's own"
        );
    }
}
