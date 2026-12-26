//! IMBUE-WIRE-1 shrine window composed from the admitted actor and current Channel owner.
//!
//! The query reads a main backpack direct entry through the durable item owner and its
//! slots and allowances from the qualified native item policy. Apply and clear run the
//! IMBUE-FORGE0 §3 item gates, then shrine access (an imbuing shrine within one tile),
//! source-qualified quest knowledge or the Powerful branch unlocks, and Premium for
//! tiers 2 and 3. The result is
//! one fenced durable transaction that consumes the recipe materials, burns the gold and writes
//! or removes the imbuement (PARITY-IMBUE-FORGE-WIRE-1, migration 0196).
#[path = "imbuement/knowledge.rs"]
mod knowledge;

use super::connection::{UseCommand, UseOutcome};
use super::item_ref_admission::{generation_item_facts, pinned_index};
use super::item_view::{ItemKey, SessionItemView};
use super::{ComposedFreshAdmission, connection::AdmittedSession};
use crate::content::item_ref::ItemDefinitionIndex;
use crate::content::{ReferenceItemField, ReferenceItemImbuement};
use crate::durability::imbuement::StoredImbuement;
use crate::durability::item_fee_burn::FeeChangeFacts;
use crate::durability::item_imbuement::{
    ImbuementCommand, ImbuementItemCommand, ImbuementItemWrite, ImbuementMaterialNeed,
    ImbuementWrite, ImbuementWriteError,
};
use crate::durability::item_mint::TypedDefinitionRef;
use crate::foundation::{CommandId, CommandRef, ExactActorRef};
use crate::map::view;
use oteryn_gameplay_items::imbuement::{
    BLANK_IMBUEMENT_SCROLL_ITEM_ID, IMBUEMENT_CATALOGUE_REVISION, IMBUEMENT_CLEAR_GOLD,
    IMBUEMENT_ETCHER_ITEM_ID, IMBUEMENT_SCROLLS, IMBUEMENT_TIER_RULES, imbuement_category_group,
    imbuement_recipe, imbuement_scroll,
};
use oteryn_protocol_oteryn::imbuement as wire;
use oteryn_protocol_oteryn::world_map::MapDefinition;
use oteryn_protocol_oteryn::world_object::{
    MapUseTarget, UseDisposition, UseIntent, WorldObjectTarget, encode_item_use_intent,
};
use sha2::{Digest, Sha256};
use wire::{ImbuementAction, ImbuementResult};

#[cfg(test)]
tokio::task_local! {
    pub(super) static IMBUEMENT_WRITE_CHECKOUT_BARRIER: std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
    pub(super) static IMBUEMENT_LOST_ACK: ();
    pub(super) static IMBUEMENT_ITEM_LOST_ACK: ();
}
#[path = "imbuement_unlocks.rs"]
mod unlocks;

/// The Canary imbuing shrines, sorted (`data/items/items.xml`, `script="imbuement_shrine"`).
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ImbuementContent {
    #[serde(rename = "source")]
    _source: &'static str,
    coins: [&'static str; 3],
    shrine_keys: [&'static str; 10],
}
// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
static IMBUEMENT_ITEMS: std::sync::LazyLock<ImbuementContent> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../content/items/imbuement-shrines.json"
    ))
    .expect("invalid imbuement content")
});

#[test]
fn imbuement_content_invariants() {
    assert_eq!(IMBUEMENT_ITEMS.coins.len(), 3);
    assert!(IMBUEMENT_ITEMS.coins.windows(2).all(|w| w[0] < w[1]));
    assert_eq!(IMBUEMENT_ITEMS.shrine_keys.len(), 10);
    assert!(IMBUEMENT_ITEMS.shrine_keys.windows(2).all(|w| w[0] < w[1]));
}

pub(super) static SHRINE_KEYS: std::sync::LazyLock<&[&'static str]> =
    std::sync::LazyLock::new(|| &IMBUEMENT_ITEMS.shrine_keys);

#[derive(Debug)]
pub enum ImbuementReply {
    Rejected,
    Payload(Vec<u8>),
    Unavailable,
}

/// The slots and the applicable offers of one item definition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Allowance {
    pub(super) slot_count: u8,
    pub(super) offers: Vec<wire::ImbuementOffer>,
}

/// `None` unless the content declares 1-3 slots. Offers need both the allowed families and
/// the excluded families to be known; D1163 admits every tier on an admitted family.
pub(super) fn allowance(
    imbuement: &ReferenceItemField<ReferenceItemImbuement>,
) -> Option<Allowance> {
    let ReferenceItemField::Known(imbuement) = imbuement else {
        return None;
    };
    let ReferenceItemField::Known(slot_count) = imbuement.slot_count else {
        return None;
    };
    if !(1..=wire::MAX_SLOTS).contains(&slot_count) {
        return None;
    }
    let excluded = match &imbuement.excluded_families {
        ReferenceItemField::Known(excluded) => Some(excluded.as_slice()),
        ReferenceItemField::NotApplicable => Some(&[][..]),
        _ => None,
    };
    let mut families: Vec<u8> = match (&imbuement.allowed_family_tiers, excluded) {
        (ReferenceItemField::Known(allowed), Some(excluded)) => allowed
            .iter()
            .filter(|allowance| !excluded.contains(&allowance.family))
            .map(|allowance| allowance.family.wire())
            .collect(),
        _ => Vec::new(),
    };
    families = families
        .into_iter()
        .flat_map(|family| match family {
            2 => vec![21, 22, 23, 24, 25],
            13 => vec![26],
            other => vec![other],
        })
        .collect();
    families.sort_unstable();
    families.dedup();
    let offers = families
        .into_iter()
        .flat_map(|family| {
            IMBUEMENT_TIER_RULES
                .iter()
                .map(move |rules| wire::ImbuementOffer {
                    family,
                    tier: rules.tier as u8,
                    gold: u32::try_from(rules.apply_gold).unwrap_or(u32::MAX),
                    requires_premium: rules.requires_premium,
                })
        })
        .collect();
    Some(Allowance { slot_count, offers })
}

