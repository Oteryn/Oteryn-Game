//! MOUNTTAME: carried item USE on a current creature or map machine.
mod music_box_cues;
pub(super) mod quest_objects;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct EarnedAchievements {
    #[serde(rename = "monk")]
    _monk: serde::de::IgnoredAny,
    #[serde(rename = "lost_palace")]
    _lost_palace: serde::de::IgnoredAny,
    #[serde(rename = "wrath")]
    _wrath: serde::de::IgnoredAny,
    #[serde(rename = "dance")]
    _dance: serde::de::IgnoredAny,
    #[serde(rename = "thornfire")]
    _thornfire: serde::de::IgnoredAny,
    taming: String,
    #[serde(rename = "basin")]
    _basin: serde::de::IgnoredAny,
    #[serde(rename = "all_basins")]
    _all_basins: serde::de::IgnoredAny,
    #[serde(rename = "fire_earth")]
    _fire_earth: serde::de::IgnoredAny,
    #[serde(rename = "phant")]
    _phant: serde::de::IgnoredAny,
    #[serde(rename = "dance_before")]
    _dance_before: serde::de::IgnoredAny,
    #[serde(rename = "dance_after")]
    _dance_after: serde::de::IgnoredAny,
    #[serde(rename = "dance_mission")]
    _dance_mission: serde::de::IgnoredAny,
    #[serde(rename = "dance_questline")]
    _dance_questline: serde::de::IgnoredAny,
    #[serde(rename = "wrath_before")]
    _wrath_before: serde::de::IgnoredAny,
    #[serde(rename = "wrath_after")]
    _wrath_after: serde::de::IgnoredAny,
    #[serde(rename = "wrath_mission")]
    _wrath_mission: serde::de::IgnoredAny,
    #[serde(rename = "wrath_potion")]
    _wrath_potion: serde::de::IgnoredAny,
}

// A malformed embedded record is a build defect.
#[allow(clippy::expect_used)]
static EARNED: std::sync::LazyLock<EarnedAchievements> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../content/quests/earned-achievements.json"
    ))
    .expect("invalid embedded quests/earned-achievements.json")
});

#[cfg(test)]
#[test]
fn loads_earned() {
    assert!(!EARNED.taming.is_empty());
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct TamingEvents {
    station_escape: String,
}

// A malformed embedded record is a build defect.
#[allow(clippy::expect_used)]
static TAMING_EVENTS: std::sync::LazyLock<TamingEvents> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../content/cosmetics/taming-events.json"
    ))
    .expect("invalid embedded cosmetics/taming-events.json")
});

#[cfg(test)]
#[test]
fn loads_taming_events() {
    assert!(
        rules()
            .iter()
            .any(|rule| rule.creature_key == TAMING_EVENTS.station_escape)
    );
}

use super::{
    ComposedFreshAdmission,
    connection::{UseCommand, UseOutcome},
    item_view::ItemKey,
    quest_callbacks::QuestToolUse,
    world_map::{MapTargetRefusal, MapViewSource, resolve_map_target},
};
use crate::content::item_ref::ItemDefinitionIndex;
use crate::content::native_gameplay::mount_taming::{PROVENANCE, TamingRule, rules};
use crate::domain::appearance::{AppearanceContent, EarnedCosmetic, UnlockFact};
use crate::durability::account_achievement::{AchievementGrantRequest, AchievementSourceEvent};
use crate::durability::item_use::mount_taming::{MountTamingRequest, MountTamingWriteError};
use crate::durability::item_use::{ItemUseError, ItemUseFlaskPlan, ItemUseKind, ItemUseRequest};
use crate::foundation::{
    ChannelRuntimeV1, CommandId, CommandRef, ExactActorRef, RuntimeScopeRefV1,
    ScopeOwnershipGeneration,
};
use crate::map::overlay::TilePos;
use crate::map::view::{self, MapEntryKey, MapFacts};
use oteryn_gameplay_entities::carrier::runtime_actor_source_reservation::{
    ScopeCreatureReservationProof, source_reservation_seal,
};
use oteryn_protocol_oteryn::world_map::{MAP_TARGET_BYTES, MapDefinition};
use oteryn_protocol_oteryn::world_object::{
    MapUseTarget, UseDisposition, UseIntent, UseTarget, WorldObjectTarget, encode_item_use_intent,
};
use oteryn_simulation_determinism::{
    DecisionOccurrenceId, GameplayDecisionRoot, deterministic_decision_u64,
};
use sha2::{Digest, Sha256};
use std::sync::Arc;

fn outcome(disposition: UseDisposition) -> UseOutcome {
    UseOutcome {
        disposition,
        ..UseOutcome::rejected()
    }
}

fn item_rule(source: &str, target: &str) -> Option<&'static TamingRule> {
    rules().iter().find(|rule| {
        rule.single_item_use()
            && rule.item_key == source
            && rule.target_item_key.as_deref() == Some(target)
    })
}

pub(super) struct WorldTamingTarget {
    pub rule: &'static TamingRule,
    placement_digest: [u8; 32],
    generation: u64,
}

impl WorldTamingTarget {
    // The existing removal fence is unique per subject. A machine stays in place,
    // so each carried consumable supplies its own subject at this placement.
    pub(super) fn receipt_identity(&self, source_item: [u8; 16]) -> [u8; 16] {
        let digest = Sha256::new()
            .chain_update(self.placement_digest)
            .chain_update(source_item)
            .finalize();
        let mut identity = [0; 16];
        identity.copy_from_slice(&digest[..16]);
        identity
    }
}

