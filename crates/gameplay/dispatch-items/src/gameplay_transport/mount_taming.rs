//! MOUNTTAME: carried item USE on a current creature or map machine.

pub mod music_box_cues;

use crate::content::item_ref::ItemDefinitionIndex;
use crate::content::native_gameplay::mount_taming::{PROVENANCE, TamingRule, rules};
use crate::domain::appearance::{AppearanceContent, EarnedCosmetic, UnlockFact};
use crate::durability::account_achievement::{AchievementGrantRequest, AchievementSourceEvent};
use crate::durability::item_use::mount_taming::{MountTamingRequest, MountTamingWriteError};
use crate::durability::item_use::{ItemUseError, ItemUseFlaskPlan, ItemUseKind, ItemUseRequest};
use crate::foundation::{CommandId, CommandRef, ExactActorRef};
use crate::gameplay_transport::host::{ItemsHost, ItemsOwner};
use crate::map::overlay::TilePos;
use crate::map::view;
use crate::map::view::{MapEntryKey, MapFacts};
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{UseCommand, UseOutcome};
use oteryn_gameplay_dispatch_core::gameplay_transport::item_view::ItemKey;
use oteryn_gameplay_dispatch_core::gameplay_transport::mount_taming::{Receipt, TamingSubject};
use oteryn_gameplay_dispatch_core::gameplay_transport::world_map::{
    MapTargetRefusal, MapViewSource, resolve_map_target,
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

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EarnedAchievements {
    #[serde(rename = "monk")]
    pub _monk: serde::de::IgnoredAny,
    #[serde(rename = "lost_palace")]
    pub _lost_palace: serde::de::IgnoredAny,
    #[serde(rename = "wrath")]
    pub _wrath: serde::de::IgnoredAny,
    #[serde(rename = "dance")]
    pub _dance: serde::de::IgnoredAny,
    #[serde(rename = "thornfire")]
    pub _thornfire: serde::de::IgnoredAny,
    pub taming: String,
    #[serde(rename = "basin")]
    pub _basin: serde::de::IgnoredAny,
    #[serde(rename = "all_basins")]
    pub _all_basins: serde::de::IgnoredAny,
    #[serde(rename = "fire_earth")]
    pub _fire_earth: serde::de::IgnoredAny,
    #[serde(rename = "phant")]
    pub _phant: serde::de::IgnoredAny,
    #[serde(rename = "dance_before")]
    pub _dance_before: serde::de::IgnoredAny,
    #[serde(rename = "dance_after")]
    pub _dance_after: serde::de::IgnoredAny,
    #[serde(rename = "dance_mission")]
    pub _dance_mission: serde::de::IgnoredAny,
    #[serde(rename = "dance_questline")]
    pub _dance_questline: serde::de::IgnoredAny,
    #[serde(rename = "wrath_before")]
    pub _wrath_before: serde::de::IgnoredAny,
    #[serde(rename = "wrath_after")]
    pub _wrath_after: serde::de::IgnoredAny,
    #[serde(rename = "wrath_mission")]
    pub _wrath_mission: serde::de::IgnoredAny,
    #[serde(rename = "wrath_potion")]
    pub _wrath_potion: serde::de::IgnoredAny,
}

// A malformed embedded record is a build defect.
#[allow(clippy::expect_used)]
pub static EARNED: std::sync::LazyLock<EarnedAchievements> = std::sync::LazyLock::new(|| {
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
pub struct TamingEvents {
    pub station_escape: String,
}

// A malformed embedded record is a build defect.
#[allow(clippy::expect_used)]
pub static TAMING_EVENTS: std::sync::LazyLock<TamingEvents> = std::sync::LazyLock::new(|| {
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

pub fn outcome(disposition: UseDisposition) -> UseOutcome {
    UseOutcome {
        disposition,
        ..UseOutcome::rejected()
    }
}

pub fn item_rule(source: &str, target: &str) -> Option<&'static TamingRule> {
    rules().iter().find(|rule| {
        rule.single_item_use()
            && rule.item_key == source
            && rule.target_item_key.as_deref() == Some(target)
    })
}

pub struct WorldTamingTarget {
    pub rule: &'static TamingRule,
    pub placement_digest: [u8; 32],
    pub generation: u64,
}

impl WorldTamingTarget {
    // The existing removal fence is unique per subject. A machine stays in place,
    // so each carried consumable supplies its own subject at this placement.
    pub fn receipt_identity(&self, source_item: [u8; 16]) -> [u8; 16] {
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
pub fn is_world_machine(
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

pub fn world_item_rule(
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
    if !oteryn_gameplay_dispatch_core::gameplay_transport::map_door::reachable(actor, pos) {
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

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static STALL_MOUNT_TAMING_COMMIT: std::cell::Cell<bool>;
}

impl<H: ItemsHost> ItemsOwner<'_, '_, '_, '_, H> {
    pub async fn recover_mount_taming(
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

    pub fn is_mount_taming_machine(&self, intent: &UseIntent) -> bool {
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

    pub async fn tame_mount_impl(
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
                .host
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
                    .host
                    .use_carried_quest_item(actor, command, &intent, source, None, None, false)
                    .await?
            {
                return Ok(Some(result));
            }
            if let Some(result) = self
                .host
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

    pub async fn tame(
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
            oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::pinned_index(
                &runtime,
                self.active_generation,
            )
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
                Some(oteryn_gameplay_dispatch_core::gameplay_transport::session_ingress::pending_use::UseReceipt::MountTaming(Arc::new(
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
            Some(self.host.optional_spell_lane_permit().await.ok_or(reject)?)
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
                        oteryn_gameplay_dispatch_core::gameplay_transport::command_write::record_prewrite_read_error(&error);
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
            permit = Some(self.host.optional_spell_lane_permit().await.ok_or(reject)?);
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
            let actor_tile =
                oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::native(
                    actor_pos,
                )
                .ok_or(reject)?;
            let facts = map.facts.pinned();
            let view = MapViewSource {
                overlay: &map.overlay,
                facts: &facts,
                content_generation: runtime.content_pin().client_artifact_digest(),
                reset_epoch: self.reset_epoch,
            };
            let index = oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::pinned_index(&runtime, self.active_generation)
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
            oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(
                "event=qualification_taming_draw",
            );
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
            Some(oteryn_gameplay_dispatch_core::gameplay_transport::session_ingress::pending_use::UseReceipt::MountTaming(Arc::clone(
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
        #[cfg(any(test, feature = "test-support"))]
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
                oteryn_gameplay_dispatch_core::gameplay_transport::command_write::record_unresolved(
                );
                return Err(None);
            }
        };
        let attempted = result.as_ref().ok().and_then(|receipt| receipt.as_ref());
        if let Some(subject) = &retained.subject {
            let mut runtime = self.runtime.lock().await;
            // Crystal music_box.lua: the tamed creature's cue, captured before its removal.
            let cues = if attempted.map(|receipt| receipt.outcome) == Some(0) {
                self.bundle_map().and_then(|map| {
                    crate::gameplay_transport::mount_taming::music_box_cues::capture(
                        &runtime,
                        subject.actor,
                        rule,
                    )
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
                    oteryn_gameplay_dispatch_core::gameplay_transport::command_write::record_unresolved();
                    return Err(None);
                }
                return Err(reject);
            }
            if let Some((facts, speech)) = cues {
                crate::gameplay_transport::mount_taming::music_box_cues::publish(facts, speech);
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
                if let Some(busy) =
                    oteryn_gameplay_dispatch_core::gameplay_transport::checkout_outcome(&error)
                {
                    oteryn_gameplay_dispatch_core::gameplay_transport::park_command(busy);
                }
                Err(reject)
            }
            Err(_) => Err(reject),
        }
    }
}

#[cfg(feature = "qualification-taming")]
pub mod qualification_draw {
    use crate::durability::item_transfer::CurrentCharacterItemFence;
    use crate::foundation::CommandRef;
    use std::sync::Mutex;
    use std::time::Duration;
    use std::time::Instant;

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

    pub fn consume(fence: CurrentCharacterItemFence, command: CommandRef) -> bool {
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

pub fn draw(draw: u64) -> u64 {
    #[cfg(any(test, feature = "test-support"))]
    if let Some(injected) = test_draw::take() {
        return injected;
    }
    draw
}

/// Resolve a bare-ground click only for an exact authored fluid-pour selector.
pub fn fluid_pour_target(
    map: &crate::map::boot::BundleMap,
    callbacks: &[oteryn_gameplay_quests::quest::world_callbacks::Callback],
    position: oteryn_protocol_oteryn::actor_spell::SpellTargetPosition,
) -> Option<oteryn_protocol_oteryn::world_object::WorldObjectTarget> {
    use crate::map::overlay::TilePos;
    use crate::map::view::MapFacts;
    use crate::map::view::placement_key;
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
        oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::matches(
            map, callback, key,
        )
        .then_some(key)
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

#[cfg(any(test, feature = "test-support"))]
pub mod test_draw {
    use std::cell::Cell;
    thread_local! { static NEXT:Cell<Option<u64>>=const {Cell::new(None)}; }
    pub fn set(draw: u64) {
        NEXT.set(Some(draw));
    }
    pub fn take() -> Option<u64> {
        NEXT.take()
    }
}
