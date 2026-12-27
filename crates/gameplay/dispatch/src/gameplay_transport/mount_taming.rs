//! MOUNTTAME: carried item USE on a current creature or map machine.
mod music_box_cues;
pub(super) mod quest_objects;

pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::mount_taming::Receipt;

use super::ComposedFreshAdmission;
use super::connection::{UseCommand, UseOutcome};
use super::item_view::ItemKey;
use super::quest_callbacks::QuestToolUse;
use crate::foundation::{CommandRef, ExactActorRef};
use crate::map::view;
use crate::map::view::MapFacts;
#[cfg(feature = "qualification-taming")]
pub(super) use oteryn_gameplay_dispatch_items::gameplay_transport::mount_taming::qualification_draw;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_items::gameplay_transport::mount_taming::{
    STALL_MOUNT_TAMING_COMMIT, test_draw, world_item_rule,
};
use oteryn_gameplay_dispatch_items::gameplay_transport::mount_taming::{
    fluid_pour_target, outcome,
};
use oteryn_protocol_oteryn::world_object::{
    MapUseTarget, UseDisposition, UseIntent, UseTarget, WorldObjectTarget, encode_item_use_intent,
};

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn recover_mount_taming(
        &self,
        command: CommandRef,
        fence: crate::durability::item_transfer::CurrentCharacterItemFence,
        retained: &Receipt,
    ) -> Option<()> {
        self.items()
            .recover_mount_taming(command, fence, retained)
            .await
    }

    pub(in crate::gameplay_transport) fn is_mount_taming_machine(
        &self,
        intent: &UseIntent,
    ) -> bool {
        self.items().is_mount_taming_machine(intent)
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
        // A row without its own carried-tool route leaves the USE to the rows and
        // scripts below first, and only then takes its tool.
        let mut routed = false;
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
                (quest_objects::takes_tool(callback)
                    && (intent.use_with_position.is_none()
                        || callback.effects.pour_fluid.is_some())
                    && matches(map, callback, resolved.placement_key))
                .then(|| routed |= quest_objects::accepts(callback))?;
                Some((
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
        let unrouted = target.is_some() && !routed;
        if tools.is_empty() || unrouted {
            let Some(key) = shown_key else {
                return Ok(None);
            };
            let rest = self.use_unmatched_tool(actor, command, intent, source, (key, target));
            if let Some(answer) = Box::pin(rest).await? {
                return Ok(Some(answer));
            }
            let script = self
                .use_tool_script(actor, command, intent, source, key)
                .await;
            if tools.is_empty() || script.is_some() {
                return Ok(script);
            }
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
            if unrouted {
                return Ok(None);
            }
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
            // A different liquid retains the ordinary map-fluid route.
            return Ok(
                (target.is_some() && tools.iter().any(|(_, _, fluid, _)| fluid.is_none()))
                    .then(|| outcome(UseDisposition::NothingToUse)),
            );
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
        self.items()
            .tame(actor, command, intent, items, visible, world_machine)
            .await
    }
}

#[cfg(feature = "qualification-taming")]
pub use qualification_draw::arm as arm_qualification_taming_draw;