fn blank_scroll_allowance() -> Allowance {
    Allowance {
        slot_count: 1,
        offers: IMBUEMENT_SCROLLS
            .iter()
            .map(|scroll| {
                let rules = IMBUEMENT_TIER_RULES[usize::from(scroll.tier - 1)];
                wire::ImbuementOffer {
                    family: scroll.family,
                    tier: scroll.tier,
                    gold: u32::try_from(rules.apply_gold).unwrap_or(u32::MAX),
                    requires_premium: rules.requires_premium,
                }
            })
            .collect(),
    }
}

/// The outcome of the item gates: a reply, or a write that shrine access, Premium, the
/// materials and the gold still decide.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Decision {
    Reply(wire::ImbuementReply),
    Apply {
        slot: u8,
        offer: wire::ImbuementOffer,
    },
    Clear {
        slot: u8,
    },
}

/// Result of qualifying an inventory USE-with before the durable owner consumes its source.
/// In particular, `Etch` describes all rows in one outcome; callers must never loop single-slot
/// shrine clears because that can consume the device after a partial clear.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImbuementItemDecision {
    NotAnImbuementItem,
    Refused(ImbuementResult),
    ApplyScroll { slot: u8, family: u8, tier: u8 },
    Etch { slots: Vec<u8> },
}

/// Global etcher/filled-scroll rules which do not depend on shrine, quest or Premium access.
/// Scrolls select the first empty slot, while normal compatibility and category-conflict gates
/// remain in force. Consumption belongs to the same durable transaction as the returned change.
pub fn decide_imbuement_item_use(
    source_item_id: u32,
    allowance: Option<&Allowance>,
    applied: &[StoredImbuement],
) -> ImbuementItemDecision {
    let Some(allowance) = allowance else {
        return if source_item_id == IMBUEMENT_ETCHER_ITEM_ID
            || imbuement_scroll(source_item_id).is_some()
        {
            ImbuementItemDecision::Refused(ImbuementResult::NotAllowed)
        } else {
            ImbuementItemDecision::NotAnImbuementItem
        };
    };
    if source_item_id == IMBUEMENT_ETCHER_ITEM_ID {
        let mut slots: Vec<u8> = applied.iter().map(|row| row.slot).collect();
        slots.sort_unstable();
        slots.dedup();
        return if slots.is_empty() {
            ImbuementItemDecision::Refused(ImbuementResult::NotAllowed)
        } else {
            ImbuementItemDecision::Etch { slots }
        };
    }
    let Some(scroll) = imbuement_scroll(source_item_id) else {
        return ImbuementItemDecision::NotAnImbuementItem;
    };
    // These newly registered Basic scrolls have no equipped effect reader.
    // Keep the scroll and slot intact until the corresponding effect is wired.
    if scroll.tier == 1 && matches!(scroll.family, 9 | 10 | 14..=20) {
        return ImbuementItemDecision::Refused(ImbuementResult::NotAllowed);
    }
    if !allowance
        .offers
        .iter()
        .any(|offer| offer.family == scroll.family && offer.tier == scroll.tier)
        || applied.iter().any(|row| {
            imbuement_category_group(row.category) == imbuement_category_group(scroll.family - 1)
        })
    {
        return ImbuementItemDecision::Refused(ImbuementResult::NotAllowed);
    }
    (0..allowance.slot_count)
        .find(|slot| !applied.iter().any(|row| row.slot == *slot))
        .map_or(
            ImbuementItemDecision::Refused(ImbuementResult::SlotOccupied),
            |slot| ImbuementItemDecision::ApplyScroll {
                slot,
                family: scroll.family,
                tier: scroll.tier,
            },
        )
}

fn imbuement_item_write(
    source_item_id: u32,
    allowance: Option<&Allowance>,
    applied: &[StoredImbuement],
) -> Result<Option<ImbuementItemWrite>, UseDisposition> {
    match decide_imbuement_item_use(source_item_id, allowance, applied) {
        ImbuementItemDecision::NotAnImbuementItem => Ok(None),
        ImbuementItemDecision::Refused(_) => Err(UseDisposition::NothingToUse),
        ImbuementItemDecision::Etch { slots } => Ok(Some(ImbuementItemWrite::Etch { slots })),
        ImbuementItemDecision::ApplyScroll { slot, family, tier } => {
            let recipe = imbuement_recipe(family, tier).ok_or(UseDisposition::NothingToUse)?;
            Ok(Some(ImbuementItemWrite::ApplyScroll {
                slot,
                category: family - 1,
                imbuement_key: recipe.key.into(),
                imbuement_revision: IMBUEMENT_CATALOGUE_REVISION.into(),
                tier,
            }))
        }
    }
}

fn reply(result: ImbuementResult) -> wire::ImbuementReply {
    wire::ImbuementReply {
        result,
        window: None,
    }
}