// Classify the base placement even if a replay has an old revision or
// its carried tool handle has disappeared. Fresh admission validates both.
fn is_world_machine(
    index: &ItemDefinitionIndex,
    overlay: &crate::map::overlay::ChannelOverlay,
    facts: &impl MapFacts,
    target: &WorldObjectTarget,
) -> Option<()> {
    let placement: &[u8; MAP_TARGET_BYTES] = target.placement.as_slice().try_into().ok()?;
    let key = u64::from_be_bytes(placement[32..].try_into().ok()?);
    let (pos, ordinal) = view::placement_of(key)?;
    let tile = overlay.base().tile(pos.x, pos.y, pos.floor)?;
    let (&id, _) = tile
        .ids()
        .iter()
        .zip(tile.depths())
        .filter(|(_, depth)| **depth == 0)
        .nth(usize::from(ordinal))?;
    let entry = facts.base_entry(pos, ordinal, id)?;
    let MapDefinition::Item(reference) = entry.definition else {
        return None;
    };
    let (key, _) = index.definition_at(reference)?;
    (!entry.pickupable
        && rules().iter().any(|rule| {
            rule.single_item_use()
                && rule.item_key != key
                && rule.target_item_key.as_deref() == Some(key)
        }))
    .then_some(())
}

pub(super) fn world_item_rule(
    source: &str,
    index: &ItemDefinitionIndex,
    map: &MapViewSource<'_, impl MapFacts>,
    actor: TilePos,
    target: &WorldObjectTarget,
) -> Result<Option<WorldTamingTarget>, UseDisposition> {
    let Some(rule) = rules().iter().find(|rule| {
        rule.single_item_use()
            && rule.item_key == source
            && rule
                .target_item_key
                .as_deref()
                .is_some_and(|key| key != source)
    }) else {
        return Ok(None);
    };
    let resolved = resolve_map_target(map, target, |_| None::<()>).map_err(|err| match err {
        MapTargetRefusal::StateRevisionMismatch => UseDisposition::StaleState,
        MapTargetRefusal::Use(disposition) => disposition,
    })?;
    let pos = resolved.pos;
    let placement_key = resolved.placement_key;
    let nothing = UseDisposition::NothingToUse;
    let target_key = rule.target_item_key.as_deref().ok_or(nothing)?;
    let reference = index
        .revision(target_key)
        .and_then(|revision| index.definition_ref("Item", target_key, revision))
        .ok_or(nothing)?;
    let tile = view::compose_tile(map.overlay, map.facts, pos)
        .map_err(|_| UseDisposition::StaleState)?
        .ok_or(nothing)?;
    if !tile.entries.iter().any(|entry| {
        entry.source.key() == MapEntryKey::Base(placement_key)
            && entry.facts.definition == MapDefinition::Item(reference)
            && !entry.facts.pickupable
    }) {
        return Err(nothing);
    }
    if !super::map_door::reachable(actor, pos) {
        return Err(UseDisposition::TooFar);
    }
    let placement_digest = Sha256::new()
        .chain_update(map.overlay.base().digest())
        .chain_update(map.reset_epoch.to_be_bytes())
        .chain_update(placement_key.to_be_bytes())
        .finalize()
        .into();
    let generation = map
        .facts
        .object_revision(placement_key)
        .checked_add(1)
        .ok_or(UseDisposition::StaleState)?;
    Ok(Some(WorldTamingTarget {
        rule,
        placement_digest,
        generation,
    }))
}

pub(super) struct Receipt {
    binding: [u8; 32],
    subject: Option<TamingSubject>,
}

impl Receipt {
    pub(super) fn has_reserved_subject(&self) -> bool {
        self.subject.is_some()
    }
}

struct TamingSubject {
    actor: ExactActorRef,
    event: [u8; 16],
    binding: [u8; 32],
    content: [u8; 32],
    rule: &'static TamingRule,
}

impl source_reservation_seal::Sealed for TamingSubject {}

impl ScopeCreatureReservationProof for TamingSubject {
    fn scope(&self) -> (RuntimeScopeRefV1, ScopeOwnershipGeneration) {
        (self.actor.runtime_scope(), self.actor.scope_generation())
    }

    fn event_identity(&self) -> [u8; 16] {
        self.event
    }

    fn source_binding_digest(&self) -> [u8; 32] {
        self.binding
    }

    fn affected_creatures(&self) -> &[ExactActorRef] {
        std::slice::from_ref(&self.actor)
    }

    fn current_for(&self, runtime: &ChannelRuntimeV1) -> bool {
        runtime.content_pin().server_artifact_digest() == self.content
            && runtime.matches_live_creature_identity(self.actor, self.rule.creature_key.as_bytes())
    }
}

impl TamingSubject {
    fn settle(&self, runtime: &mut ChannelRuntimeV1, outcome: Option<u8>) -> Option<()> {
        // Recovery can follow a successful live projection whose result was lost.
        if !self.current_for(runtime) {
            return Some(());
        }
        let remove = match outcome {
            Some(outcome) => self.rule.effects(outcome)?.1,
            None => false,
        };
        if !runtime.actor_spell_reserved(self.actor) {
            return (!remove).then_some(());
        }
        let reservation = runtime.prepare_scope_creature_reservation(self).ok()?;
        if remove {
            runtime
                .remove_scope_creature_after_observed_outcome(
                    reservation,
                    self,
                    self.actor,
                    &self.rule.creature_key,
                    self.content,
                )
                .ok()
        } else {
            runtime
                .release_scope_creatures_after_observed_outcome(reservation, self)
                .ok()
        }
    }
}

