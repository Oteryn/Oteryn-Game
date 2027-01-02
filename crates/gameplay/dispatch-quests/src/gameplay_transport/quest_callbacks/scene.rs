//! Part of `gameplay_transport::quest_callbacks::scene`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId, MovementPositionSnapshot};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use crate::map::boot::BundleMap;
use crate::map::facts::{QuestCallbackProjection, QuestSceneMutation};
use crate::map::overlay::{AddedItem, TilePos};
use crate::map::view::{EntryFacts, MapFacts, placement_key};
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::pinned_index;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::{
    local, tile, world_requirements_match,
};
use oteryn_gameplay_quests::quest::world_callbacks::{Callback, Trigger};
use oteryn_protocol_oteryn::world_object::UseDisposition;

mod direct_close;

pub(super) fn delivery(callback: &Callback, item: [u8; 16]) -> Option<(TilePos, [u8; 16])> {
    let scene = callback.effects.scene.as_ref()?;
    scene.retry_transfers?;
    Some((tile(scene.ground_move.as_ref()?.to), item))
}

pub(crate) mod machine;
pub(crate) mod opposite;

pub fn closes_scene(
    map: &BundleMap,
    callback: &Callback,
    appearance: u16,
) -> Result<bool, UseDisposition> {
    let Some(scene) = callback
        .effects
        .scene
        .as_ref()
        .filter(|scene| scene.toggle_by_presence)
    else {
        return Ok(callback.lever.is_some_and(|pair| appearance == pair[1]));
    };
    if scene.opposite_lever.is_some() {
        return opposite::closes(map, scene);
    }
    let [opening] = scene.open.as_slice() else {
        return Err(UseDisposition::Rejected);
    };
    let at = tile(opening.position);
    let facts = map.facts.pinned();
    let composed = crate::map::view::compose_tile(&map.overlay, &facts, at)
        .map_err(|_| UseDisposition::Rejected)?
        .ok_or(UseDisposition::Rejected)?;
    Ok(!composed
        .entries
        .iter()
        .any(|entry| Some(entry.facts.appearance_id) == opening.remove))
}

pub fn player_pads_occupied(
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    callback: &Callback,
) -> bool {
    let Some(scene) = &callback.effects.scene else {
        return true;
    };
    scene.player_pads.is_empty()
        || runtime.scene_actor_census().is_ok_and(|actors| {
            scene.player_pads.iter().all(|pad| {
                actors.iter().any(|entry| {
                    entry.position.position() == local(*pad)
                        && matches!(
                            entry.kind,
                            oteryn_gameplay_entities::SceneActorKind::Player(_)
                        )
                        && !states.is_dead(entry.actor)
                })
            })
        })
}