/// IMBUE-FORGE0 §3 item gates in order: the item and its slot, the offer, an empty slot and
/// one imbuement per category. Clear needs an occupied slot.
pub(super) fn decide(
    action: ImbuementAction,
    allowance: Option<&Allowance>,
    applied: &[StoredImbuement],
) -> Decision {
    let Some(allowance) = allowance else {
        return Decision::Reply(reply(ImbuementResult::NotAllowed));
    };
    let occupied = |slot: u8| applied.iter().any(|row| row.slot == slot);
    match action {
        ImbuementAction::Query => Decision::Reply(wire::ImbuementReply {
            result: ImbuementResult::Ok,
            window: Some(wire::ImbuementWindow {
                slot_count: allowance.slot_count,
                applied: applied
                    .iter()
                    .map(|row| wire::AppliedImbuement {
                        slot: row.slot,
                        family: row.category + 1,
                        tier: row.tier,
                        remaining_ms: row.remaining_ms,
                    })
                    .collect(),
                offers: allowance.offers.clone(),
                clear_gold: u32::try_from(IMBUEMENT_CLEAR_GOLD).unwrap_or(u32::MAX),
            }),
        }),
        ImbuementAction::Apply { slot, imbuement } => {
            let Some(offer) = allowance.offers.get(usize::from(imbuement)) else {
                return Decision::Reply(reply(ImbuementResult::NotAllowed));
            };
            if slot >= allowance.slot_count {
                Decision::Reply(reply(ImbuementResult::NotAllowed))
            } else if occupied(slot) {
                Decision::Reply(reply(ImbuementResult::SlotOccupied))
            } else if applied.iter().any(|row| {
                imbuement_category_group(row.category) == imbuement_category_group(offer.family - 1)
            }) {
                Decision::Reply(reply(ImbuementResult::NotAllowed))
            } else {
                Decision::Apply {
                    slot,
                    offer: *offer,
                }
            }
        }
        ImbuementAction::Clear { slot } => {
            if slot >= allowance.slot_count || !occupied(slot) {
                Decision::Reply(reply(ImbuementResult::NotAllowed))
            } else {
                Decision::Clear { slot }
            }
        }
    }
}

/// Shrine access: an imbuing shrine on the actor's floor within one tile (Canary
/// `imbuement_shrine` is used from an adjacent tile).
fn shrine_in_reach(
    at: &super::bundle_map_position::BundleMapPosition<'_>,
    index: &ItemDefinitionIndex,
) -> bool {
    let facts = at.map.facts.pinned();
    let Ok(floor) = i8::try_from(at.at.floor) else {
        return false;
    };
    (-1..=1)
        .flat_map(|dx| (-1..=1).map(move |dy| (dx, dy)))
        .any(|(dx, dy)| {
            let (Ok(x), Ok(y)) = (u16::try_from(at.at.x + dx), u16::try_from(at.at.y + dy)) else {
                return false;
            };
            let pos = crate::map::overlay::TilePos { x, y, floor };
            let Ok(Some(tile)) = view::compose_tile(&at.map.overlay, &facts, pos) else {
                return false;
            };
            tile.entries
                .iter()
                .any(|entry| is_shrine(index, entry.facts.definition))
        })
}

const SHRINE_KNOWLEDGE_TRACK: &str = "oteryn:quest-progress/quest/u11_02/forgotten_knowledge/tomes";

/// The tomes every direct shrine imbuement needs, Basic included (IMBUE-FORGE0 §3 Access).
fn knows_shrines(quests: &crate::durability::quest_state::QuestStateCopy) -> bool {
    quests
        .tracks()
        .get(SHRINE_KNOWLEDGE_TRACK)
        .is_some_and(|value| *value > 0)
}

fn is_shrine(index: &ItemDefinitionIndex, definition: MapDefinition) -> bool {
    matches!(definition, MapDefinition::Item(reference)
        if index.definition_at(reference)
            .is_some_and(|(key, _)| SHRINE_KEYS.binary_search(&key).is_ok()))
}

