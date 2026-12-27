//! Carried tools on whatever a map object shows now, and the tool that nothing else takes.

use crate::durability::item_use::ItemUseError;
use crate::foundation::ExactActorRef;
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use crate::gameplay_transport::quest_callbacks::QuestToolUse;
use crate::map::boot::BundleMap;
use crate::map::overlay::TilePos;
use crate::map::view::MapFacts;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{UseCommand, UseOutcome};
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::live_targets::place;
use oteryn_gameplay_quests::quest::live_targets;
use oteryn_gameplay_quests::quest::world_callbacks::Callback;
use oteryn_protocol_oteryn::world_object::{UseIntent, WorldObjectTarget, encode_item_use_intent};

/// The magic effect of such a row shows on the object.
pub fn show_effect(map: &BundleMap, callback: &Callback, at: TilePos) {
    if live_targets::of(&callback.key).is_some()
        && let Some(effect) = callback.effects.target_magic
    {
        map.facts.emit_movement_effect(at, effect);
    }
}

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    /// `None` when no row wants the tool, or the stored values of the player fit none of them.
    #[allow(clippy::result_unit_err)]
    pub async fn use_unmatched_tool(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: &UseIntent,
        source: Option<[u8; 16]>,
        (key, target): (u64, Option<&WorldObjectTarget>),
    ) -> Result<Option<UseOutcome>, ()> {
        let waiting = live_targets::rows()
            .iter()
            .filter(|row| row.takes_the_rest())
            .filter_map(|row| {
                self.host
                    .callback_content()
                    .iter()
                    .find(|callback| callback.key == row.callback)
            })
            .filter(|callback| self.meets_storage(callback, command.game_session_id))
            .collect::<Vec<_>>();
        let (Some(map), Some((at, _)), Some(fence), false) = (
            self.bundle_map(),
            crate::map::view::placement_of(key),
            command.item_fence,
            waiting.is_empty(),
        ) else {
            return Ok(None);
        };
        let inventory = match self.use_inventory(fence).await {
            Ok(inventory) => inventory,
            Err(ItemUseError::Unavailable(error)) => {
                oteryn_gameplay_dispatch_core::gameplay_transport::command_write::record_prewrite_read_error(&error);
                return Err(());
            }
            Err(_) => return Ok(None),
        };
        let index = self
            .active_generation
            .and_then(crate::content::ActiveGeneration::native_gameplay)
            .and_then(|native| native.item_index());
        let chosen = inventory
            .backpack
            .iter()
            .flat_map(|bag| bag.entries.iter().map(|entry| &entry.item))
            .chain(inventory.nested.iter().map(|(_, entry)| &entry.item))
            .chain(&inventory.equipment)
            .filter(|item| {
                let definition = index.and_then(|index| {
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
            })
            .find_map(|item| {
                let callback = waiting.iter().find(|callback| {
                    callback.item_on_target.as_ref().is_some_and(|tool| {
                        crate::gameplay_transport::mount_taming::quest_objects::is_required_tool(
                            tool,
                            &item.definition.production_key,
                        )
                    })
                })?;
                Some((item, *callback))
            });
        let Some((item, callback)) = chosen else {
            return Ok(None);
        };
        let mut placed = callback.clone();
        placed.selector.position = Some(place(at));
        let target = target.cloned().unwrap_or_else(|| WorldObjectTarget {
            placement: [
                map.overlay.base().digest().as_slice(),
                key.to_be_bytes().as_slice(),
            ]
            .concat(),
            expected_revision: map.facts.object_revision(key),
        });
        let encoded = encode_item_use_intent(intent).map_err(|_| ())?;
        Ok(self
            .host
            .use_quest_callback_with_tool(
                actor,
                command,
                map,
                &target,
                QuestToolUse {
                    explicit_target: true,
                    tool_definition: Some(&item.definition.production_key),
                    selected_tool: Some((item.item_instance_id, encoded)),
                    unmatched: Some(&placed),
                    ..QuestToolUse::default()
                },
            )
            .await)
    }
}
