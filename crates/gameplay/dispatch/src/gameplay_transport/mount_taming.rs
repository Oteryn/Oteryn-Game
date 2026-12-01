//! MOUNTTAME: existing USE -> carried item -> current creature -> fenced durable attempt.
pub(super) mod quest_objects;

use super::{
    ComposedFreshAdmission,
    connection::{UseCommand, UseOutcome},
    item_view::ItemKey,
};
use crate::content::native_gameplay::mount_taming::{PROVENANCE, rules};
use crate::domain::appearance::{AppearanceContent, EarnedCosmetic, UnlockFact};
use crate::durability::account_achievement::{AchievementGrantRequest, AchievementSourceEvent};
use crate::durability::item_use::mount_taming::MountTamingRequest;
use crate::durability::item_use::{ItemUseError, ItemUseFlaskPlan, ItemUseKind, ItemUseRequest};
use crate::foundation::{ChannelRuntimeV1, CommandId, CommandRef, ExactActorRef};
use oteryn_protocol_oteryn::world_object::{
    UseDisposition, UseIntent, UseTarget, encode_item_use_intent,
};
use oteryn_simulation_determinism::{
    DecisionOccurrenceId, GameplayDecisionRoot, deterministic_decision_u64,
};
use sha2::{Digest, Sha256};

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

fn outcome(disposition: UseDisposition) -> UseOutcome {
    UseOutcome {
        disposition,
        ..UseOutcome::rejected()
    }
}

