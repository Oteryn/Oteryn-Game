//! Source world-object lifecycle bindings. OTS_HYPOTHESIS_ONLY, retained donor corpus.
use super::mechanic_tables::{self, Key, leaked};
use super::world_callbacks::{
    Callback, CallbackEffectSet, NativeSelector, Position, Selector, Storage, Trigger,
};
use serde::Deserialize;

/// The appearance that the source object of a callback needs before it may project.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ReadyObject {
    #[serde(deserialize_with = "leaked")]
    pub(super) callback: Key,
    appearance: u16,
}

#[derive(Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum LionGroup {
    Amphora,
    Flower,
}

/// A native placement of Lion's Rock.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct LionObject {
    group: LionGroup,
    position: Position,
    ordinal: u8,
    appearance: u16,
}

fn lion_objects(group: LionGroup) -> impl Iterator<Item = &'static LionObject> {
    mechanic_tables::get()
        .lion_objects
        .iter()
        .filter(move |object| object.group == group)
}

use crate::quest::mechanic_facts::facts;

facts!(
    "../../../../../content/quests/mechanic-facts/source-world-objects.json",
    pub UNEASY_CRYSTAL: str = uneasy_crystal,
    UNEASY_QUEST: str = uneasy_quest,
    UNEASY_TRACK: str = uneasy_track,
    LIONS_QUEST: str = lions_quest,
    SCROLL: str = scroll,
    LIONS_TRACK: str = lions_track,
    FLOWER: str = flower,
    TALES_START: str = tales_start,
    AMPHORA_PREFIX: str = amphora_prefix,
    FLOWER_PREFIX: str = flower_prefix,
    CRYSTAL_POSITION: position = crystal_position,
    AMPHORA_POSITION: position = amphora_position,
    CRYSTAL_USED: u16 = crystal_used,
    CRYSTAL_RESET_MS: u32 = crystal_reset_ms,
    CRYSTAL: u16 = crystal,
    CRYSTAL_ACTION: u16 = crystal_action,
    REGROWTH_READY: u16 = regrowth_ready,
    AMPHORA: u16 = amphora,
    SHARDS: u16 = shards,
    AMPHORA_RESET_MS: u32 = amphora_reset_ms,
    FLOWER_PICKED: u16 = flower_picked,
    FLOWER_RESET_MS: u32 = flower_reset_ms,
    CRYSTAL_ORDINAL: u8 = crystal_ordinal,
    CRYSTAL_STAGE: i64 = crystal_stage,
    CRYSTAL_NEXT: i64 = crystal_next,
    AMPHORA_STAGE: i64 = amphora_stage,
    AMPHORA_NEXT: i64 = amphora_next,
    FLOWER_STAGE: i64 = flower_stage,
    REWARD_COUNT: u16 = reward_count,
    AMPHORA_MESSAGE: str = amphora_message,
    FLOWER_MESSAGE: str = flower_message,
);

