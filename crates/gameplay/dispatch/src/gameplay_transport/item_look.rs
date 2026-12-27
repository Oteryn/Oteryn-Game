//! ITEM-LOOK-1 examination called by the connection's capability-28 LOOK arm.
//!
//! The composed authority refreshes durable item facts and current runtime visibility
//! before examination. Handles alone never establish an item's continued availability.

use super::ComposedFreshAdmission;
use super::item_ref_admission::pinned_index;
use super::item_use::from_memory::{Remembered, SAVED_BEFORE_COMMAND};
use super::item_view::{ItemKey, SessionItemView, ViewItem};
use super::world_spatial::ActorPosition;
use crate::content::item_ref::{ITEM_FAMILY, ItemDefinitionIndex};
use crate::content::{
    ActiveGeneration, ReferenceItemField::Known, native_gameplay::QualifiedItemPolicy,
};
use crate::durability::DurabilityError;
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::item_transfer::{CurrentCharacterItemFence, ItemTransferError};
use crate::foundation::{
    ChannelRuntimeV1, ExactActorRef, GameSessionId, RuntimeScopeRefV1, VisibleRuntimeCorpse,
};
use crate::map::view::{self, MapEntryKey, MapFacts};
use crate::movement::interest::{VisibilityPosition, VisibilitySettings};
use crate::spell::Vocation;
use crate::spell::{Carrier, ManaCost, SpellBook};
use oteryn_protocol_oteryn::item_look::{
    ItemLookRefusal, ItemLookResult, MAX_ITEM_LOOK_TEXT_BYTES,
};
use oteryn_protocol_oteryn::item_view::ItemHandle;
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use sha2::{Digest, Sha256};
use std::num::NonZeroU32;
use tokio::time::{Duration, Instant};

// The examine text is mounted here, not in `interaction/mod.rs`: the test targets that recompile
// `interaction/mod.rs` carry no `crate::content` (the `item_view::corpse_open` pattern).

/// Internal authorization accompanying a LOOK result. Only `result` goes on the wire.
#[derive(Debug, PartialEq, Eq)]
pub struct LookReply {
    pub result: ItemLookResult,
    pub(super) grants: LookGrants,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) struct LookGrants {
    pub(super) near_description: Option<[u8; 32]>,
    pub(super) private_text: Option<[u8; 32]>,
}

impl LookGrants {
    pub(super) fn allows(self, retained: Self) -> bool {
        retained
            .near_description
            .is_none_or(|old| self.near_description == Some(old))
            && retained
                .private_text
                .is_none_or(|old| self.private_text == Some(old))
    }
}

impl LookReply {
    pub fn plain(result: ItemLookResult) -> Self {
        Self {
            result,
            grants: LookGrants::default(),
        }
    }

    fn described(description: oteryn_gameplay_items::look::LookDescription<'_>) -> Self {
        Self {
            result: ItemLookResult::Text(bounded_text(description.text)),
            grants: LookGrants {
                near_description: description.near_description.map(look_text_digest),
                private_text: description.reading.map(look_text_digest),
            },
        }
    }

    pub(super) fn append_private_text(&mut self, private_text: &str) {
        if let ItemLookResult::Text(text) = &mut self.result {
            self.grants.private_text = Some(look_text_digest(private_text));
            text.push('\n');
            text.push_str(private_text);
            *text = bounded_text(std::mem::take(text));
        }
    }
}