#[cfg(test)]
tokio::task_local! {
    pub(super) static STALL_MOUNT_TAMING_COMMIT: std::cell::Cell<bool>;
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn recover_mount_taming(
        &self,
        command: CommandRef,
        fence: crate::durability::item_transfer::CurrentCharacterItemFence,
        retained: &Receipt,
    ) -> Option<()> {
        let outcome = self
            .root
            .read_mount_taming_receipt(self.character, fence, command, retained.binding)
            .await
            .ok()?
            .map(|receipt| receipt.outcome);
        let ingress = &self.states.command_ingress;
        if !ingress.pending_reconciliation(command) {
            return Some(());
        }
        if let Some(subject) = &retained.subject {
            let mut runtime = self.runtime.lock().await;
            subject.settle(&mut runtime, outcome)?;
        }
        ingress.complete_item_use(
            command,
            if outcome.is_some() {
                UseDisposition::Committed
            } else {
                UseDisposition::Rejected
            },
        )
    }

    pub(in crate::gameplay_transport) fn is_mount_taming_machine(
        &self,
        intent: &UseIntent,
    ) -> bool {
        if matches!(
            intent.target,
            UseTarget::Item(_) | UseTarget::ItemByDefinition(_)
        ) && let Some(MapUseTarget::Object(target)) = &intent.use_with_map_item
            && let Some(map) = self.bundle_map()
            && let Some(index) = self
                .active_generation
                .and_then(crate::content::ActiveGeneration::native_gameplay)
                .and_then(|native| native.item_index())
        {
            is_world_machine(index, &map.overlay, &map.facts.pinned(), target).is_some()
        } else {
            false
        }
    }

    pub(in crate::gameplay_transport) async fn tame_mount_impl(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: UseIntent,
        source: Option<ItemKey>,
        item_target: Option<ItemKey>,
        visible: bool,
    ) -> Result<Option<UseOutcome>, ()> {
        if intent.use_with_position.is_some() {
            return self
                .use_quest_tool_object(actor, command, &intent, source, item_target)
                .await;
        }
        let world_object = matches!(intent.use_with_map_item, Some(MapUseTarget::Object(_)));
        let world_machine = self.is_mount_taming_machine(&intent);
        // Machine receipts have their own durable owner. Reconcile them before
        // quest work or fresh input admission, including after tool consumption.
        if !world_machine {
            if world_object
                && let Some(result) = self
                    .use_carried_quest_item(actor, command, &intent, source, None, None, false)
                    .await?
            {
                return Ok(Some(result));
            }
            if let Some(result) = self
                .use_quest_tool_object(actor, command, &intent, source, item_target)
                .await?
            {
                return Ok(Some(result));
            }
        }
        match self
            .tame(
                actor,
                command,
                intent,
                (source, item_target),
                visible,
                world_machine,
            )
            .await
        {
            Ok(value) => {
                if world_machine && value.is_none() {
                    self.mark_use_receipt(command, None);
                }
                Ok(value.map(outcome))
            }
            Err(Some(disposition)) => Ok(Some(outcome(disposition))),
            Err(None) => Err(()),
        }
    }

    /// Carried quest tools use the registered World receipt and exact selected custody.
    pub(super) async fn use_quest_tool_object(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: &UseIntent,
        source: Option<ItemKey>,
        item_target: Option<ItemKey>,
    ) -> Result<Option<UseOutcome>, ()> {
        let source = match (&intent.target, source) {
            (UseTarget::Item(_), Some(ItemKey::Instance(item))) => Some(item),
            (UseTarget::ItemByDefinition(_), None) => None,
            _ => return Ok(None),
        };
        let Some(map) = self.bundle_map() else {
            return Ok(None);
        };
        use super::quest_callbacks::{matches, native, tile};
        use crate::map::view::placement_key;
        use oteryn_gameplay_quests::quest::world_callbacks::Position;

        let callbacks = self.callback_content();
        let authored_target;
        let (target, added_key) = match (
            &intent.use_with_map_item,
            intent.use_with_position,
            item_target,
        ) {
            (Some(MapUseTarget::Object(target)), _, _) => (Some(target), None),
            (Some(MapUseTarget::Item(_)), None, Some(ItemKey::MapAdded(key))) => (None, Some(key)),
            (None, Some(position), _) if source.is_some() => {
                let Some(target) = fluid_pour_target(map, callbacks, position) else {
                    return Ok(None);
                };
                authored_target = target;
                (Some(&authored_target), None)
            }
            (None, None, _) if intent.use_with.is_none() => (None, None),
            _ => return Ok(None),
        };
        let direct = target.is_none() && added_key.is_none();
        let mut tools = Vec::new();
        if let Some(target) = target {
            let view = super::world_map::MapViewSource {
                overlay: &map.overlay,
                facts: &map.facts,
                content_generation: self
                    .active_generation
                    .ok_or(())?
                    .identity()
                    .client_artifact_digest(),
                reset_epoch: self.reset_epoch,
            };
            let Ok(resolved) = super::world_map::resolve_map_target(&view, target, |_| None::<()>)
            else {
                return Ok(None);
            };
            tools.extend(callbacks.iter().filter_map(|callback| {
                (quest_objects::accepts(callback)
                    && (intent.use_with_position.is_none()
                        || callback.effects.pour_fluid.is_some())
                    && matches(map, callback, resolved.placement_key))
                .then_some((
                    callback.item_on_target.as_ref()?,
                    resolved.placement_key,
                    callback.effects.pour_fluid,
                    callback.effects.weapon_destruction.is_some(),
                ))
            }));
        } else if let Some(key) = added_key {
            tools.extend(callbacks.iter().filter_map(|callback| {
                (quest_objects::accepts(callback) && matches(map, callback, key)).then_some((
                    callback.item_on_target.as_ref()?,
                    key,
                    callback.effects.pour_fluid,
                    callback.effects.weapon_destruction.is_some(),
                ))
            }));
        } else {
            let runtime = self.runtime.lock().await;
            let Some(at) = runtime
                .read_actor_position(actor)
                .ok()
                .and_then(|p| native(p.position()))
            else {
                return Ok(None);
            };
            let actor_position = Position {
                x: at.x,
                y: at.y,
                floor: at.floor,
            };
            tools.extend(callbacks.iter().filter_map(|callback| {
                if !callback.admits_direct_use(actor_position) {
                    return None;
                }
                let (position, ordinal) = if let Some(anchor) = callback.direct_native_tool_anchor()
                {
                    (anchor.position, anchor.ordinal)
                } else {
                    (
                        callback.selector.position?,
                        u8::try_from(callback.selector.ordinal?).ok()?,
                    )
                };
                let key = placement_key(tile(position), ordinal)?;
                matches(map, callback, key).then_some((
                    callback.item_on_target.as_ref()?,
                    key,
                    callback.effects.pour_fluid,
                    callback.effects.weapon_destruction.is_some(),
                ))
            }));
        }
        let shown_key = match target {
            Some(target) => target
                .placement
                .get(32..40)
                .and_then(|bytes| <[u8; 8]>::try_from(bytes).ok())
                .map(u64::from_be_bytes),
            None => added_key,
        };
        if tools.is_empty() {
            let Some(key) = shown_key else {
                return Ok(None);
            };
            let rest = self.use_unmatched_tool(actor, command, intent, source, (key, target));
            if let Some(answer) = Box::pin(rest).await? {
                return Ok(Some(answer));
            }
            return Ok(self
                .use_tool_script(actor, command, intent, source, key)
                .await);
        }
        let Some(fence) = command.item_fence else {
            return Ok(Some(outcome(UseDisposition::Rejected)));
        };
        // The receipt read above has just given the holder back, so another owner can
        // hold it now. Wait for it before any write instead of refusing the USE.
        let retry = super::AdmissionRetryBudget::for_command(self.root);
        let inventory = super::item_craft::retry_item_use_holder(&retry, async || {
            self.use_inventory(fence).await
        })
        .await
        // Nothing is written yet: a holder busy to the end repeats the command, any other
        // failed read is an ordinary refusal.
        .map_err(|error| {
            if let crate::durability::item_use::ItemUseError::Unavailable(error) = error {
                crate::gameplay_transport::command_write::record_prewrite_read_error(&error);
            }
        })?;
        drop(retry);
        let selected = inventory
            .backpack
            .iter()
            .flat_map(|bag| &bag.entries)
            .chain(inventory.nested.iter().map(|(_, entry)| entry))
            .map(|entry| &entry.item)
            .chain(&inventory.equipment)
            .find_map(|item| {
                let (required, key, _, roll) =
                    tools.iter().copied().find(|(required, _, fluid, _)| {
                        quest_objects::is_required_tool(required, &item.definition.production_key)
                            && fluid.is_none_or(|subtype| {
                                source == Some(item.item_instance_id)
                                    && inventory.fluids.get(&item.item_instance_id)
                                        == Some(&subtype)
                            })
                    })?;
                let definition = self
                    .active_generation
                    .and_then(crate::content::ActiveGeneration::native_gameplay)
                    .and_then(|native| native.item_index())
                    .and_then(|index| {
                        index.definition_ref(
                            &item.definition.family,
                            &item.definition.production_key,
                            &item.definition.revision_ref,
                        )
                    });
                quest_objects::matches_source(
                    &intent.target,
                    source,
                    item.item_instance_id,
                    definition,
                )
                .then_some((item, required, key, roll))
            });
        let Some((selected, required, key, roll)) = selected else {
            if tools
                .iter()
                .all(|(tool, _, _, _)| super::world_respawns::timira_water::is_dump_tool(tool))
            {
                return Ok(None);
            }
            if let Some(key) = shown_key {
                let rest = self.use_unmatched_tool(actor, command, intent, source, (key, target));
                if let Some(answer) = Box::pin(rest).await? {
                    return Ok(Some(answer));
                }
                if let Some(answer) = self
                    .use_tool_script(actor, command, intent, source, key)
                    .await
                {
                    return Ok(Some(answer));
                }
            }
            // A hotkey for this quest's own missing tool has no carried source.
            // The ordinary craft fallback would request a map resync for it.
            if let UseTarget::ItemByDefinition(wanted) = intent.target
                && let Some((key, _)) = self
                    .active_generation
                    .and_then(crate::content::ActiveGeneration::native_gameplay)
                    .and_then(|native| native.item_index())
                    .and_then(|index| index.definition_at(wanted))
                && tools.iter().any(|(required, _, fluid, _)| {
                    fluid.is_none() && quest_objects::is_required_tool(required, key)
                })
            {
                return Ok(Some(outcome(UseDisposition::NothingToUse)));
            }
            // A quest row on this object owns only its own tool: a rod, a vessel or a key
            // keeps its ordinary handler there, which also gives the refusal.
            return Ok(None);
        };
        let weapon_attack = if roll {
            let definition = &selected.definition;
            let attack = super::house_destroy::item_id(definition)
                .filter(|id| super::house_furnishing::is_destroy_weapon(*id))
                .and_then(|_| {
                    self.active_generation?
                        .native_gameplay()?
                        .item_policy(&definition.production_key, &definition.revision_ref)
                })
                .and_then(|policy| {
                    use crate::content::ReferenceItemField::Known;
                    let Known(weapon) = &policy.record().semantics.weapon else {
                        return None;
                    };
                    let Known(attack) = weapon.attack else {
                        return None;
                    };
                    Some(attack.0)
                });
            let Some(attack) = attack else {
                return Ok(Some(outcome(UseDisposition::NothingToUse)));
            };
            Some(attack)
        } else {
            None
        };
        let derived_target;
        let target = if let Some(target) = target {
            target
        } else {
            let mut placement = map.overlay.base().digest().to_vec();
            placement.extend_from_slice(&key.to_be_bytes());
            derived_target = WorldObjectTarget {
                placement,
                expected_revision: map.facts.object_revision(key),
            };
            &derived_target
        };
        // The durable owner binds a poured vessel to the exact resolved base object.
        let intent = if intent.use_with_position.is_some() {
            encode_item_use_intent(&UseIntent {
                use_with_position: None,
                use_with_map_item: Some(MapUseTarget::Object(target.clone())),
                ..intent.clone()
            })
        } else {
            encode_item_use_intent(intent)
        }
        .map_err(|_| ())?;
        Ok(self
            .use_quest_callback_with_tool(
                actor,
                command,
                map,
                target,
                QuestToolUse {
                    direct,
                    explicit_target: !direct,
                    tool_definition: Some(&selected.definition.production_key),
                    selected_tool: required
                        .selected_instance
                        .then_some((selected.item_instance_id, intent)),
                    weapon_attack,
                    unmatched: None,
                },
            )
            .await)
    }

    async fn tame(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: UseIntent,
        items: (Option<ItemKey>, Option<ItemKey>),
        visible: bool,
        world_machine: bool,
    ) -> Result<Option<UseDisposition>, Option<UseDisposition>> {
        let (source, item_target) = items;
        let reject = Some(UseDisposition::Rejected);
        let Some(native) = self
            .active_generation
            .and_then(crate::content::ActiveGeneration::native_gameplay)
        else {
            return Ok(None);
        };
        let index = {
            let runtime = self.runtime.lock().await;
            super::item_ref_admission::pinned_index(&runtime, self.active_generation)
        };
        let Some(index) = index else {
            return Ok(None);
        };
        // A definition-targeted USE names its source item directly. Reject an item which
        // has no applicable taming rule before taking the spell permit or reading any durable fence.
        if let UseTarget::ItemByDefinition(wanted) = intent.target {
            let (key, _) = index.definition_at(wanted).ok_or(reject)?;
            if intent.use_with.is_some()
                && rules().iter().any(|rule| {
                    rule.item_key == key
                        && rule.target_item_key.is_some()
                        && !rule.single_item_use()
                })
            {
                // Multi-piece construction retains the recipe owner for self-USE;
                // a creature cannot be its item target or enter one-piece taming.
                return Err(Some(UseDisposition::NothingToUse));
            }
            let self_use = intent.use_with.is_none()
                && intent.use_with_map_item.is_none()
                && intent.use_with_position.is_none();
            if !rules().iter().any(|rule| {
                rule.item_key == key
                    && ((rule.single_item_use()
                        && (!self_use || rule.target_item_key.as_deref() == Some(key)))
                        // Preserve old self-USE receipts when a construction now
                        // requires a distinct carried target. The fresh guard below
                        // still sends the recipe to the two-item owner.
                        || (self_use && rule.target_item_key.as_deref().is_some_and(|target| target != key)))
            }) {
                return Ok(None);
            }
        }
        let fence = command.item_fence.ok_or(reject)?;
        let command_ref = CommandRef::new(
            command.game_session_id,
            CommandId::new(command.command_id).map_err(|_| reject)?,
        );
        let binding: [u8; 32] =
            Sha256::digest(encode_item_use_intent(&intent).map_err(|_| reject)?).into();
        if world_machine {
            self.mark_use_receipt(
                command,
                Some(super::session_ingress::UseReceipt::MountTaming(Arc::new(
                    Receipt {
                        binding,
                        subject: None,
                    },
                ))),
            );
        }
        let probe_receipt =
            world_machine || !matches!(intent.use_with_map_item, Some(MapUseTarget::Object(_)));
        let mut permit = if world_machine {
            None
        } else {
            Some(self.optional_spell_lane_permit().await.ok_or(reject)?)
        };
        let _permit = loop {
            if probe_receipt {
                match self
                    .root
                    .probe_mount_taming_receipt(self.character, fence, command_ref, binding)
                    .await
                {
                    Ok(Some(_)) => return Ok(Some(UseDisposition::Committed)),
                    Ok(None) => {}
                    Err(ItemUseError::Unavailable(error)) => {
                        super::command_write::record_prewrite_read_error(&error);
                        return Err(reject);
                    }
                    Err(_) => return Err(reject),
                }
            }
            if let Some(permit) = permit {
                break permit;
            }
            // A prior machine attempt can commit while this replay waits for
            // the lane. Check again before interpreting its missing tool.
            permit = Some(self.optional_spell_lane_permit().await.ok_or(reject)?);
        };
        let inventory = match self.use_inventory(fence).await {
            Ok(inventory) => inventory,
            // An unresolved carried source may belong to another owner. Its
            // historical receipt must remain reachable after a scope change.
            // Fresh taming writes still require the current inventory fence.
            Err(ItemUseError::AuthorityRejected)
                if matches!(intent.target, UseTarget::Item(_))
                    && intent.use_with_map_item.is_some() =>
            {
                return Ok(None);
            }
            Err(_) => return Err(reject),
        };
        let bag = inventory
            .backpack
            .as_ref()
            .ok_or(Some(UseDisposition::StaleState))?;
        let item_id = match intent.target {
            UseTarget::ItemByDefinition(wanted) => {
                let (key, revision) = index.definition_at(wanted).ok_or(reject)?;
                if !rules()
                    .iter()
                    .any(|r| r.single_item_use() && r.item_key == key)
                {
                    return Ok(None);
                }
                inventory
                    .first_unreserved(
                        &crate::durability::item_mint::TypedDefinitionRef {
                            family: "Item".into(),
                            production_key: key.into(),
                            revision_ref: revision.into(),
                        },
                        &[],
                    )
                    .map_err(|_| Some(UseDisposition::NothingToUse))?
            }
            UseTarget::Item(_) => match source {
                Some(ItemKey::Instance(id)) => id,
                _ => return Ok(None),
            },
            _ => return Ok(None),
        };
        let Some(entry) = bag
            .entries
            .iter()
            .chain(inventory.nested.iter().map(|(_, e)| e))
            .find(|e| e.item.item_instance_id == item_id)
        else {
            return Ok(None);
        };
        if index
            .definition_ref(
                &entry.item.definition.family,
                &entry.item.definition.production_key,
                &entry.item.definition.revision_ref,
            )
            .is_none()
        {
            return Err(Some(UseDisposition::StaleState));
        }
        if !rules()
            .iter()
            .any(|r| r.single_item_use() && r.item_key == entry.item.definition.production_key)
        {
            return Ok(None);
        }
        let item_target = item_target
            .and_then(|key| match key {
                ItemKey::Instance(id) => bag
                    .entries
                    .iter()
                    .chain(inventory.nested.iter().map(|(_, entry)| entry))
                    .find(|entry| entry.item.item_instance_id == id)
                    .map(|entry| (id, entry.item.definition.production_key.as_str())),
                _ => None,
            })
            .or_else(|| {
                // Crystal mounts.lua constructs these mounts by using the carried
                // object itself. An explicit target must never fall back to self-USE.
                (intent.use_with.is_none()
                    && intent.use_with_map_item.is_none()
                    && intent.use_with_position.is_none()
                    && rules().iter().any(|rule| {
                        rule.item_key == entry.item.definition.production_key
                            && rule.target_item_key.as_deref() == Some(rule.item_key.as_str())
                    }))
                .then_some((item_id, entry.item.definition.production_key.as_str()))
            });
        if intent.use_with.is_some() && !visible {
            return Err(Some(UseDisposition::NoTarget));
        }
        let (mut runtime, world_states) = loop {
            let runtime = self.runtime.lock().await;
            if !world_machine {
                break (runtime, None);
            }
            if let Ok(states) = self.states.spell_states.try_lock() {
                break (runtime, Some(states));
            }
            // Preserve runtime-before-spell-state acquisition without holding
            // the runtime while another operation finishes with spell state.
            drop(runtime);
            drop(self.states.spell_states.lock().await);
        };
        let creature_target = intent.use_with.and_then(|wanted| {
            runtime
                .visible_entities()
                .creatures
                .iter()
                .find(|c| {
                    c.actor.placement_identity() == wanted.identity
                        && c.generation == wanted.generation
                })
                .map(|c| (wanted, c.actor))
        });
        let source_key = &entry.item.definition.production_key;
        let world_target = if let Some(MapUseTarget::Object(target)) = &intent.use_with_map_item
            && let Some(map) = self.bundle_map()
            && item_target.is_none()
        {
            let actor_pos = runtime
                .read_actor_position(actor)
                .map_err(|_| reject)?
                .position();
            let actor_tile = super::quest_callbacks::native(actor_pos).ok_or(reject)?;
            let facts = map.facts.pinned();
            let view = MapViewSource {
                overlay: &map.overlay,
                facts: &facts,
                content_generation: runtime.content_pin().client_artifact_digest(),
                reset_epoch: self.reset_epoch,
            };
            let index = super::item_ref_admission::pinned_index(&runtime, self.active_generation)
                .ok_or(reject)?;
            world_item_rule(source_key, index, &view, actor_tile, target).map_err(Some)?
        } else {
            None
        };
        let rule = match (creature_target, item_target, &world_target) {
            (Some((_, target)), None, None) => rules().iter().find(|rule| {
                rule.single_item_use()
                    && rule.item_key == *source_key
                    && runtime.matches_live_creature_identity(target, rule.creature_key.as_bytes())
            }),
            (None, Some((_, key)), None) => item_rule(source_key, key),
            (None, None, Some(target)) => Some(target.rule),
            _ => None,
        }
        .ok_or(Some(UseDisposition::NothingToUse))?;
        let cosmetics = native.cosmetics().ok_or(reject)?;
        if !cosmetics.mount_exists(&rule.mount_key)
            || cosmetics.earned_unlock(
                &rule.grant_key,
                PROVENANCE,
                EarnedCosmetic::Mount(&rule.mount_key),
            ) != UnlockFact::Compatible
        {
            return Err(Some(UseDisposition::NothingToUse));
        }
        if rule.required_equipment.as_ref().is_some_and(|key| {
            !inventory
                .equipment
                .iter()
                .any(|item| item.definition.production_key == *key)
        }) {
            return Err(Some(UseDisposition::RequirementNotMet));
        }
        if !runtime
            .player_control_facts(actor, command.game_session_id)
            .is_ok_and(|f| f.control_loss.is_none())
        {
            return Err(reject);
        }
        let states = match world_states {
            Some(states) => states,
            None => self.states.spell_states.lock().await,
        };
        if states.is_dead(actor) || !states.spell_idle(&runtime, actor, command.game_session_id) {
            return Err(reject);
        }
        drop(states);
        if let Some((_, target)) = creature_target {
            runtime
                .check_mount_taming_subject(target, &rule.creature_key)
                .map_err(|_| Some(UseDisposition::NothingToUse))?;
            let from = runtime
                .read_actor_position(actor)
                .map_err(|_| reject)?
                .position();
            let to = runtime
                .read_actor_position(target)
                .map_err(|_| reject)?
                .position();
            if from.floor != to.floor || from.x.abs_diff(to.x) > 1 || from.y.abs_diff(to.y) > 1 {
                return Err(Some(UseDisposition::TooFar));
            }
        }
        let transaction_id = crate::operator_files::uuid_v7().map_err(|_| reject)?;
        let digest = Sha256::new()
            .chain_update(b"oteryn.mount.taming.v1")
            .chain_update(transaction_id)
            .finalize();
        let mut occurrence = [0; 16];
        occurrence.copy_from_slice(&digest[..16]);
        let draw = draw(
            deterministic_decision_u64(
                &GameplayDecisionRoot::from_bytes(native.source_digest()),
                DecisionOccurrenceId::from_bytes(occurrence),
                "mount.taming",
                0,
            )
            .map_err(|_| reject)?,
        );
        #[cfg(feature = "qualification-taming")]
        let draw = if qualification_draw::consume(fence, command_ref) {
            super::operator_event("event=qualification_taming_draw");
            0
        } else {
            draw
        };
        let event = AchievementSourceEvent {
            kind: "mount_taming".into(),
            event_id: transaction_id.to_vec(),
        };
        let achievements = rule
            .achievement_key
            .iter()
            .map(String::as_str)
            .chain(std::iter::once(EARNED.taming.as_str()))
            .map(|key| AchievementGrantRequest {
                achievement_key: key.into(),
                catalogue: self.achievements.lookup(key),
                source: event.clone(),
            })
            .collect();
        let station_escape_generation = if let Some((_, target)) = creature_target
            && rule.creature_key == TAMING_EVENTS.station_escape
        {
            let rule = crate::durability::world_event::creature_cycle::HORSE_STATION;
            let identity = runtime
                .raid_identity_for_actor(target)
                .map_err(|_| reject)?;
            runtime
                .creature_cycle(rule.key)
                .filter(|cursor| {
                    cursor.escaped && identity.is_some_and(|id| id.firing_id == cursor.firing_id)
                })
                .map(|cursor| cursor.generation)
        } else {
            None
        };
        let request = MountTamingRequest {
            item: ItemUseRequest {
                kind: ItemUseKind::MountTaming,
                command_id: command.command_id,
                content_revision: inventory.content_revision.clone(),
                ruleset_revision: inventory.ruleset_revision.clone(),
                sim_revision: PROVENANCE.into(),
                transaction_id,
                event_id: crate::operator_files::uuid_v7().map_err(|_| reject)?,
                occurred_at_unix_ms: i64::try_from(
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map_err(|_| reject)?
                        .as_millis(),
                )
                .map_err(|_| reject)?,
                server_build_id: crate::durability::character_authority::SERVER_BUILD_ID.into(),
                source_item_instance_id: item_id,
                source_definition: entry.item.definition.clone(),
                source_quantity_before: entry.item.quantity,
                flask: ItemUseFlaskPlan::None,
            },
            binding,
            target_identity: world_target.as_ref().map_or_else(
                || {
                    creature_target
                        .map_or_else(|| item_target.map_or([0; 16], |v| v.0), |v| v.0.identity)
                },
                |target| target.receipt_identity(item_id),
            ),
            target_generation: world_target.as_ref().map_or_else(
                || creature_target.map_or(1, |v| v.0.generation),
                |target| target.generation,
            ),
            creature_key: rule
                .target_item_key
                .clone()
                .unwrap_or_else(|| rule.creature_key.clone()),
            station_escape_generation,
            cosmetics: cosmetics.clone(),
            draw,
            achievements,
        };
        let subject = creature_target.map(|(_, actor)| TamingSubject {
            actor,
            event: transaction_id,
            binding,
            content: runtime.content_pin().server_artifact_digest(),
            rule,
        });
        let retained = Arc::new(Receipt { binding, subject });
        self.mark_use_receipt(
            command,
            Some(super::session_ingress::UseReceipt::MountTaming(Arc::clone(
                &retained,
            ))),
        );
        if let Some(subject) = &retained.subject {
            let mut reservation = runtime
                .prepare_scope_creature_reservation(subject)
                .map_err(|_| reject)?;
            runtime
                .reserve_scope_creatures(&mut reservation, subject)
                .map_err(|_| reject)?;
        }
        drop(runtime);
        let write = self
            .root
            .commit_mount_taming(self.character, self.holder, fence, request);
        #[cfg(test)]
        let write = async {
            if STALL_MOUNT_TAMING_COMMIT.try_with(|_| ()).is_err() {
                return write.await;
            }
            let (result, reached) = crate::durability::with_stalled_commit_response(write).await;
            let _ = STALL_MOUNT_TAMING_COMMIT.try_with(|withheld| withheld.set(reached));
            result
        };
        let result = match write.await {
            Ok(receipt) => Ok(receipt),
            Err(MountTamingWriteError::Refused(error)) => Err(error),
            Err(MountTamingWriteError::Unresolved) => {
                // Keep the binding and reservation for a possible COMMIT.
                super::command_write::record_unresolved();
                return Err(None);
            }
        };
        let attempted = result.as_ref().ok().and_then(|receipt| receipt.as_ref());
        if let Some(subject) = &retained.subject {
            let mut runtime = self.runtime.lock().await;
            // Crystal music_box.lua: the tamed creature's cue, captured before its removal.
            let cues = if attempted.map(|receipt| receipt.outcome) == Some(0) {
                self.bundle_map().and_then(|map| {
                    music_box_cues::capture(&runtime, subject.actor, rule)
                        .map(|speech| (&map.facts, speech))
                })
            } else {
                None
            };
            if subject
                .settle(&mut runtime, attempted.map(|receipt| receipt.outcome))
                .is_none()
            {
                if attempted.is_some() {
                    super::command_write::record_unresolved();
                    return Err(None);
                }
                return Err(reject);
            }
            if let Some((facts, speech)) = cues {
                music_box_cues::publish(facts, speech);
            }
        }
        match result {
            Ok(Some(receipt)) => {
                let (_, _, text) = rule.effects(receipt.outcome).ok_or(reject)?;
                self.states
                    .chat
                    .push_party_spell_feedback(command.game_session_id, text);
                Ok(Some(UseDisposition::Committed))
            }
            Ok(None) => Err(Some(UseDisposition::RequirementNotMet)),
            Err(ItemUseError::StaleState) => Err(Some(UseDisposition::StaleState)),
            Err(ItemUseError::Unavailable(error)) => {
                if let Some(busy) = super::checkout_outcome(&error) {
                    super::park_command(busy);
                }
                Err(reject)
            }
            Err(_) => Err(reject),
        }
    }
}