pub(crate) fn uneasy_crystal() -> Callback {
    let mut effects = CallbackEffectSet::default();
    effects.transform = Some(CRYSTAL_USED);
    effects.reset_after_ms = Some(CRYSTAL_RESET_MS);
    Callback {
        step_requirements: None,
        use_range: 1,
        disguise: None,
        remote_teleport: None,
        state_operations: Vec::new(),
        completes: false,
        premium_required: false,
        present: Vec::new(),
        required_travel: Vec::new(),
        failure_teleport: None,
        item_reward: None,
        reward_bundle: false,
        achievements: Vec::new(),
        activation: None,
        requirements: None, track_initials: Default::default(), required_completed_quests: Vec::new(), admission: None, requires_premium: false,
        world_change: None,
        actor_kind: Default::default(),
        opening_only: false,
        requires_world_admission: false,
        key: UNEASY_CRYSTAL.into(),
        quest: UNEASY_QUEST.into(),
        trigger: Trigger::Use,
        selector: Selector { target_definition: None,
        position_aliases: Vec::new(),
        ordinal: None,
            // The retained B3 counterpart has no legacy action attribute.
            native: Some(NativeSelector {
                position: Position { x: CRYSTAL_POSITION.0, y: CRYSTAL_POSITION.1, floor: CRYSTAL_POSITION.2 },
                ordinal: CRYSTAL_ORDINAL,
                appearance: CRYSTAL,
            }),
            position: None,
            unique: None,
            action: Some(CRYSTAL_ACTION),
            appearance: Some(CRYSTAL),
        },
        lever: None,
        reversible: false,
        passages: Vec::new(),
        teleport: None,
        facing: None,
        state_ops: Vec::new(),
        world_requirements: Vec::new(),
        storage: vec![Storage {
        set_if: None,
        add: None,
        read_only: false,
            track: UNEASY_TRACK.into(),
            minimum: CRYSTAL_STAGE,
            maximum: CRYSTAL_STAGE,
            set: CRYSTAL_NEXT,
            preserve: false,
            increment: false,
            at_least: false,
        }],
        minimum_level: None, character_requirements: None,
        experience: None,
        monk_reward: None,
        offerings: Vec::new(),
        item_on_target: None,
        return_on_failure: false,
        failure_message: None,
        success_message: None,
        native_rule: None,
        effects,
        sources: vec![
            "crystalserver:9f5a72c64b87b222a0c8f7c130dadf8e2f125c6d:data-global/scripts/quests/an_uneasy_alliance/actions_crystal_ball.lua:1-24".into(),
        ],
    }
}

/// Source readiness is re-proven by the Channel owner immediately before projection.
pub fn source_is_ready(callback: &Callback, appearance: u16) -> bool {
    if callback.has_fenced_regrowth_reward() {
        return appearance == REGROWTH_READY;
    }
    // Crystal 201189f movement_fire_bug_teleport.lua:9-14 for the Dreamer's Challenge entry.
    (mechanic_tables::get()
        .ready_objects
        .iter()
        .find(|object| object.callback == callback.key)
        .is_none_or(|object| object.appearance == appearance))
        && (!callback
            .item_on_target
            .as_ref()
            .is_some_and(|item| item.selected_instance)
            || (callback.effects.transform.is_none()
                && callback
                    .item_on_target
                    .as_ref()
                    .is_none_or(|item| item.target_replacement.is_none()))
            // A row that names the form it needs is ready in that form, not in the first one.
            || callback
                .effects
                .requires_form
                .or(callback
                    .selector
                    .native
                    .as_ref()
                    .map(|binding| binding.appearance))
                .or(callback.selector.appearance)
                .is_none_or(|expected| expected == appearance))
}

/// Crystal 201189f movements_lions_rock.lua:54-108, OTS_HYPOTHESIS_ONLY.
pub(crate) fn lions_amphora() -> Vec<Callback> {
    use super::reward_callbacks::ItemReward;
    use super::world_callbacks::TargetTransform;
    lion_objects(LionGroup::Amphora)
        .enumerate().map(|(index, object)| {
            let LionObject { position, ordinal, appearance, .. } = *object;
            let mut callback = uneasy_crystal();
            callback.key = format!("{AMPHORA_PREFIX}{index}");
            callback.quest = LIONS_QUEST.into();
            callback.trigger = Trigger::StepIn;
            callback.requires_world_admission = true;
            callback.selector = Selector { target_definition: None,
        position_aliases: Vec::new(),
        ordinal: None,
                native: Some(NativeSelector { position, ordinal, appearance }),
                position: None, unique: None, action: None, appearance: Some(appearance),
            };
            callback.effects = CallbackEffectSet::default();
            callback.effects.target_transform = Some(TargetTransform {
                position: Position { x: AMPHORA_POSITION.0, y: AMPHORA_POSITION.1, floor: AMPHORA_POSITION.2 }, from: AMPHORA, to: SHARDS, reset_after_ms: AMPHORA_RESET_MS,
            });
            callback.effects.item_reward = Some(ItemReward {
        key_number: None,
        backpack_outputs: Vec::new(),
                premium: false, item: SCROLL.into(), count: REWARD_COUNT,
                contents: Vec::new(), text: None, additional: Vec::new(),
            });
            callback.storage = vec![Storage {
                add: None,
                read_only: false,
                set_if: None,
                track: LIONS_TRACK.into(),
                minimum: AMPHORA_STAGE, maximum: AMPHORA_STAGE, set: AMPHORA_NEXT, preserve: false, increment: false, at_least: false,
            }];
            callback.success_message = Some(AMPHORA_MESSAGE.into());
            callback.sources = vec!["crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/scripts/quests/lions_rock/movements_lions_rock.lua:54-108".into()];
            callback
        }).collect()
}