fn imbuement_actor(
    runtime: &crate::foundation::ChannelRuntimeV1,
    admitted: AdmittedSession,
) -> Option<ExactActorRef> {
    let fence = admitted.item_fence?;
    let actor = admitted.runtime_actor?;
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
            .is_ok_and(|facts| facts.control_loss.is_none()))
    .then_some(actor)
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn imbuing_shrine_use(
        &self,
        admitted: AdmittedSession,
        target: &WorldObjectTarget,
    ) -> Option<UseOutcome> {
        use super::world_map::{MapViewSource, resolve_map_target};
        let mut runtime = self.runtime.lock().await;
        let actor = imbuement_actor(&runtime, admitted)?;
        let index = pinned_index(&runtime, self.active_generation)?;
        let at = super::bundle_map_position(&mut runtime, self.movement_cells(), actor)?;
        let facts = at.map.facts.pinned();
        let source = MapViewSource {
            overlay: &at.map.overlay,
            facts: &facts,
            content_generation: at.content_generation,
            reset_epoch: self.reset_epoch,
        };
        let resolved = resolve_map_target(&source, target, |_| None::<()>).ok()?;
        let tile = view::compose_tile(source.overlay, &facts, resolved.pos).ok()??;
        if !tile.entries.iter().any(|entry| {
            entry.source.key() == view::MapEntryKey::Base(resolved.placement_key)
                && is_shrine(index, entry.facts.definition)
        }) {
            return None;
        }
        let floor = i16::from(resolved.pos.floor);
        let reachable = at.at.floor == floor
            && at.at.x.abs_diff(i32::from(resolved.pos.x)) <= 1
            && at.at.y.abs_diff(i32::from(resolved.pos.y)) <= 1;
        let refusal_detail = oteryn_protocol_oteryn::refusal_detail::RefusalDetail::of_floors(
            i32::from(at.at.floor),
            i32::from(floor),
        );
        drop(runtime);
        Some(UseOutcome {
            disposition: if reachable {
                self.shrine_knowledge(admitted).await
            } else {
                UseDisposition::TooFar
            },
            refusal_detail,
            ..UseOutcome::rejected()
        })
    }

    /// Direct shrine use needs the Forgotten Knowledge tomes (IMBUE-FORGE0 §3 Access).
    /// A failed or superseded read opens nothing.
    async fn shrine_knowledge(&self, admitted: AdmittedSession) -> UseDisposition {
        use crate::durability::character_progression::CharacterProgressionError;

        // Both reads change nothing, so a busy holder is retried within the command budget.
        let budget = super::AdmissionRetryBudget::for_command(self.root);
        let Ok(Some(current)) = budget
            .retry_command_guard(async || {
                self.current_quest_fence_durable(admitted.game_session_id)
                    .await
            })
            .await
        else {
            return UseDisposition::Rejected;
        };
        if Some(current.item_fence()) != admitted.item_fence {
            return UseDisposition::Rejected;
        }
        match budget
            .retry_command_guard(async || {
                match self
                    .root
                    .read_character_quest_state(self.character, current.character_id)
                    .await
                {
                    Err(CharacterProgressionError::Unavailable(error)) => Err(error),
                    result => Ok(result),
                }
            })
            .await
        {
            Ok(Ok(quests)) if knows_shrines(&quests) => UseDisposition::Committed,
            Ok(Ok(_)) => UseDisposition::RequirementNotMet,
            Ok(Err(_)) | Err(_) => UseDisposition::Rejected,
        }
    }

    /// Production item-on-item USE adapter. Match the wire target before probing a receipt,
    /// then reconcile a retained receipt before requiring either handle to still resolve.
    pub(super) async fn use_imbuement_item_impl(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: UseIntent,
        source: Option<ItemKey>,
        target: Option<ItemKey>,
    ) -> Option<UseOutcome> {
        if !matches!(intent.use_with_map_item, Some(MapUseTarget::Item(_))) {
            return None;
        }
        let outcome = |disposition| UseOutcome {
            disposition,
            ..UseOutcome::rejected()
        };
        let fence = command.item_fence?;
        let encoded = encode_item_use_intent(&intent).ok()?;
        let binding: [u8; 32] = Sha256::digest(encoded).into();
        match self
            .root
            .read_imbuement_item_command(
                self.character,
                command.game_session_id,
                command.command_id,
                binding,
            )
            .await
        {
            Ok(Some(ImbuementResult::Ok)) => {
                self.complete_consumable(command, UseDisposition::Committed);
                return Some(outcome(UseDisposition::Committed));
            }
            Ok(Some(_)) => {
                self.complete_consumable(command, UseDisposition::StaleState);
                return Some(outcome(UseDisposition::StaleState));
            }
            Ok(None) => {}
            Err(error) => {
                if let ImbuementWriteError::Unavailable(error) = error {
                    super::command_write::record_prewrite_read_error(&error);
                }
                return Some(outcome(UseDisposition::Rejected));
            }
        }
        let (Some(ItemKey::Instance(source)), Some(ItemKey::Instance(target))) = (source, target)
        else {
            return None;
        };
        let source_facts = self
            .root
            .read_imbuement_target(self.character, fence.character_id, source)
            .await;
        let source_facts = match source_facts {
            Ok(Some(value)) => value,
            Ok(None) => return None,
            Err(error) => {
                super::command_write::record_prewrite_read_error(&error);
                return Some(outcome(UseDisposition::Rejected));
            }
        };
        let source_id = source_facts
            .definition
            .production_key
            .strip_prefix("oteryn:item.tibia.i")
            .and_then(|id| id.parse::<u32>().ok())?;
        if source_id != IMBUEMENT_ETCHER_ITEM_ID && imbuement_scroll(source_id).is_none() {
            return None;
        }
        let target_facts = match self
            .root
            .read_imbuement_target(self.character, fence.character_id, target)
            .await
        {
            Ok(Some(value)) => value,
            Ok(None) => return Some(outcome(UseDisposition::StaleState)),
            Err(error) => {
                super::command_write::record_prewrite_read_error(&error);
                return Some(outcome(UseDisposition::Rejected));
            }
        };
        let native = match self.active_generation.and_then(|g| g.native_gameplay()) {
            Some(native) => native,
            None => return Some(outcome(UseDisposition::Rejected)),
        };
        let allowance = native
            .item_policy(
                &target_facts.definition.production_key,
                &target_facts.definition.revision_ref,
            )
            .and_then(|policy| {
                let record = policy.record();
                (record.admission.materializable
                    && record.production_definition.family == target_facts.definition.family)
                    .then(|| allowance(&record.semantics.imbuement))
                    .flatten()
            });
        let write = match imbuement_item_write(source_id, allowance.as_ref(), &target_facts.applied)
        {
            Ok(None) => return None,
            Ok(Some(write)) => write,
            Err(disposition) => return Some(outcome(disposition)),
        };
        {
            let runtime = self.runtime.lock().await;
            if !runtime
                .player_control_facts(actor, command.game_session_id)
                .is_ok_and(|facts| facts.control_loss.is_none())
            {
                return Some(outcome(UseDisposition::Rejected));
            }
        }
        let current = match self.current_quest_fence(command.game_session_id).await {
            Ok(Some(current)) => current,
            Ok(None) => return Some(outcome(UseDisposition::Rejected)),
            Err(_) => {
                super::command_write::record_read_failed();
                return Some(outcome(UseDisposition::Rejected));
            }
        };
        if current.item_fence() != fence {
            return Some(outcome(UseDisposition::Rejected));
        }
        let derived = |tag: &[u8]| {
            super::npc_trade_command::derived(tag, command.game_session_id, command.command_id)
        };
        let durable = ImbuementItemCommand {
            transaction_id: derived(b"oteryn:imbuement-item-transaction:v1"),
            event_id: derived(b"oteryn:imbuement-item-event:v1"),
            command_id: command.command_id,
            binding,
            content_digest: native.source_digest(),
            source,
            source_production_key: source_facts.definition.production_key,
            target,
            write,
            occurred_at_unix_ms: super::npc_trade_command::unix_ms_now(),
        };
        if !self.bind_use_receipt_owner(
            command,
            Some(super::session_ingress::UseReceipt::ImbuementItem { binding }),
        ) {
            return Some(outcome(UseDisposition::Rejected));
        }
        let disposition = match self
            .root
            .commit_imbuement_item_command(self.character, self.holder, current, durable)
            .await
        {
            Ok(ImbuementResult::Ok) => UseDisposition::Committed,
            Ok(ImbuementResult::SlotOccupied) => UseDisposition::Occupied,
            Ok(_) => UseDisposition::StaleState,
            Err(ImbuementWriteError::Unavailable(crate::durability::DurabilityError::HolderBusy(busy))) => {
                super::park_command(busy);
                UseDisposition::Rejected
            }
            Err(ImbuementWriteError::Unavailable(error)) => {
                let unknown = super::command_write::record_use_error(&error);
                if unknown {
                    return Some(outcome(UseDisposition::Rejected));
                }
                UseDisposition::Rejected
            }
            Err(_) => UseDisposition::Rejected,
        };
        #[cfg(test)]
        if IMBUEMENT_ITEM_LOST_ACK.try_with(|()| ()).is_ok() {
            super::command_write::record_unresolved();
            return Some(outcome(UseDisposition::Rejected));
        }
        self.complete_consumable(command, disposition);
        Some(outcome(disposition))
    }

    pub(super) async fn imbuement_wire(
        &self,
        admitted: AdmittedSession,
        id: u64,
        kind: u32,
        payload: &[u8],
        views: Option<&SessionItemView>,
    ) -> ImbuementReply {
        let Ok(request) = wire::decode_imbuement_request(payload) else {
            return ImbuementReply::Rejected;
        };
        let (Some(fence), Ok(ordinal), Some(views)) = (admitted.item_fence, CommandId::new(id), views)
        else {
            return ImbuementReply::Rejected;
        };
        if kind != wire::COMMAND_TYPE_IMBUEMENT {
            return ImbuementReply::Rejected;
        }
        let pin = {
            let runtime = self.runtime.lock().await;
            if !admitted
                .continuity
                .selected_capabilities
                .contains(wire::CAPABILITY_IMBUE_V1)
                || imbuement_actor(&runtime, admitted).is_none()
            {
                return ImbuementReply::Rejected;
            }
            runtime.content_pin().activation_sequence()
        };
        // An accepted apply or clear replays before any handle or content resolution.
        let binding: [u8; 32] = Sha256::digest(payload).into();
        if request.action != ImbuementAction::Query {
            match self
                .root
                .read_imbuement_command(self.character, admitted.game_session_id, id, binding)
                .await
            {
                Ok(Some(result)) => return encode(&reply(result)),
                Ok(None) => (),
                Err(ImbuementWriteError::Unavailable(error)) => {
                    super::command_write::record_prewrite_read_error(&error);
                    return ImbuementReply::Unavailable;
                }
                Err(_) => return ImbuementReply::Rejected,
            }
        }
        // Only a carried, unequipped instance can be a main backpack direct entry; the owner
        // read below decides that, so every other handle is the same NOT_ALLOWED.
        let expanded = admitted
            .continuity
            .selected_capabilities
            .contains(wire::CAPABILITY_IMBUEMENT_SCROLL_CATALOGUE_V1);
        let success_chance = admitted
            .continuity
            .selected_capabilities
            .contains(wire::CAPABILITY_IMBUEMENT_SUCCESS_CHANCE_V1);
        let (decision, instance, blank) = match views.resolve(request.item) {
            Some(key @ ItemKey::Instance(instance)) if views.equipped_slot(&key).is_none() => {
                let target = match self
                    .root
                    .read_imbuement_target(self.character, fence.character_id, instance)
                    .await
                {
                    Ok(target) => target,
                    Err(error) => {
                        super::command_write::record_prewrite_read_error(&error);
                        return ImbuementReply::Unavailable;
                    }
                };
                let runtime = self.runtime.lock().await;
                if runtime.content_pin().activation_sequence() != pin {
                    return ImbuementReply::Unavailable;
                }
                let generation = self.active_generation.filter(|generation| {
                    generation.activation_sequence() == pin
                        && generation.identity().world_id() == runtime.content_pin().world_id()
                });
                let blank = target.as_ref().is_some_and(|target| {
                    target.definition.production_key
                        == format!("oteryn:item.tibia.i{BLANK_IMBUEMENT_SCROLL_ITEM_ID}")
                });
                let mut allowance = target.as_ref().and_then(|target| {
                    if blank {
                        return Some(blank_scroll_allowance());
                    }
                    let definition = &target.definition;
                    let policy = generation?
                        .native_gameplay()?
                        .item_policy(&definition.production_key, &definition.revision_ref)?;
                    let record = policy.record();
                    let actual = &record.production_definition;
                    (record.admission.materializable
                        && actual.family == definition.family
                        && actual.production_key == definition.production_key
                        && actual.revision_ref == definition.revision_ref)
                        .then(|| allowance(&record.semantics.imbuement))
                        .flatten()
                });
                if !expanded && let Some(allowance) = &mut allowance {
                    // Retain the original family/tier indices for pre-catalogue clients.
                    if blank {
                        allowance.offers.retain(|offer| offer.family <= 20);
                    } else {
                        for offer in &mut allowance.offers {
                            offer.family = match offer.family {
                                21..=25 => 2,
                                26 => 13,
                                other => other,
                            };
                        }
                        allowance
                            .offers
                            .sort_by_key(|offer| (offer.family, offer.tier));
                        allowance
                            .offers
                            .dedup_by_key(|offer| (offer.family, offer.tier));
                    }
                }
                let applied = target.as_ref().map_or(&[][..], |t| t.applied.as_slice());
                if !expanded && applied.iter().any(|row| row.category >= 20) {
                    return encode(&reply(ImbuementResult::NotAllowed));
                }
                (
                    decide(request.action, allowance.as_ref(), applied),
                    instance,
                    blank,
                )
            }
            _ => return encode(&reply(ImbuementResult::NotAllowed)),
        };
        let (write, premium, learning) = match decision {
            Decision::Reply(reply) => return encode_selected(&reply, success_chance),
            Decision::Apply { slot, offer } => {
                let Some(recipe) = imbuement_recipe(offer.family, offer.tier) else {
                    return encode(&reply(ImbuementResult::NotAllowed));
                };
                let materials = recipe
                    .materials
                    .iter()
                    .map(|&(key, count)| ImbuementMaterialNeed {
                        production_key: key.into(),
                        count,
                    })
                    .collect();
                let write = if blank {
                    let Some(scroll) = oteryn_gameplay_items::imbuement::scroll_for_imbuement(
                        offer.family,
                        offer.tier,
                    ) else {
                        return encode(&reply(ImbuementResult::NotAllowed));
                    };
                    ImbuementWrite::Inscribe {
                        category: offer.family - 1,
                        imbuement_key: recipe.key.into(),
                        imbuement_revision: IMBUEMENT_CATALOGUE_REVISION.into(),
                        tier: offer.tier,
                        gold: recipe.apply_gold,
                        materials,
                        output: TypedDefinitionRef {
                            family: "Item".into(),
                            production_key: format!("oteryn:item.tibia.i{}", scroll.item_id),
                            revision_ref: "definition-r1".into(),
                        },
                    }
                } else {
                    ImbuementWrite::Apply {
                        slot,
                        category: offer.family - 1,
                        imbuement_key: recipe.key.into(),
                        imbuement_revision: IMBUEMENT_CATALOGUE_REVISION.into(),
                        tier: offer.tier,
                        gold: recipe.apply_gold,
                        materials,
                    }
                };
                (
                    write,
                    recipe.requires_premium,
                    Some((offer.family, offer.tier)),
                )
            }
            Decision::Clear { slot } => (
                ImbuementWrite::Clear {
                    slot,
                    gold: IMBUEMENT_CLEAR_GOLD,
                },
                false,
                None,
            ),
        };
        let Some(actor) = admitted.runtime_actor else {
            return ImbuementReply::Rejected;
        };
        let native = {
            let mut runtime = self.runtime.lock().await;
            let Some(index) = pinned_index(&runtime, self.active_generation) else {
                return ImbuementReply::Unavailable;
            };
            let reach = super::bundle_map_position(&mut runtime, self.movement_cells(), actor)
                .is_some_and(|at| shrine_in_reach(&at, index));
            if !reach {
                return encode(&reply(ImbuementResult::RequirementNotMet));
            }
            let Some(native) = self.active_generation.and_then(|g| g.native_gameplay()) else {
                return ImbuementReply::Unavailable;
            };
            native
        };
        if premium
            && !self
                .session_premium_gate(admitted.game_session_id)
                .await
                .premium_current()
        {
            return encode(&reply(ImbuementResult::RequirementNotMet));
        }
        let Ok(Some(current)) = self.current_quest_fence(admitted.game_session_id).await else {
            return ImbuementReply::Unavailable;
        };
        if current.item_fence() != fence {
            return ImbuementReply::Rejected;
        }
        if let Some((family, tier)) = learning {
            let requirement = match knowledge::requirement(family, tier) {
                Ok(rule) => rule,
                Err(_) => return ImbuementReply::Unavailable,
            };
            let Ok(copy) = self
                .root
                .read_character_quest_state(self.character, current.character_id)
                .await
            else {
                return ImbuementReply::Unavailable;
            };
            // The following durable write checks the same Character revision. A
            // concurrent quest write makes the command stale, never a free grant.
            if copy.character_revision() != Some(current.expected_character_revision) {
                return ImbuementReply::Rejected;
            }
            if !knows_shrines(&copy)
                || ((tier == 3 || requirement.is_some())
                    && !quest_learning_permits(family, tier, requirement, &copy))
            {
                return encode(&reply(ImbuementResult::RequirementNotMet));
            }
        }
        let Ok(Some(bag)) = self
            .root
            .read_character_backpack(self.character, current.character_id)
            .await
        else {
            return ImbuementReply::Unavailable;
        };
        let derived =
            |tag: &[u8]| super::npc_trade_command::derived(tag, admitted.game_session_id, id);
        let Some(index) = native.item_index() else {
            return ImbuementReply::Unavailable;
        };
        let coin = |key: &str| {
            Some(TypedDefinitionRef {
                family: "Item".into(),
                production_key: key.into(),
                revision_ref: index.revision(key)?.into(),
            })
        };
        let [gold_key, platinum_key, crystal_key] = IMBUEMENT_ITEMS.coins;
        let (Some(gold), Some(platinum), Some(crystal), Ok(backpack)) = (
            coin(gold_key),
            coin(platinum_key),
            coin(crystal_key),
            generation_item_facts(native, &bag.backpack.definition),
        ) else {
            return ImbuementReply::Unavailable;
        };
        let command = ImbuementCommand {
            transaction_id: derived(b"oteryn:imbuement-transaction:v1"),
            event_id: derived(b"oteryn:imbuement-event:v1"),
            command_id: id,
            binding,
            content_digest: native.source_digest(),
            item: instance,
            write,
            coins: FeeChangeFacts {
                item_instance_ids: [
                    derived(b"oteryn:imbuement-change-0"),
                    derived(b"oteryn:imbuement-change-1"),
                ],
                platinum,
                gold,
                crystal,
                backpack,
            },
            occurred_at_unix_ms: super::npc_trade_command::unix_ms_now(),
        };
        let use_command = UseCommand {
            game_session_id: admitted.game_session_id,
            command_id: id,
            item_fence: Some(fence),
        };
        if !self.bind_use_receipt_owner(
            use_command,
            Some(super::session_ingress::UseReceipt::Imbuement { binding }),
        ) {
            return ImbuementReply::Rejected;
        }
        #[cfg(test)]
        if let Ok(barrier) = IMBUEMENT_WRITE_CHECKOUT_BARRIER.try_with(std::sync::Arc::clone) {
            barrier.0.notify_one();
            barrier.1.notified().await;
        }
        let write = self.root.commit_imbuement_command(self.character, self.holder, current, command);
        #[cfg(test)]
        let write = super::command_write::test_use_writer(write);
        match write.await {
            Ok(result) => {
                #[cfg(test)]
                if IMBUEMENT_LOST_ACK.try_with(|()| ()).is_ok() {
                    return ImbuementReply::Unavailable;
                }
                encode(&reply(result))
            }
            Err(ImbuementWriteError::Unavailable(
                crate::durability::DurabilityError::CommitRejected
                | crate::durability::DurabilityError::CommitTransactionTimeout,
            )) => ImbuementReply::Rejected,
            Err(ImbuementWriteError::Unavailable(error)) if super::checkout_outcome(&error).is_some() => {
                // The holder refused checkout before the writer could start.
                // Redispatch must not inherit this unissued receipt binding.
                if !super::current_write().has_issued_write() {
                    self.states.command_ingress.clear_unissued_imbuement(
                        CommandRef::new(admitted.game_session_id, ordinal),
                        binding,
                    );
                }
                super::command_write::record_prewrite_read_error(&error);
                ImbuementReply::Rejected
            }
            Err(ImbuementWriteError::Unavailable(_)) => ImbuementReply::Unavailable,
            Err(_) => ImbuementReply::Rejected,
        }
    }
}