// Once a DB commit can be ambiguous, cancellation must not leave a possibly removed creature
// available to combat or another tamer. Retire this owner on uncertainty; normal Channel
// recovery rereads the durable grants. Known rollback refusals disarm this guard.
struct CommitGuard<'a> {
    runtime: &'a mut ChannelRuntimeV1,
    uncertain: bool,
}
impl Drop for CommitGuard<'_> {
    fn drop(&mut self) {
        if self.uncertain {
            self.runtime.retire_owner_cycle();
        }
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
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
                .use_quest_tool_object(actor, command, &intent, source)
                .await;
        }
        if intent.use_with_map_item.is_some() {
            let corpse = match item_target {
                Some(ItemKey::Instance(id)) => Some(id),
                Some(ItemKey::Entity(identity)) => self
                    .runtime
                    .lock()
                    .await
                    .bound_corpse(identity)
                    .map(|corpse| corpse.item.item_instance_id),
                _ => None,
            };
            if let Some(result) = self
                .use_carried_quest_item(actor, command, &intent, source, corpse, None, visible)
                .await?
            {
                return Ok(Some(result));
            }
        }
        if let Some(result) = self
            .use_quest_tool_object(actor, command, &intent, source)
            .await?
        {
            return Ok(Some(result));
        }
        match self
            .tame(actor, command, intent, source, item_target, visible)
            .await
        {
            Ok(value) => Ok(value.map(outcome)),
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
    ) -> Result<Option<UseOutcome>, ()> {
        let source = match (&intent.target, source) {
            (UseTarget::Item(_), Some(ItemKey::Instance(item))) => Some(item),
            (UseTarget::ItemByDefinition(_), None) => None,
            _ => return Ok(None),
        };
        let Some(map) = self.bundle_map() else {
            return Ok(None);
        };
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
        use oteryn_protocol_oteryn::world_object::MapUseTarget;
        let authored_target;
        let target = match (&intent.use_with_map_item, intent.use_with_position) {
            (Some(MapUseTarget::Object(target)), None) => target,
            (None, Some(position)) if source.is_some() => {
                let Some(target) = fluid_pour_target(map, self.callback_content(), position) else {
                    return Ok(None);
                };
                authored_target = target;
                &authored_target
            }
            _ => return Ok(None),
        };
        let Ok(resolved) = super::world_map::resolve_map_target(&view, target, |_| None::<()>)
        else {
            return Ok(None);
        };
        let required_tools = self
            .callback_content()
            .iter()
            .filter(|callback| {
                quest_objects::accepts(callback)
                    && (intent.use_with_position.is_none() || callback.effects.pour_fluid.is_some())
                    && super::quest_callbacks::matches(map, callback, resolved.placement_key)
            })
            .filter_map(|callback| {
                Some((
                    callback.item_on_target.as_ref()?,
                    callback.effects.pour_fluid,
                    callback.effects.weapon_destruction.is_some(),
                ))
            })
            .collect::<Vec<_>>();
        if required_tools.is_empty() {
            return Ok(None);
        }
        let Some(fence) = command.item_fence else {
            return Ok(Some(outcome(UseDisposition::Rejected)));
        };
        let inventory = self
            .root
            .read_item_use_inventory(self.character, self.holder, fence)
            .await
            .map_err(|_| ())?;
        let selected = inventory
            .backpack
            .iter()
            .flat_map(|bag| &bag.entries)
            .chain(inventory.nested.iter().map(|(_, entry)| entry))
            .map(|entry| (&entry.item, false))
            .chain(inventory.equipment.iter().map(|item| (item, true)))
            .find_map(|(item, equipped)| {
                let (required, _, roll) =
                    required_tools
                        .iter()
                        .copied()
                        .find(|(required, fluid, rolled)| {
                            (!equipped || *rolled)
                                && fluid.is_none_or(|subtype| {
                                    source == Some(item.item_instance_id)
                                        && inventory.fluids.get(&item.item_instance_id)
                                            == Some(&subtype)
                                })
                                && quest_objects::is_required_tool(
                                    required,
                                    &item.definition.production_key,
                                )
                        })?;
                quest_objects::matches_source(
                    &intent.target,
                    source,
                    item.item_instance_id,
                    self.active_generation
                        .and_then(crate::content::ActiveGeneration::native_gameplay)
                        .and_then(|native| native.item_index())
                        .and_then(|index| {
                            index.definition_ref(
                                &item.definition.family,
                                &item.definition.production_key,
                                &item.definition.revision_ref,
                            )
                        }),
                )
                .then_some((item, required, roll))
            });
        let Some((selected, required, roll)) = selected else {
            // A different liquid retains the ordinary map-fluid route.
            return Ok(required_tools
                .iter()
                .any(|(_, fluid, _)| fluid.is_none())
                .then(|| outcome(UseDisposition::NothingToUse)));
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
        // The durable owner binds the selected vessel to the exact resolved base object.
        let intent = encode_item_use_intent(&UseIntent {
            use_with_position: None,
            use_with_map_item: Some(MapUseTarget::Object(target.clone())),
            ..intent.clone()
        })
        .map_err(|_| ())?;
        Ok(self
            .use_quest_callback_with_tool(
                actor,
                command,
                map,
                target,
                required.selected_instance.then_some((
                    selected.item_instance_id,
                    intent,
                    selected.definition.production_key.as_str(),
                )),
                weapon_attack,
                None,
                false,
            )
            .await)
    }

    async fn tame(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: UseIntent,
        source: Option<ItemKey>,
        item_target: Option<ItemKey>,
        visible: bool,
    ) -> Result<Option<UseDisposition>, Option<UseDisposition>> {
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
        let _permit = self.spell_lane_permit().await.ok_or(reject)?;
        match self
            .root
            .read_mount_taming_receipt(self.character, fence, command_ref, binding)
            .await
        {
            Ok(Some(_)) => return Ok(Some(UseDisposition::Committed)),
            Ok(None) => {}
            Err(ItemUseError::Unavailable(_)) => return Err(None),
            Err(_) => return Err(reject),
        }
        let inventory = match self
            .root
            .read_item_use_inventory(self.character, self.holder, fence)
            .await
        {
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
        let mut runtime = self.runtime.lock().await;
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
        let rule = rules()
            .iter()
            .filter(|rule| rule.single_item_use())
            .find(|r| {
                r.item_key == entry.item.definition.production_key
                    && match (creature_target, item_target) {
                        (Some((_, target)), None) => runtime
                            .matches_live_creature_identity(target, r.creature_key.as_bytes()),
                        (None, Some((_, key))) => r.target_item_key.as_deref() == Some(key),
                        _ => false,
                    }
            })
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
        let states = self.states.spell_states.lock().await;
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
        let event = AchievementSourceEvent {
            kind: "mount_taming".into(),
            event_id: transaction_id.to_vec(),
        };
        let achievements = rule
            .achievement_key
            .iter()
            .map(String::as_str)
            .chain(std::iter::once("oteryn:achievement/natural_born_cowboy"))
            .map(|key| AchievementGrantRequest {
                achievement_key: key.into(),
                catalogue: self.achievements.lookup(key),
                source: event.clone(),
            })
            .collect();
        let station_escape_generation = if let Some((_, target)) = creature_target
            && rule.creature_key == "oteryn:creature.wild_horse"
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
                content_revision: inventory.content_revision,
                ruleset_revision: inventory.ruleset_revision,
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
            target_identity: creature_target
                .map_or_else(|| item_target.map_or([0; 16], |v| v.0), |v| v.0.identity),
            target_generation: creature_target.map_or(1, |v| v.0.generation),
            creature_key: rule
                .target_item_key
                .clone()
                .unwrap_or_else(|| rule.creature_key.clone()),
            station_escape_generation,
            cosmetics: cosmetics.clone(),
            draw,
            achievements,
        };
        let mut guard = CommitGuard {
            runtime: &mut runtime,
            uncertain: true,
        };
        match self
            .root
            .commit_mount_taming(self.character, self.holder, fence, request)
            .await
        {
            Ok(Some(receipt)) => {
                let (_, remove, text) = rule.effects(receipt.outcome).ok_or(reject)?;
                if remove && let Some((_, target)) = creature_target {
                    guard
                        .runtime
                        .remove_mount_taming_subject(target, &rule.creature_key)
                        .map_err(|_| None)?;
                }
                guard.uncertain = false;
                self.states
                    .chat
                    .push_party_spell_feedback(command.game_session_id, text);
                Ok(Some(UseDisposition::Committed))
            }
            Ok(None) => {
                guard.uncertain = false;
                Err(Some(UseDisposition::RequirementNotMet))
            }
            Err(ItemUseError::Unavailable(_)) => Err(None),
            Err(error) => {
                guard.uncertain = false;
                Err(Some(if matches!(error, ItemUseError::StaleState) {
                    UseDisposition::StaleState
                } else {
                    UseDisposition::Rejected
                }))
            }
        }
    }
}

fn draw(draw: u64) -> u64 {
    #[cfg(test)]
    if let Some(injected) = test_draw::take() {
        return injected;
    }
    draw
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