/// Crystal 201189f actions_lions_rock.lua:86-104, OTS_HYPOTHESIS_ONLY.
pub(crate) fn lions_flowers() -> Vec<Callback> {
    use super::reward_callbacks::ItemReward;
    // (33133,32359,-6) and (33157,32364,-6) are already owned by the
    // authored content/quests/world-callbacks/m07-lion-offerings.json
    // lion-flower-west/east; a second owner makes their USE ambiguous.
    lion_objects(LionGroup::Flower).enumerate().map(|(index, object)| {
        let LionObject { position, ordinal, appearance, .. } = *object;
        let mut callback = uneasy_crystal();
        callback.key = format!("{FLOWER_PREFIX}{index}");
        callback.quest = LIONS_QUEST.into();
        callback.requires_world_admission = true;
        callback.selector = Selector { target_definition: None,
        position_aliases: Vec::new(),
        ordinal: None,
            native: Some(NativeSelector { position, ordinal, appearance }),
            position: None, unique: None, action: None, appearance: Some(appearance),
        };
        callback.effects = CallbackEffectSet::default();
        callback.effects.transform = Some(FLOWER_PICKED);
        callback.effects.reset_after_ms = Some(FLOWER_RESET_MS);
        callback.effects.item_reward = Some(ItemReward {
        key_number: None,
        backpack_outputs: Vec::new(), premium: false,
            item: FLOWER.into(), count: REWARD_COUNT, contents: Vec::new(),
            text: None, additional: Vec::new(),
        });
        callback.storage = [
            (LIONS_TRACK, i64::from(i32::MAX)),
            (TALES_START, FLOWER_STAGE),
        ].into_iter().map(|(track,maximum)| Storage {
            add: None,
            read_only: false,
            set_if: None,
            track: track.into(), minimum: 0, maximum, set: FLOWER_STAGE,
            preserve: false, increment: false, at_least: true,
        }).collect();
        callback.success_message = Some(FLOWER_MESSAGE.into());
        callback.sources = vec!["crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/scripts/quests/lions_rock/actions_lions_rock.lua:86-104".into()];
        callback
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lions_flower_regrowth_preserves_progress_and_requires_a_fenced_source() -> Result<(), String>
    {
        let callbacks = super::super::world_callbacks::load()?;
        let flowers: Vec<_> = callbacks
            .iter()
            .filter(|c| c.key.contains("m44-lions-flower-"))
            .collect();
        assert_eq!(flowers.len(), 6);
        for callback in flowers {
            assert!(source_is_ready(callback, 21388));
            assert!(!source_is_ready(callback, 21935));
            assert_eq!(callback.effects.transform, Some(21935));
            assert_eq!(callback.effects.reset_after_ms, Some(60_000));
            assert_eq!(
                callback
                    .effects
                    .item_reward
                    .as_ref()
                    .ok_or("flower reward")?
                    .item,
                "oteryn:item.tibia.i21389"
            );
            assert!(
                callback
                    .storage
                    .iter()
                    .all(|state| state.at_least && state.set == 1)
            );
            let document =
                |c: &Callback| serde_json::json!({"schema":1,"callbacks":[c]}).to_string();
            super::super::world_callbacks::parse(&document(callback))?;
            for mutation in 0..3 {
                let mut invalid = callback.clone();
                match mutation {
                    0 => invalid.key = "oteryn:quest-callback/unfenced-flower".into(),
                    1 => invalid.effects.reset_after_ms = None,
                    _ => invalid.selector.native = None,
                }
                assert!(super::super::world_callbacks::parse(&document(&invalid)).is_err());
            }
        }
        Ok(())
    }
    #[test]
    fn lions_amphora_step_ring_has_eight_bound_sources_and_one_scroll_reward() -> Result<(), String>
    {
        let callbacks = super::super::world_callbacks::load()?;
        let ring: Vec<_> = callbacks
            .iter()
            .filter(|c| c.key.contains("m44-lions-amphora-"))
            .collect();
        assert_eq!(ring.len(), 8);
        for callback in ring {
            assert_eq!(callback.trigger, Trigger::StepIn);
            assert!(callback.has_fenced_step_reward());
            let value = serde_json::to_value(&callback.effects).map_err(|e| e.to_string())?;
            assert_eq!(value["target_transform"]["from"], 21945);
            assert_eq!(value["target_transform"]["to"], 21946);
            assert_eq!(value["target_transform"]["reset_after_ms"], 15000);
            assert_eq!(value["item_reward"]["item"], "oteryn:item.tibia.i21467");
            assert_eq!(value["item_reward"]["count"], 1);
            assert_eq!(
                (
                    callback.storage[0].minimum,
                    callback.storage[0].maximum,
                    callback.storage[0].set
                ),
                (4, 4, 5)
            );
            super::super::world_callbacks::parse(
                &serde_json::json!({"schema":1,"callbacks":[callback]}).to_string(),
            )?;
        }
        Ok(())
    }
    #[test]
    fn lions_rock_pagodas_bind_each_offering_and_both_questline_phases() -> Result<(), String> {
        let callbacks = super::super::world_callbacks::load()?;
        let trials: Vec<_> = callbacks
            .iter()
            .filter(|c| {
                matches!(
                    c.key.as_str(),
                    "oteryn:quest-callback/m07/lion-strength"
                        | "oteryn:quest-callback/m07/lion-beauty"
                        | "oteryn:quest-callback/m07/lion-tears"
                )
            })
            .collect();
        assert_eq!(trials.len(), 3);
        let loaded = super::super::loader::load_embedded_quest_state("lion-owner")
            .map_err(|error| format!("{error:?}"))?;
        let catalogue = loaded.catalogue();
        for callback in trials {
            let native = callback.selector.native.as_ref().ok_or("native trial")?;
            assert_eq!(
                callbacks
                    .iter()
                    .filter(|other| other.trigger == callback.trigger
                        && other.selector.native.as_ref() == Some(native))
                    .count(),
                1,
                "each native offering has exactly one dispatch owner"
            );
            assert!(
                !callbacks
                    .iter()
                    .any(
                        |other| ["strength", "beauty", "tears"].iter().any(|name| other
                            .key
                            .starts_with(&format!("oteryn:quest-callback/m44-lions-{name}/")))
                            || super::super::lions_rock::binding(&other.key).is_some()
                    )
            );
            super::super::world_callbacks::parse(
                &serde_json::json!({"schema":1,"callbacks":[callback]}).to_string(),
            )?;
            let passage = callback.passages.first().ok_or("pagoda")?;
            assert_eq!(passage.appearance, 2074);
            assert_eq!(passage.replacement, Some(2075));
            assert_eq!(callback.effects.passages_reset_after_ms, Some(15000));
            assert_eq!(callback.storage[0].set, 1);
            assert!(!callback.item_on_target.as_ref().ok_or("offering")?.reusable);
            let mut invalid = callback.clone();
            invalid.effects.passages_reset_after_ms = Some(0);
            assert!(
                super::super::world_callbacks::parse(
                    &serde_json::json!({"schema":1,"callbacks":[invalid]}).to_string()
                )
                .is_err()
            );
            // Crystal actions_lions_rock.lua:61-66: both first and later phases.
            assert_eq!(callback.state_ops.len(), 1);
            assert_eq!(
                callback.state_ops[0].track,
                super::super::lions_rock::QUESTLINE
            );
            let flag = &callback.storage[0].track;
            let counter = &callback.state_ops[0].track;
            let transition = catalogue
                .transition(&callback.key)
                .ok_or("trial transition")?;
            for (before, after) in [
                (0, 2),
                (1, 2),
                (2, 3),
                (3, 4),
                (i64::from(i32::MAX) - 1, i64::from(i32::MAX)),
            ] {
                let values = std::collections::BTreeMap::from([
                    (flag.clone(), 0),
                    (counter.clone(), before),
                ]);
                let changes = catalogue
                    .evaluate(transition, &values, 0)
                    .map_err(|error| format!("{error:?}"))?;
                assert_eq!(
                    changes
                        .iter()
                        .find(|change| &change.track == counter)
                        .ok_or("counter change")?
                        .after,
                    after
                );
                assert_eq!(
                    changes
                        .iter()
                        .find(|change| &change.track == flag)
                        .ok_or("flag change")?
                        .after,
                    1
                );
            }
            for (progress, completed) in [(4, 1), (i64::from(i32::MAX), 0)] {
                let values = std::collections::BTreeMap::from([
                    (flag.clone(), completed),
                    (counter.clone(), progress),
                ]);
                assert!(catalogue.evaluate(transition, &values, 0).is_err());
            }
        }
        Ok(())
    }
    #[test]
    fn dreamer_fire_bug_entry_requires_the_shared_lit_glyph() {
        let mut callback = uneasy_crystal();
        callback.key = "oteryn:quest-callback/dreamers-challenge-fire-bug-entry".into();
        assert!(source_is_ready(&callback, 1949));
        assert!(!source_is_ready(&callback, 3134));
        assert!(!source_is_ready(&callback, 1948));
    }

    #[test]
    fn uneasy_native_counterpart_matches_the_retained_bare_map_object() -> Result<(), String> {
        let callback = uneasy_crystal();
        let native = callback
            .selector
            .native
            .as_ref()
            .ok_or("missing native counterpart")?;
        assert_eq!(
            (
                native.position.x,
                native.position.y,
                native.position.floor,
                native.ordinal,
                native.appearance
            ),
            (33155, 31297, -3, 2, 10186)
        );
        assert_eq!(callback.selector.action, Some(40030));
        Ok(())
    }
    /// Crystal forgotten_knowledge/actions_plant.lua:414-437: the phial takes the seeded pot only.
    #[test]
    fn a_tool_that_needs_a_later_form_is_ready_in_that_form() {
        let mut callback = uneasy_crystal();
        callback.key = "oteryn:quest-callback/test/water".into();
        callback.effects.transform = None;
        callback.item_on_target = Some(super::super::world_callbacks::ItemOnTarget {
            source_fluid_subtype: None,
            item: "oteryn:item.tibia.i23810".into(),
            alternatives: Vec::new(),
            count: 1,
            replacement: None,
            target_replacement: Some(23815),
            target_remove: false,
            reusable: true,
            on_step: false,
            selected_instance: true,
            ingredients: Vec::new(),
        });
        assert!(source_is_ready(&callback, 10186));
        assert!(!source_is_ready(&callback, 23816));
        callback.effects.requires_form = Some(23816);
        assert!(source_is_ready(&callback, 23816));
        assert!(!source_is_ready(&callback, 10186));
        assert!(!source_is_ready(&callback, 23815));
    }

    #[test]
    fn uneasy_busy_crystal_cannot_advance_another_players_quest() {
        let callback = uneasy_crystal();
        assert!(source_is_ready(&callback, 10186));
        assert!(!source_is_ready(&callback, 10187));
        assert!(!source_is_ready(&callback, 10185));
        let mut unrelated = callback;
        unrelated.key = "oteryn:quest-callback/other-source".into();
        assert!(source_is_ready(&unrelated, 10187));
    }
}