#[cfg(feature = "qualification-taming")]
pub use qualification_draw::arm as arm_qualification_taming_draw;

#[cfg(feature = "qualification-taming")]
pub(super) mod qualification_draw {
    use crate::durability::item_transfer::CurrentCharacterItemFence;
    use crate::foundation::CommandRef;
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    struct Draw {
        fence: CurrentCharacterItemFence,
        command: CommandRef,
        expires: Instant,
    }

    static NEXT: Mutex<Option<Draw>> = Mutex::new(None);

    /// Arms the fixture draw after the node has checked its disposable config and the
    /// dedicated character's current fence. Only one request may be outstanding.
    pub fn arm(fence: CurrentCharacterItemFence, command: CommandRef) -> bool {
        let Ok(mut next) = NEXT.lock() else {
            return false;
        };
        let now = Instant::now();
        if command.game_session_id() != fence.game_session_id
            || next.as_ref().is_some_and(|draw| now < draw.expires)
        {
            return false;
        }
        *next = Some(Draw {
            fence,
            command,
            expires: now + Duration::from_secs(30),
        });
        true
    }

    pub(in crate::gameplay_transport) fn consume(
        fence: CurrentCharacterItemFence,
        command: CommandRef,
    ) -> bool {
        let Ok(mut next) = NEXT.lock() else {
            return false;
        };
        if next.as_ref().is_some_and(|draw| {
            draw.fence == fence && draw.command == command && Instant::now() < draw.expires
        }) {
            next.take();
            return true;
        }
        false
    }
}