fn quest_learning_permits(
    family: u8,
    tier: u8,
    requirement: Option<&knowledge::Rule>,
    copy: &crate::durability::quest_state::QuestStateCopy,
) -> bool {
    let completed = requirement.map(|rule| {
        rule.permits(|quest| {
            copy.states()
                .get(quest)
                .is_some_and(|state| state.completed)
        })
    });
    if tier == 3 {
        // The canonical completed programme and the individual branch unlocks are
        // alternative earned proofs. An absent completion rule grants no unlock.
        unlocks::powerful(family, copy) || completed == Some(true)
    } else {
        completed != Some(false)
    }
}

fn encode(reply: &wire::ImbuementReply) -> ImbuementReply {
    wire::encode_imbuement_reply(reply).map_or(ImbuementReply::Unavailable, ImbuementReply::Payload)
}

/// The per-offer success percentages of a query window (capability 491), read from the
/// tier rules that the apply path enforces. `None` names an offer tier with no rule.
pub(super) fn offer_success_percents(reply: &wire::ImbuementReply) -> Option<Vec<u8>> {
    reply.window.as_ref().map_or(Some(Vec::new()), |window| {
        window
            .offers
            .iter()
            .map(|offer| {
                let index = usize::from(offer.tier.checked_sub(1)?);
                IMBUEMENT_TIER_RULES
                    .get(index)
                    .map(|rules| rules.success_percent)
            })
            .collect()
    })
}

