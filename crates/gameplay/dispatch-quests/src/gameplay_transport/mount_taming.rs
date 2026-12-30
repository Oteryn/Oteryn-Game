//! Mirror of `gameplay_transport::mount_taming` in `oteryn-gameplay-dispatch`.

use crate::foundation::ExactActorRef;
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use crate::gameplay_transport::quest_callbacks::QuestToolUse;
use crate::map::view::MapFacts;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{UseCommand, UseOutcome};
use oteryn_gameplay_dispatch_core::gameplay_transport::item_view::ItemKey;
use oteryn_protocol_oteryn::world_object::{
    MapUseTarget, UseDisposition, UseIntent, UseTarget, WorldObjectTarget, encode_item_use_intent,
};
pub mod quest_objects;

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    /// Carried quest tools use the registered World receipt and exact selected custody.
    #[allow(clippy::result_unit_err)]
    pub async fn use_quest_tool_object(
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
        use crate::map::view::placement_key;
        use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::matches;
        use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::native;
        use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::tile;
        use oteryn_gameplay_quests::quest::world_callbacks::Position;

        let callbacks = self.host.callback_content();
        let authored_target;
        let (target, added_key) = match (
            &intent.use_with_map_item,
            intent.use_with_position,
            item_target,
        ) {
            (Some(MapUseTarget::Object(target)), _, _) => (Some(target), None),
            (Some(MapUseTarget::Item(_)), None, Some(ItemKey::MapAdded(key))) => (None, Some(key)),
            (None, Some(position), _) if source.is_some() => {
                let Some(target) = self.host.fluid_pour_target(map, callbacks, position) else {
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
            let view =
                oteryn_gameplay_dispatch_core::gameplay_transport::world_map::MapViewSource {
                    overlay: &map.overlay,
                    facts: &map.facts,
                    content_generation: self
                        .active_generation
                        .ok_or(())?
                        .identity()
                        .client_artifact_digest(),
                    reset_epoch: self.reset_epoch,
                };
            let Ok(resolved) =
                oteryn_gameplay_dispatch_core::gameplay_transport::world_map::resolve_map_target(
                    &view,
                    target,
                    |_| None::<()>,
                )
            else {
                return Ok(None);
            };
            let at = resolved.pos;
            if crate::durability::world_event::vintage::vat(
                at.x,
                at.y,
                u16::from(at.floor.unsigned_abs()),
            ) {
                tools.extend(
                    crate::durability::world_event::vintage::tools()
                        .map(|tool| (tool, resolved.placement_key, None, false)),
                );
            }
            tools.extend(callbacks.iter().filter_map(|callback| {
                (crate::gameplay_transport::mount_taming::quest_objects::accepts(callback)
                    && (intent.use_with_position.is_none()
                        || callback.effects.pour_fluid.is_some())
                    && matches(map, callback, resolved.placement_key))
                .then_some((
                    callback.item_on_target.as_ref()?,
                    resolved.placement_key,
                    callback
                        .effects
                        .pour_fluid
                        .filter(|_| callback.effects.next_fluid.is_none()),
                    callback.effects.weapon_destruction.is_some(),
                ))
            }));
        } else if let Some(key) = added_key {
            tools.extend(callbacks.iter().filter_map(|callback| {
                (crate::gameplay_transport::mount_taming::quest_objects::accepts(callback)
                    && matches(map, callback, key))
                .then_some((
                    callback.item_on_target.as_ref()?,
                    key,
                    callback
                        .effects
                        .pour_fluid
                        .filter(|_| callback.effects.next_fluid.is_none()),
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
                    callback
                        .effects
                        .pour_fluid
                        .filter(|_| callback.effects.next_fluid.is_none()),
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
            return Ok(Some(self.host.outcome(UseDisposition::Rejected)));
        };
        // The receipt read above has just given the holder back, so another owner can
        // hold it now. Wait for it before any write instead of refusing the USE.
        let retry =
            oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget::for_command(
                self.root,
            );
        let inventory = oteryn_gameplay_dispatch_core::gameplay_transport::item_craft::retry_item_use_holder(&retry, async || {
            self.use_inventory(fence).await
        })
        .await
        // Nothing is written yet: a holder busy to the end repeats the command, any other
        // failed read is an ordinary refusal.
        .map_err(|error| {
            if let crate::durability::item_use::ItemUseError::Unavailable(error) = error {
                oteryn_gameplay_dispatch_core::gameplay_transport::command_write::record_prewrite_read_error(&error);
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
                        crate::gameplay_transport::mount_taming::quest_objects::is_required_tool(
                            required,
                            &item.definition.production_key,
                        ) && fluid.is_none_or(|subtype| {
                            source == Some(item.item_instance_id)
                                && inventory.fluids.get(&item.item_instance_id) == Some(&subtype)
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
                crate::gameplay_transport::mount_taming::quest_objects::matches_source(
                    &intent.target,
                    source,
                    item.item_instance_id,
                    definition,
                )
                .then_some((item, required, key, roll))
            });
        let Some((selected, required, key, roll)) = selected else {
            if tools.iter().all(|(tool, _, _, _)| {
                oteryn_gameplay_quests::quest::world_callbacks::timira_water::is_dump_tool(tool)
            }) {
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
                    fluid.is_none()
                        && crate::gameplay_transport::mount_taming::quest_objects::is_required_tool(
                            required, key,
                        )
                })
            {
                return Ok(Some(self.host.outcome(UseDisposition::NothingToUse)));
            }
            // A quest row on this object owns only its own tool: a rod, a vessel or a key
            // keeps its ordinary handler there, which also gives the refusal.
            return Ok(None);
        };
        let weapon_attack = if roll
            || (required.item != selected.definition.production_key
                && required.has_weapon_alternatives())
        {
            let definition = &selected.definition;
            let attack = self
                .host
                .item_id(definition)
                .filter(|id| self.host.is_destroy_weapon(*id))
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
                return Ok(Some(self.host.outcome(UseDisposition::NothingToUse)));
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
}
