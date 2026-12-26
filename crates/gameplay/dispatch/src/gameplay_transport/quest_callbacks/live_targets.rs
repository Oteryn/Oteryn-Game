//! Carried tools on whatever a map object shows now, and the tool that nothing else takes.
use super::*;
use crate::durability::item_use::ItemUseError;
use crate::gameplay_transport::mount_taming::quest_objects;
use oteryn_gameplay_quests::quest::live_targets::{self, LiveTarget};
use oteryn_protocol_oteryn::world_object::{UseIntent, encode_item_use_intent};

fn place(at: TilePos) -> Position {
    Position {
        x: at.x,
        y: at.y,
        floor: at.floor,
    }
}

/// A row for the rest belongs to no object until `use_unmatched_tool` has put it on one.
pub(super) fn matches(map: &BundleMap, callback: &Callback, row: &LiveTarget, key: u64) -> bool {
    let Some((at, _)) = crate::map::view::placement_of(key) else {
        return false;
    };
    if map.facts.base_hidden(key) {
        return false;
    }
    if row.takes_the_rest() {
        return callback.selector.position == Some(place(at));
    }
    current_form(map, key).is_some_and(|shown| row.takes(shown))
}

/// The magic effect of such a row shows on the object.
pub(super) fn show_effect(map: &BundleMap, callback: &Callback, at: TilePos) {
    if live_targets::of(&callback.key).is_some()
        && let Some(effect) = callback.effects.target_magic
    {
        map.facts.emit_movement_effect(at, effect);
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    /// `None` when no row wants the tool, or the stored values of the player fit none of them.
    pub(in crate::gameplay_transport) async fn use_unmatched_tool(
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
                self.callback_content()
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
                crate::gameplay_transport::command_write::record_prewrite_read_error(&error);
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
                quest_objects::matches_source(
                    &intent.target,
                    source,
                    item.item_instance_id,
                    definition,
                )
            })
            .find_map(|item| {
                let callback = waiting.iter().find(|callback| {
                    callback.item_on_target.as_ref().is_some_and(|tool| {
                        quest_objects::is_required_tool(tool, &item.definition.production_key)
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

#[cfg(test)]
#[path = "live_targets_tests.rs"]
mod tests;