/// A query window carries the per-offer success percentages only for a session that
/// selected capability 491; every other reply is the V1 bytes.
fn encode_selected(reply: &wire::ImbuementReply, success_chance: bool) -> ImbuementReply {
    if !success_chance {
        return encode(reply);
    }
    let Some(success) = offer_success_percents(reply) else {
        return ImbuementReply::Unavailable;
    };
    wire::encode_imbuement_reply_with_success(reply, &success)
        .map_or(ImbuementReply::Unavailable, ImbuementReply::Payload)
}

/// A zero-slot window sends the client to item selection before any handle is named.
pub(super) fn shrine_picker_reply(admitted: AdmittedSession) -> Option<Vec<u8>> {
    let picker = wire::ImbuementReply {
        result: ImbuementResult::Ok,
        window: Some(wire::ImbuementWindow {
            slot_count: 0,
            applied: Vec::new(),
            offers: Vec::new(),
            clear_gold: u32::try_from(IMBUEMENT_CLEAR_GOLD).unwrap_or(u32::MAX),
        }),
    };
    let success_chance = admitted
        .continuity
        .selected_capabilities
        .contains(wire::CAPABILITY_IMBUEMENT_SUCCESS_CHANCE_V1);
    let ImbuementReply::Payload(payload) = encode_selected(&picker, success_chance) else {
        return None;
    };
    Some(payload)
}