pub fn visible_scene_placement(map: &BundleMap, position: TilePos, appearance: u16) -> bool {
    map.overlay
        .base()
        .tile(position.x, position.y, position.floor)
        .is_some_and(|base| {
            base.ids()
                .iter()
                .zip(base.depths())
                .filter(|(_, depth)| **depth == 0)
                .enumerate()
                .any(|(ordinal, (id, _))| {
                    u8::try_from(ordinal).ok().is_some_and(|ordinal| {
                        placement_key(position, ordinal)
                            .is_some_and(|key| !map.facts.base_hidden(key))
                            && map
                                .facts
                                .base_entry(position, ordinal, *id)
                                .is_some_and(|entry| entry.appearance_id == appearance)
                    })
                })
        })
}

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    /// Turn a lever whose scene cannot play now. `None` leaves the pull to the scene.
    pub async fn turn_idle_lever(
        &self,
        (actor, session, expected): (ExactActorRef, GameSessionId, MovementPositionSnapshot),
        map: &BundleMap,
        callback: &Callback,
        (key, revision): (u64, u64),
    ) -> Option<UseDisposition> {
        let scene = callback.effects.scene.as_ref().filter(|s| s.idle_turn)?;
        let (_, before) = super::callback_source_entry(map, callback, key)?;
        let mut spent = false;
        let complete = world_requirements_match(map, callback)
            && self.prepare_quest_scene(map, callback, false).is_ok()
            && match &scene.ground_move {
                Some(movement) => {
                    let index = {
                        let runtime = self.runtime.lock().await;
                        pinned_index(&runtime, self.active_generation)?
                    };
                    let ground = self
                        .host
                        .loop_ground(map.overlay.base(), Some(index))
                        .await?;
                    let destination = tile(movement.to);
                    let delivered = map.facts.scene_deliveries(destination)?;
                    let room = scene.retry_transfers.is_none_or(|limit| {
                        delivered.len() < usize::from(limit)
                            && map.facts.movement_items(destination).is_empty()
                    });
                    room && ground
                        .overlay()
                        .tile(tile(movement.from))
                        .into_iter()
                        .flat_map(|tile| tile.added())
                        .filter(|entry| matches!(entry.item(), AddedItem::Ground(item) if !delivered.contains(&item.item_instance_id)))
                        .filter_map(|entry| ground.facts(&map.facts).added_entry(entry.item()))
                        .any(|facts| facts.appearance_id == movement.appearance)
                }
                None if scene.ground_conversion => {
                    let [offering] = callback.offerings.as_slice() else {
                        return Some(UseDisposition::Rejected);
                    };
                    let index = {
                        let runtime = self.runtime.lock().await;
                        pinned_index(&runtime, self.active_generation)?
                    };
                    let ground = self
                        .host
                        .loop_ground(map.overlay.base(), Some(index))
                        .await?;
                    let runtime = self.runtime.lock().await;
                    let position = tile(offering.position);
                    let delivered = map.facts.scene_deliveries(position)?;
                    let present = |id: Option<&[u8; 16]>| {
                        ground
                            .overlay()
                            .tile(position)
                            .into_iter()
                            .flat_map(|cell| cell.added())
                            .any(|entry| {
                                matches!(entry.item(), AddedItem::Ground(item)
                            if item.definition.production_key == offering.item
                            && item.quantity == u32::from(offering.count)
                            && id.is_none_or(|id| *id == item.item_instance_id))
                            })
                    };
                    let ready = self.ground_requirements_match(&runtime, map, callback);
                    if let Some(limit) = scene.retry_transfers {
                        let loaded =
                            !delivered.is_empty() && delivered.iter().all(|id| present(Some(id)));
                        spent = loaded
                            && !ready
                            && callback
                                .lever
                                .is_some_and(|pair| pair[0] == before.appearance_id);
                        loaded
                            && ready
                            && (!map.facts.conversion_spent(key)
                                || delivered.len() == usize::from(limit))
                    } else {
                        ready && present(None)
                    }
                }
                None => true,
            };
        let appearance_id = callback.idle_lever(before.appearance_id, complete)?;
        let (runtime, states) = self.lock_callback_guards().await;
        if runtime.read_actor_position(actor) != Ok(expected)
            || !runtime
                .player_control_facts(actor, session)
                .is_ok_and(|facts| facts.control_loss.is_none())
            || states.is_dead(actor)
            || !states.spell_idle(&runtime, actor, session)
        {
            return Some(UseDisposition::Rejected);
        }
        let after = EntryFacts {
            appearance_id,
            ..before
        };
        Some(
            if map.facts.turn_scene_control(key, revision, after, spent) {
                UseDisposition::Committed
            } else {
                UseDisposition::StaleState
            },
        )
    }

    pub fn prepare_quest_scene(
        &self,
        map: &BundleMap,
        callback: &Callback,
        close: bool,
    ) -> Result<Option<QuestCallbackProjection>, UseDisposition> {
        let Some(scene) = &callback.effects.scene else {
            return Ok(None);
        };
        if scene.portable_output {
            let [output] = scene.open.as_slice() else {
                return Err(UseDisposition::Rejected);
            };
            let at = tile(output.position);
            if close
                || map.facts.house_tile(at)
                || map.overlay.base().tile(at.x, at.y, at.floor).is_none()
            {
                return Err(UseDisposition::Rejected);
            }
            // Ground custody is written by the offering transaction. The
            // ordinary timed source projection publishes only the lever.
            return Ok(None);
        }
        let (edits, opposite) = if close {
            (&scene.close, &scene.open)
        } else {
            (&scene.open, &scene.close)
        };
        let evacuations = if close {
            &scene.evacuate_close
        } else {
            &scene.evacuate_open
        };
        if evacuations.iter().any(|m| {
            [m.from, m.players_to, m.creatures_to]
                .into_iter()
                .any(|position| map.facts.house_tile(tile(position)))
        }) {
            return Err(UseDisposition::Rejected);
        }
        let mut mutations = Vec::new();
        for edit in edits {
            let at = tile(edit.position);
            if map.facts.house_tile(at) {
                return Err(UseDisposition::Rejected);
            }
            let destination = edit.destination.map(tile);
            if destination.is_some_and(|to| {
                map.facts.house_tile(to) || map.overlay.base().tile(to.x, to.y, to.floor).is_none()
            }) {
                return Err(UseDisposition::Rejected);
            }
            let base = map
                .overlay
                .base()
                .tile(at.x, at.y, at.floor)
                .ok_or(UseDisposition::Rejected)?;
            let source = if let Some(appearance) = edit.remove {
                if opposite.iter().any(|other| {
                    other.position == edit.position
                        && other.create == Some(appearance)
                        && other.destination.is_some()
                }) {
                    if edit.create.is_some() {
                        return Err(UseDisposition::Rejected);
                    }
                    mutations.push(QuestSceneMutation::RemoveCreated {
                        alternate: None,
                        position: at,
                        appearance,
                        allow_missing: edit.allow_missing,
                    });
                    continue;
                }
                let mut candidates = base
                    .ids()
                    .iter()
                    .zip(base.depths())
                    .filter(|(_, depth)| **depth == 0)
                    .enumerate()
                    .filter_map(|(ordinal, (id, _))| {
                        let ordinal = u8::try_from(ordinal).ok()?;
                        let key = placement_key(at, ordinal)?;
                        let facts = map.facts.base_entry(at, ordinal, *id)?;
                        (facts.appearance_id == appearance && !map.facts.base_hidden(key))
                            .then_some((key, map.facts.object_revision(key)))
                    });
                let first = candidates.next();
                if candidates.next().is_some() {
                    return Err(UseDisposition::Rejected);
                }
                if first.is_none() {
                    if edit.create.is_none()
                        && opposite.iter().any(|other| {
                            other.position == edit.position && other.create == Some(appearance)
                        })
                    {
                        mutations.push(QuestSceneMutation::RemoveCreated {
                            alternate: scene.opposite_lever.and_then(|other| {
                                placement_key(
                                    tile(other),
                                    u8::try_from(callback.selector.ordinal?).ok()?,
                                )
                            }),
                            position: at,
                            appearance,
                            allow_missing: edit.allow_missing,
                        });
                        continue;
                    }
                    if edit.allow_missing {
                        continue;
                    }
                    return Err(UseDisposition::Rejected);
                }
                first
            } else {
                None
            };
            if callback.trigger == Trigger::StepOut
                && edit
                    .create
                    .is_some_and(|appearance| visible_scene_placement(map, at, appearance))
            {
                continue;
            }
            let created = edit
                .create
                .map(|appearance| {
                    map.facts
                        .movement_item_facts(appearance)
                        .filter(|facts| !facts.pickupable)
                        .ok_or(UseDisposition::Rejected)
                })
                .transpose()?;
            // Restoring a removed source object retains its placement identity and
            // revision; it does not manufacture another overlay object on every toggle.
            if source.is_none()
                && edit.remove.is_none()
                && destination.is_none()
                && let (Some(facts), Some(passable)) = (created, edit.passable)
            {
                let mut hidden = base
                    .ids()
                    .iter()
                    .zip(base.depths())
                    .filter(|(_, depth)| **depth == 0)
                    .enumerate()
                    .filter_map(|(ordinal, (id, _))| {
                        let ordinal = u8::try_from(ordinal).ok()?;
                        let key = placement_key(at, ordinal)?;
                        let original = map.facts.base_entry(at, ordinal, *id)?;
                        (original.appearance_id == facts.appearance_id
                            && map.facts.base_hidden(key))
                        .then_some((key, map.facts.object_revision(key)))
                    });
                if let Some((key, revision)) = hidden.next() {
                    if hidden.next().is_some() {
                        return Err(UseDisposition::Rejected);
                    }
                    mutations.push(QuestSceneMutation::Restore {
                        key,
                        revision,
                        facts,
                        passable,
                    });
                    continue;
                }
            }
            if callback.trigger == Trigger::StepOut {
                // A movement reset restores an original placement shared by all pads.
                return Err(UseDisposition::Rejected);
            }
            mutations.push(match (source, created, edit.passable) {
                (Some((key, revision)), Some(facts), Some(passable)) => {
                    QuestSceneMutation::Replace {
                        action: None,
                        key,
                        revision,
                        facts,
                        passable,
                    }
                }
                (Some((key, revision)), None, None) => QuestSceneMutation::Remove { key, revision },
                (None, Some(facts), Some(passable)) => QuestSceneMutation::Create {
                    position: at,
                    facts,
                    passable,
                    payment: None,
                    destination,
                    reuse_existing: callback.key == crate::gameplay_transport::quest_callbacks::paid_projection::DREAD_LORD_SCROLL,
                },
                _ => return Err(UseDisposition::Rejected),
            });
        }
        Ok(Some(QuestCallbackProjection::Scene {
            mutations,
            remove_self: scene.remove_self,
            source_reset: None,
        }))
    }
}