fn look_text_digest(text: &str) -> [u8; 32] {
    Sha256::digest(text.as_bytes()).into()
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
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

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
fn examine_observed_item(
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

fn describe_observed_item(
    runtime: &ChannelRuntimeV1,
    generation: Option<&ActiveGeneration>,
    views: &SessionItemView,
    target: ItemHandle,
    observed: Option<ObservedLookItem<'_>>,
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
    examine_qualified_item(policy, observed)
}

fn examine_qualified_item(
    policy: QualifiedItemPolicy<'_>,
    observed: ObservedLookItem<'_>,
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
    oteryn_gameplay_items::look::describe_item(
        &record.semantics,
        observed.item.count,
        observed.look_distance,
    )
    .map(LookReply::described)
}

fn is_readable_document(
    generation: Option<&ActiveGeneration>,
    definition: &TypedDefinitionRef,
) -> bool {
    // Stamping keeps the letter's inscription even when the stamped profile omits a read limit.
    definition.production_key == oteryn_gameplay_items::mail::STAMPED_LETTER_KEY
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

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "item_look_tests.rs"]
mod tests;

/// CP D1143 / ITEMLOOK1-RL-01, per GameSession, including resume and transfer.
pub const ITEM_LOOK_COMMANDS_PER_SECOND: usize = 10;

/// Crystal spellbook.lua:54.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ItemLookContent {
    #[serde(rename = "source")]
    _source: &'static str,
    inscribed_items: [&'static str; 3],
    // Item, difficulty and the period after the inscription.
    arena_goblets: [(&'static str, &'static str, &'static str); 3],
    spellbook_item_ids: [u16; 19],
}
// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
static LOOK_ITEMS: std::sync::LazyLock<ItemLookContent> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../../../content/items/spellbooks.json"))
        .expect("invalid item look content")
});

#[test]
fn item_look_content_invariants() {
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

static SPELLBOOK_ITEM_IDS: std::sync::LazyLock<&[u16]> =
    std::sync::LazyLock::new(|| &LOOK_ITEMS.spellbook_item_ids);

pub(super) fn is_spellbook(production_key: &str) -> bool {
    production_key
        .strip_prefix("oteryn:item.tibia.i")
        .and_then(|id| id.parse::<u16>().ok())
        .is_some_and(|id| SPELLBOOK_ITEM_IDS.contains(&id))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LookWindow([Option<Instant>; ITEM_LOOK_COMMANDS_PER_SECOND]);

impl LookWindow {
    pub const EMPTY: Self = Self([None; ITEM_LOOK_COMMANDS_PER_SECOND]);

    pub fn admit(&mut self, now: Instant) -> bool {
        let free = self.0.iter_mut().find(|slot| {
            !matches!(slot, Some(at) if now.saturating_duration_since(*at) < Duration::from_secs(1))
        });
        let Some(slot) = free else {
            return false;
        };
        *slot = Some(now);
        true
    }
}

/// Both positions use legacy z for runtime actors/corpses, or both use native -z for map
/// entries. `bundle_map_position` converts the map observer; never pair it with a runtime z.
fn in_view(actor: ActorPosition, target: ActorPosition) -> bool {
    match (
        VisibilityPosition::new(actor.x, actor.y, actor.floor),
        VisibilityPosition::new(target.x, target.y, target.floor),
    ) {
        (Ok(actor), Ok(target)) => VisibilitySettings::REFERENCE.can_see(actor, target),
        _ => false,
    }
}

// Canary Game::playerLookAt, game.cpp:6380-6387. Floor differences never reject a
// visible look, but they make it far for the description's near-only fields.
fn look_distance(actor: ActorPosition, target: ActorPosition) -> i32 {
    let distance = actor.x.abs_diff(target.x).max(actor.y.abs_diff(target.y));
    i32::try_from(distance)
        .unwrap_or(i32::MAX)
        .saturating_add(if actor.floor == target.floor { 0 } else { 15 })
}

pub(super) enum Looked<'a> {
    Creature {
        name: &'a str,
    },
    Player {
        name: &'a str,
        level: u32,
        vocation: Option<&'a str>,
    },
    Yourself {
        level: u32,
        vocation: Option<&'a str>,
    },
}

pub(super) fn look_text(looked: Looked<'_>) -> ItemLookResult {
    let (name, details) = match looked {
        Looked::Creature { name } => (name, None),
        Looked::Player {
            name,
            level,
            vocation,
        } => (name, Some((level, vocation))),
        Looked::Yourself { level, vocation } => ("yourself", Some((level, vocation))),
    };
    if name.trim().is_empty() {
        return ItemLookResult::Refused(ItemLookRefusal::NotAvailable);
    }
    let text = match details {
        None => format!("You see {name}."),
        Some((level, None)) => format!("You see {name} (Level {level})."),
        Some((level, Some(vocation))) => format!("You see {name} (Level {level}, {vocation})."),
    };
    ItemLookResult::Text(bounded_text(text))
}

fn bounded_text(mut text: String) -> String {
    let mut end = text.len().min(MAX_ITEM_LOOK_TEXT_BYTES);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text.truncate(end);
    text
}

pub(super) fn vocation_name(vocation: Vocation) -> &'static str {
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

pub(super) fn typed_definition(
    index: &ItemDefinitionIndex,
    reference: NonZeroU32,
) -> Option<TypedDefinitionRef> {
    let (key, revision) = index.definition_at(reference)?;
    Some(TypedDefinitionRef {
        family: ITEM_FAMILY.into(),
        production_key: key.into(),
        revision_ref: revision.into(),
    })
}

/// The generation identity is immutable for a runtime's lifetime; copy only the binding
/// needed to detect a runtime replacement while durable owner facts are being read.
fn content_generation(runtime: &ChannelRuntimeV1) -> (u64, [u8; 32]) {
    (
        runtime.content_pin().activation_sequence(),
        runtime.content_pin().server_artifact_digest(),
    )
}
/// Read current position under the runtime lock, never from a cached session viewport.
fn actor_position(runtime: &mut ChannelRuntimeV1, actor: ExactActorRef) -> Option<ActorPosition> {
    let position = runtime
        .borrow_movement_position()
        .read(actor)
        .ok()?
        .position();
    Some(ActorPosition {
        x: position.x,
        y: position.y,
        floor: position.floor,
    })
}
/// The corpse binding and spatial predicate must survive the durable contents read.
fn corpse_for_look(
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
        super::item_ref_admission::bound_corpse_for_key(runtime, corpse_key).ok_or(refusal)?;
    let target = ActorPosition {
        x: corpse.position.x,
        y: corpse.position.y,
        floor: corpse.position.floor,
    };
    if if entry {
        super::item_view::corpse_open::within_reach(position, target)
    } else {
        in_view(position, target)
    } {
        Ok(corpse)
    } else {
        Err(refusal)
    }
}
pub(super) async fn look_item(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    session: GameSessionId,
    fence: Option<CurrentCharacterItemFence>,
    views: &SessionItemView,
    target: ItemHandle,
) -> LookReply {
    let budget = super::AdmissionRetryBudget::for_command(admission.root);
    loop {
        let (observed, busy) = super::observe_parking(Box::pin(observe_look_item(
            admission, actor, session, fence, views, target,
        )))
        .await;
        // A busy holder says nothing about the item: look again before answering.
        let contended = match &observed {
            Ok(_) => false,
            Err(ItemObservationError::HolderBusy) => true,
            Err(ItemObservationError::Refused(_)) => busy.is_some(),
        };
        if contended
            && budget
                .retries_unavailable(super::AdmissionRefusal::Unavailable)
                .await
        {
            continue;
        }
        if let Some(busy) = busy {
            super::flag_busy(busy);
        }
        return observed
            .unwrap_or_else(|error| LookReply::plain(ItemLookResult::Refused(error.into())));
    }
}
#[derive(Debug)]
pub(super) enum ItemObservationError {
    Refused(ItemLookRefusal),
    HolderBusy,
}

impl ItemObservationError {
    pub(super) fn carried_read(error: DurabilityError) -> Self {
        match error {
            error if error.is_holder_unavailable() => Self::HolderBusy,
            _ => Self::Refused(ItemLookRefusal::NotAvailable),
        }
    }

    pub(super) fn corpse_read(error: ItemTransferError) -> Self {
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

pub(super) async fn observe_item(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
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
async fn observe_look_item(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    session: GameSessionId,
    fence: Option<CurrentCharacterItemFence>,
    views: &SessionItemView,
    target: ItemHandle,
) -> Result<LookReply, ItemObservationError> {
    use super::item_ref_admission::definition_ref;
    let unavailable = ItemLookRefusal::NotAvailable;
    let key = views.resolve(target).ok_or(unavailable)?;
    let (definition, count, distance) =
        observe_item(admission, actor, session, fence, views, target).await?;
    let runtime = admission
        .root
        .without_holder_reservation(admission.runtime.lock())
        .await;
    let index = pinned_index(&runtime, admission.active_generation).ok_or(unavailable)?;
    let observed = ObservedLookItem {
        item: ViewItem {
            appearance_id: super::item_view::appearance_of(&definition),
            key,
            item_definition_ref: definition_ref(index, &definition).ok_or(unavailable)?,
            count: NonZeroU32::new(count).ok_or(unavailable)?,
            sub_type: 0,
        },
        definition: &definition,
        look_distance: distance,
    };
    let mut ordinary = describe_observed_item(
        &runtime,
        admission.active_generation,
        views,
        target,
        Some(observed),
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
            use oteryn_gameplay_quests::quest::lightbearer::{Action, action};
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
        return spellbook_text(admission.spells, state.character_facts().vocation)
            .map(|text| LookReply {
                grants: LookGrants {
                    private_text: Some(look_text_digest(&text)),
                    ..LookGrants::default()
                },
                result: ItemLookResult::Text(text),
            })
            .ok_or(unavailable.into());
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
pub(super) fn spellbook_text(book: &SpellBook, vocation: Vocation) -> Option<String> {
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
fn examine_world_object<F: MapFacts>(
    source: &super::world_map::MapViewSource<'_, F>,
    at: ActorPosition,
    target: &oteryn_protocol_oteryn::world_object::WorldObjectTarget,
    generation: &ActiveGeneration,
    index: &ItemDefinitionIndex,
) -> Result<LookReply, ItemLookRefusal> {
    use oteryn_protocol_oteryn::world_map::MapDefinition;
    let unavailable = ItemLookRefusal::NotAvailable;
    let resolved = super::world_map::resolve_map_target(source, target, |_| None::<()>)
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
    let MapDefinition::Item(reference) = entry.facts.definition else {
        return Err(unavailable);
    };
    let definition = typed_definition(index, reference).ok_or(unavailable)?;
    let policy = generation
        .native_gameplay()
        .and_then(|native| native.item_policy(&definition.production_key, &definition.revision_ref))
        .ok_or(unavailable)?;
    let record = policy.record();
    let actual = &record.production_definition;
    if actual.family != definition.family
        || actual.production_key != definition.production_key
        || actual.revision_ref != definition.revision_ref
    {
        return Err(unavailable);
    }
    let id = definition
        .production_key
        .strip_prefix("oteryn:item.tibia.i")
        .and_then(|id| id.parse().ok());
    let text = oteryn_gameplay_items::look::describe_item_with_reading(
        &record.semantics,
        NonZeroU32::new(entry.facts.count).ok_or(unavailable)?,
        look_distance(at, position),
        id,
        source.facts.base_text(resolved.placement_key).unwrap_or(""),
        MAX_ITEM_LOOK_TEXT_BYTES,
    )
    .ok_or(unavailable)?;
    Ok(LookReply::described(text))
}

pub(super) async fn look_world_object(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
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
        super::bundle_map_position(&mut runtime, admission.movement_cells(), actor)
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
    let source = super::world_map::MapViewSource {
        overlay: &position.map.overlay,
        facts: &facts,
        content_generation: position.content_generation,
        reset_epoch: admission.reset_epoch,
    };
    examine_world_object(&source, position.at, target, generation, index)
        .unwrap_or_else(|refusal| LookReply::plain(ItemLookResult::Refused(refusal)))
}

/// Resolve a current map entry using native floors for both observer and target.
pub(super) fn map_look_target<F: MapFacts>(
    source: &super::world_map::MapViewSource<'_, F>,
    at: ActorPosition,
    key: ItemKey,
    index: &ItemDefinitionIndex,
) -> Result<(TypedDefinitionRef, NonZeroU32, i32), ItemLookRefusal> {
    use super::world_map::{MapHandleTarget, resolve_map_handle};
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
pub(super) async fn observe_map_look(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    key: ItemKey,
) -> Result<(TypedDefinitionRef, u32, i32), ItemLookRefusal> {
    use super::world_map::MapViewSource;
    let unavailable = ItemLookRefusal::NotAvailable;
    let (at, index, pin) = {
        let mut runtime = admission.runtime.lock().await;
        let at = super::bundle_map_position(&mut runtime, admission.movement_cells(), actor)
            .ok_or(unavailable)?;
        let index = pinned_index(&runtime, admission.active_generation).ok_or(unavailable)?;
        (at, index, content_generation(&runtime))
    };
    let ground = super::loop_move::loop_ground(admission, at.map.overlay.base(), Some(index)).await;
    // Re-read the actor's native position and pin after the durable Ground observation.
    let mut runtime = admission.runtime.lock().await;
    if content_generation(&runtime) != pin
        || !pinned_index(&runtime, admission.active_generation)
            .is_some_and(|current| std::ptr::eq(current, index))
    {
        return Err(unavailable);
    }
    let current = super::bundle_map_position(&mut runtime, admission.movement_cells(), actor)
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
/// Owned runtime facts; no borrowed runtime state survives the following durable read.
pub(super) enum RuntimeLook {
    Text(ItemLookResult),
    Player {
        actor: ExactActorRef,
        session: GameSessionId,
        yourself: bool,
    },
}
/// Current exact actor and REFERENCE view admission, entirely under the runtime lock.
pub(super) fn runtime_look_creature(
    runtime: &mut ChannelRuntimeV1,
    npcs: Option<&super::npc_talk::NpcTalkBook>,
    actor: ExactActorRef,
    target: EntityRef,
) -> Result<RuntimeLook, ItemLookRefusal> {
    let position = actor_position(runtime, actor).ok_or(ItemLookRefusal::NotAvailable)?;
    let visible = runtime.visible_entities_naming(actor, target.identity);
    let found = visible
        .players
        .iter()
        .chain(&visible.creatures)
        .chain(&visible.npcs)
        .find(|entry| {
            entry.actor.placement_identity() == target.identity
                && entry.generation == target.generation
        })
        .ok_or(ItemLookRefusal::NotVisible)?;
    let target_position = ActorPosition {
        x: found.position.x,
        y: found.position.y,
        floor: found.position.floor,
    };
    if !in_view(position, target_position) {
        return Err(ItemLookRefusal::NotVisible);
    }
    if visible
        .creatures
        .iter()
        .any(|entry| entry.actor == found.actor)
    {
        let snapshot = runtime
            .companion_snapshot(found.actor)
            .map_err(|_| ItemLookRefusal::NotAvailable)?;
        return Ok(RuntimeLook::Text(look_text(Looked::Creature {
            name: &snapshot.state.policy.display_name,
        })));
    }
    if visible.npcs.iter().any(|entry| entry.actor == found.actor) {
        let npc = runtime
            .npc_key(found.actor)
            .and_then(|key| npcs?.get(key))
            .ok_or(ItemLookRefusal::NotAvailable)?;
        return Ok(RuntimeLook::Text(look_text(Looked::Creature {
            name: &npc.name,
        })));
    }
    // There is no actor -> session accessor. The bounded occupied-slot melee census includes
    // visible players whose control was lost; the normal census excludes those players.
    // `positioned_player_for_session` is the inverse lookup and requires an already known session.
    let session = runtime
        .positioned_player_session(found.actor)
        .ok_or(ItemLookRefusal::NotAvailable)?;
    Ok(RuntimeLook::Player {
        actor: found.actor,
        session,
        yourself: found.actor == actor,
    })
}
fn creature_inspection<'a>(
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

pub(super) async fn look_creature(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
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
fn revalidate_look_player(
    runtime: &mut ChannelRuntimeV1,
    npcs: Option<&super::npc_talk::NpcTalkBook>,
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