macro_rules! authority_methods {
    () => {
        fn imbuement_command(
            &self,
            _admitted: $crate::gameplay_transport::connection::AdmittedSession,
            _id: u64,
            _kind: u32,
            _payload: &[u8],
            _views: Option<&$crate::gameplay_transport::item_view::SessionItemView>,
        ) -> impl std::future::Future<Output = $crate::gameplay_transport::imbuement::ImbuementReply>
        {
            async { $crate::gameplay_transport::imbuement::ImbuementReply::Rejected }
        }

        fn use_imbuing_shrine(
            &self,
            _admitted: $crate::gameplay_transport::connection::AdmittedSession,
            _target: &oteryn_protocol_oteryn::world_object::WorldObjectTarget,
        ) -> impl std::future::Future<
            Output = Option<$crate::gameplay_transport::connection::UseOutcome>,
        > {
            async { None }
        }
    };
}
pub(super) use authority_methods;
macro_rules! composed_methods {
    () => {
        async fn imbuement_command(
            &self,
            admitted: connection::AdmittedSession,
            id: u64,
            kind: u32,
            payload: &[u8],
            views: Option<&item_view::SessionItemView>,
        ) -> imbuement::ImbuementReply {
            self.imbuement_wire(admitted, id, kind, payload, views)
                .await
        }

        async fn use_imbuing_shrine(
            &self,
            admitted: connection::AdmittedSession,
            target: &oteryn_protocol_oteryn::world_object::WorldObjectTarget,
        ) -> Option<connection::UseOutcome> {
            self.imbuing_shrine_use(admitted, target).await
        }
    };
}
pub(super) use composed_methods;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "imbuement_tests.rs"]
mod tests;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod knowledge_gate_tests {
    use super::*;
    use crate::domain::{CharacterId, CharacterRevision};
    use crate::durability::quest_state::{CommittedQuestTransition, QuestCause, QuestStateCopy};
    use crate::foundation::{CommandRef, GameSessionId};
    use oteryn_gameplay_quests::quest::QuestTrackChange;