fn draw(draw: u64) -> u64 {
    #[cfg(test)]
    if let Some(injected) = test_draw::take() {
        return injected;
    }
    draw
}

/// Resolve a bare-ground click only for an exact authored fluid-pour selector.
fn fluid_pour_target(
    map: &crate::map::boot::BundleMap,
    callbacks: &[oteryn_gameplay_quests::quest::world_callbacks::Callback],
    position: oteryn_protocol_oteryn::actor_spell::SpellTargetPosition,
) -> Option<oteryn_protocol_oteryn::world_object::WorldObjectTarget> {
    use crate::map::{
        overlay::TilePos,
        view::{MapFacts, placement_key},
    };
    use oteryn_protocol_oteryn::world_object::WorldObjectTarget;
    let floor = i8::try_from(position.floor)
        .ok()?
        .checked_abs()?
        .checked_neg()?;
    let at = TilePos {
        x: position.x.try_into().ok()?,
        y: position.y.try_into().ok()?,
        floor,
    };
    let mut candidates = callbacks.iter().filter_map(|callback| {
        callback.effects.pour_fluid?;
        let source = callback.selector.native.as_ref()?;
        if (source.position.x, source.position.y, source.position.floor) != (at.x, at.y, at.floor) {
            return None;
        }
        let key = placement_key(at, source.ordinal)?;
        super::quest_callbacks::matches(map, callback, key).then_some(key)
    });
    let key = candidates.next()?;
    if candidates.any(|other| other != key) {
        return None;
    }
    let mut placement = map.overlay.base().digest().to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    Some(WorldObjectTarget {
        placement,
        expected_revision: map.facts.object_revision(key),
    })
}

#[cfg(test)]
pub(super) mod test_draw {
    use std::cell::Cell;
    thread_local! { static NEXT:Cell<Option<u64>>=const {Cell::new(None)}; }
    pub(in crate::gameplay_transport) fn set(draw: u64) {
        NEXT.set(Some(draw));
    }
    pub(super) fn take() -> Option<u64> {
        NEXT.take()
    }
}