    fn earned(quest: &str, completes: bool, boss: Option<&str>) -> Result<QuestStateCopy, String> {
        let id = [1, 0, 0, 0, 0, 0, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 1];
        let mut copy = QuestStateCopy::default();
        let receipt = CommittedQuestTransition {
            hoard_reward: None,
            reward_roll: None,
            character_id: CharacterId::from_bytes(id).map_err(|e| format!("{e:?}"))?,
            cause: QuestCause::Command(CommandRef::new(
                GameSessionId::decode(&id).map_err(|e| format!("{e:?}"))?,
                CommandId::new(1).map_err(|e| format!("{e:?}"))?,
            )),
            transition_key: "oteryn:quest-callback/imbuement-learning".into(),
            quest_key: quest.into(),
            original_character_revision: CharacterRevision::new(1).map_err(|e| format!("{e:?}"))?,
            committed_character_revision: CharacterRevision::new(2)
                .map_err(|e| format!("{e:?}"))?,
            pinned_content_revision: "content-1".into(),
            definition_hash: [7; 32],
            completes,
            changes: boss
                .map(|boss| QuestTrackChange {
                    track: format!(
                        "oteryn:quest-progress/quest/u11_02/forgotten_knowledge/{boss}_killed"
                    ),
                    before: 0,
                    after: 1,
                })
                .into_iter()
                .collect(),
            experience: None,
        };
        assert!(copy.apply(&receipt));
        Ok(copy)
    }

    #[test]
    fn powerful_learning_accepts_either_earned_route_and_requires_positive_proof()
    -> Result<(), String> {
        let forgotten = "oteryn:quest.forgotten_knowledge_quest";
        let requirement = knowledge::requirement(3, 3)?;
        assert!(requirement.is_some());
        let boss_only = earned(forgotten, false, Some("lady_tenebris"))?;
        assert!(quest_learning_permits(3, 3, requirement, &boss_only));
        let completed_only = earned(forgotten, true, None)?;
        assert!(quest_learning_permits(3, 3, requirement, &completed_only));
        let neither = QuestStateCopy::default();
        assert!(!knows_shrines(&neither));
        assert!(!quest_learning_permits(3, 3, requirement, &neither));
        let wrong_boss = earned(forgotten, false, Some("lloyd"))?;
        assert!(!quest_learning_permits(3, 3, requirement, &wrong_boss));
        let heart = earned("oteryn:quest.heart_of_destruction_quest", true, None)?;
        assert!(quest_learning_permits(
            18,
            3,
            knowledge::requirement(18, 3)?,
            &heart
        ));
        for family in 21..=26 {
            let rule = knowledge::requirement(family, 3)?;
            assert!(rule.is_none());
            assert!(!quest_learning_permits(family, 3, rule, &neither));
            assert!(!quest_learning_permits(family, 3, rule, &completed_only));
        }
        let dragon_king = earned(forgotten, false, Some("dragonking"))?;
        assert!(quest_learning_permits(21, 3, None, &dragon_king));
        for tier in [1, 2] {
            let rule = knowledge::requirement(3, tier)?;
            assert!(rule.is_none());
            assert!(quest_learning_permits(3, tier, rule, &neither));
        }
        Ok(())
    }
}
