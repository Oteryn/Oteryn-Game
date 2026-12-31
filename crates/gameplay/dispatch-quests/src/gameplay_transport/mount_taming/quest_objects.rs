//! Closed carried-tool callbacks routed through the existing World receipt owner.

#[path = "quest_objects/personal.rs"]
mod personal;

use oteryn_gameplay_quests::quest::world_callbacks::ItemOnTarget;
use oteryn_gameplay_quests::quest::world_callbacks::{Callback, timira_water};
use oteryn_gameplay_quests::quest::{
    live_targets, rottin_walls, shards_laboratory, targuna_ram, threatened_dreams,
    world_contributions,
};

/// Match the exact production key of the required tool or an authored alternative.
pub fn is_required_tool(required: &ItemOnTarget, production_key: &str) -> bool {
    production_key == required.item
        || required
            .alternatives
            .iter()
            .any(|item| item == production_key)
}

/// Select only the wire subject observed in the fenced inventory snapshot.
/// This read does not grant mutation authority; the World writer locks custody.
pub fn matches_source(
    subject: &oteryn_protocol_oteryn::world_object::UseTarget,
    resolved: Option<[u8; 16]>,
    candidate: [u8; 16],
    current_definition: Option<std::num::NonZeroU32>,
) -> bool {
    use oteryn_protocol_oteryn::world_object::UseTarget;
    match subject {
        UseTarget::Item(_) => resolved == Some(candidate),
        UseTarget::ItemByDefinition(definition) => {
            resolved.is_none() && current_definition == Some(*definition)
        }
        UseTarget::WorldObject(_) => false,
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToolRoutes {
    pub dig: String,
    pub callbacks: [String; 2],
    pub any_tool_prefix: String,
    pub selected_quest: String,
    pub admission_quests: [String; 2],
    pub selected_callbacks: std::collections::HashSet<String>,
    pub action_prefix: String,
    pub actions: [u16; 2],
    pub quest_prefixes: Vec<(String, String)>,
    pub place_item: u16,
}

// A malformed embedded record is a build defect.
#[allow(clippy::expect_used)]
pub static ROUTES: std::sync::LazyLock<ToolRoutes> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/quests/carried-tool-routes.json"
    ))
    .expect("invalid embedded quests/carried-tool-routes.json")
});

#[cfg(test)]
#[test]
fn loads_routes() {
    assert!(!ROUTES.selected_callbacks.is_empty() && ROUTES.actions[0] <= ROUTES.actions[1]);
}

pub fn accepts(callback: &Callback) -> bool {
    callback.item_on_target.is_some()
        && (callback.effects.shared_ritual.is_some()
            || callback.effects.pour_fluid.is_some()
            || callback.effects.target_decay.is_some()
            || callback.effects.actor_relative_spawn.is_some()
            || !callback.effects.ambush.is_empty()
            || callback.effects.reward_draw.is_some()
            || callback.effects.random_outcome.is_some()
            || oteryn_gameplay_quests::quest::world_callbacks::tool_outcomes::registered_callback(callback)
            || callback.key == targuna_ram::KEY
            || oteryn_gameplay_quests::quest::world_callbacks::spike_mound::chances(callback)
                .is_some()
            || callback.key == ROUTES.dig
            || callback.skinning_target().is_some()
            || ROUTES.callbacks.contains(&callback.key)
            || callback.shared_encounter_offering().is_some()
            || world_contributions::pump_coal(callback).is_some()
            || oteryn_gameplay_quests::quest::bewitched::contribution(&callback.key)
            || (callback
                .item_on_target
                .as_ref()
                .is_some_and(|tool| tool.selected_instance)
                && (callback.effects.startup_transform.is_some()
                    || personal::accepts(callback)
                    || callback.quest == ROUTES.selected_quest
                    || (callback.requires_world_admission && ROUTES.admission_quests.contains(&callback.quest))
                    || ROUTES.selected_callbacks.contains(&callback.key)
                    || callback.effects.timed_item_placement.is_some()
                    || threatened_dreams::is_light_use(callback)
                    || timira_water::accepts_tool(callback)
                    || oteryn_gameplay_quests::quest::world_callbacks::personal_trial::damselfly_lure(callback)
                    || callback
                        .effects
                        .item_presence
                        .as_ref()
                        .is_some_and(|presence| shards_laboratory::is_seal_rune(callback, presence))
                    || callback.effects.wave.is_some()
                    || callback.effects.timed_item_placement.is_some()
                    || (callback
                        .key
                        .starts_with(&ROUTES.action_prefix)
                        && callback
                            .selector
                            .action
                            .is_some_and(|action| (ROUTES.actions[0]..=ROUTES.actions[1]).contains(&action)))
                    || ROUTES.quest_prefixes.iter()
                    .any(|(quest, prefix)| {
                        callback.quest == *quest && callback.key.starts_with(prefix)
                    })))
            // Any carried tool of these rows will do, so no exact instance has to be named.
            || callback.key.starts_with(&ROUTES.any_tool_prefix)
            || callback.effects.weapon_destruction.is_some()
            || callback.item_on_target.as_ref().is_some_and(ItemOnTarget::uses_destruction_weapons)
            || live_targets::of(&callback.key).is_some()
            || rottin_walls::accepts(callback)
            || callback.effects.place_item == Some(ROUTES.place_item)
            || matches!(
                callback.native_rule,
                Some(oteryn_gameplay_quests::quest::native_rules::NativeRule::IceSealPaint { .. })
            ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use oteryn_gameplay_quests::quest::{native_rules::NativeRule, world_callbacks};

    // mount_taming selects a tool at a placement, then quest_callbacks selects the
    // eligible row again by definition and player state. An authored ordinal can
    // therefore admit its native counterpart (Ape City) through the same USE.
    fn has_authored_tool_route(row: &Callback, callbacks: &[Callback]) -> bool {
        let Some(native) = &row.selector.native else {
            return false;
        };
        callbacks.iter().any(|owner| {
            owner.quest == row.quest
                && owner.trigger == row.trigger
                && owner.actor_kind == row.actor_kind
                && owner.selector.position == Some(native.position)
                && owner.selector.ordinal == Some(u16::from(native.ordinal))
                && owner.selector.appearance == Some(native.appearance)
                && owner.selector.native.is_none()
                && owner.selector.action.is_none()
                && owner.selector.unique.is_none()
                && owner.item_on_target == row.item_on_target
                && accepts(owner)
        })
    }

    #[test]
    fn every_selected_player_tool_has_a_route() -> Result<(), String> {
        use oteryn_gameplay_quests::quest::world_callbacks::{ActorKind, Trigger};
        use oteryn_gameplay_quests::quest::{ice_seal_paint, lightbearer, loader, nimmersatt};

        let lowered =
            loader::load_embedded_quest_state("content-1").map_err(|error| format!("{error:?}"))?;
        let callbacks = world_callbacks::resolved_callbacks(lowered.catalogue())?;
        let basins = lightbearer::callbacks()?;
        let lair = nimmersatt::callbacks()?;
        let mut missing = Vec::new();
        for row in callbacks {
            if row.actor_kind != ActorKind::Player
                || row.trigger != Trigger::Use
                || !row
                    .item_on_target
                    .as_ref()
                    .is_some_and(|tool| tool.selected_instance)
                || accepts(row)
            {
                continue;
            }

            // The direct branch of use_quest_tool_object resolves its own anchor.
            let direct = row.effects.direct_use_area.is_some_and(|[first, last]| {
                row.admits_direct_use(first)
                    && row.admits_direct_use(last)
                    && row.selector.position.is_some()
                    && row
                        .selector
                        .ordinal
                        .is_some_and(|n| u8::try_from(n).is_ok())
            });
            if direct
                || row.selector.target_definition.is_some() // use_ground_definition_callback
                || row.effects.carried_target_transform.is_some() // use_carried_target_transform
                || basins.contains(row) || lair.contains(row) // shared_added_source
                || ice_seal_paint::historical_only(&row.key) // receipt only, fresh paint uses IceSealPaint
                || has_authored_tool_route(row, callbacks)
            {
                continue;
            }
            missing.push(row.key.as_str());
        }
        assert!(missing.is_empty(), "Unrouted tools {missing:#?}");
        Ok(())
    }

    #[test]
    fn all_spirit_shovel_outcomes_reach_the_selected_tool_owner() -> Result<(), String> {
        let callbacks = world_callbacks::load()?;
        let mounds = callbacks
            .iter()
            .filter(|row| world_callbacks::spike_mound::chances(row).is_some());
        let mut count = 0;
        for row in mounds {
            assert!(accepts(row), "{}", row.key);
            count += 1;
        }
        assert_eq!(count, 145);
        Ok(())
    }

    #[test]
    fn ape_city_casks_reach_the_carried_tool_owner_for_both_crowbars() -> Result<(), String> {
        let callbacks = world_callbacks::load()?;
        let casks: Vec<_> = callbacks
            .iter()
            .filter(|callback| {
                callback
                    .key
                    .starts_with("oteryn:quest-callback/ape-city-cask-")
            })
            .collect();
        assert_eq!(casks.len(), 7);
        for cask in casks {
            assert!(
                accepts(cask),
                "{} must reach the carried-tool owner",
                cask.key
            );
            let tool = cask.item_on_target.as_ref().ok_or("cask tool")?;
            for key in ["oteryn:item.tibia.i3304", "oteryn:item.tibia.i9598"] {
                assert!(
                    is_required_tool(tool, key),
                    "{} must accept {key}",
                    cask.key
                );
            }
            assert!(!is_required_tool(tool, "oteryn:item.tibia.i3457"));
        }
        Ok(())
    }

    #[test]
    fn authored_journey_map_tools_reach_the_carried_tool_owner() -> Result<(), String> {
        use oteryn_gameplay_quests::quest::loader::load_embedded_quest_state;

        let lowered =
            load_embedded_quest_state("content-1").map_err(|error| format!("{error:?}"))?;
        let callbacks = world_callbacks::load_for(lowered.catalogue())?;
        for (prefix, expected_count) in [
            ("authored-ape-city-", 5),
            ("beregar/open-pythius-portal", 1),
            ("batch3/the_hidden_city_of_beregar/bridge-foundation", 1),
            ("foolish-", 9),
            ("authored-new-frontier/", 3),
            ("authored-shattered-isles-", 2),
            ("explorer-society/", 3),
            ("druid-ceiron-waterskin", 1),
            ("to-blind-the-enemy/", 1),
            ("roshamuul-", 7),
        ] {
            let selected_tools: Vec<_> = callbacks
                .iter()
                .filter(|callback| {
                    callback
                        .key
                        .strip_prefix("oteryn:quest-callback/")
                        .is_some_and(|key| key.starts_with(prefix))
                        && callback
                            .item_on_target
                            .as_ref()
                            .is_some_and(|tool| tool.selected_instance)
                })
                .collect();
            assert_eq!(selected_tools.len(), expected_count, "{prefix}");
            let unhandled: Vec<_> = selected_tools
                .into_iter()
                .filter(|callback| !accepts(callback))
                .map(|callback| callback.key.as_str())
                .collect();
            assert!(
                unhandled.is_empty(),
                "unhandled {prefix} tools: {unhandled:?}"
            );
        }
        Ok(())
    }

    #[test]
    fn gnome_daily_world_tools_reach_the_carried_tool_owner() -> Result<(), String> {
        let callbacks = world_callbacks::load()?;
        let tools: Vec<_> = callbacks
            .iter()
            .filter(|callback| {
                ["bigfoot-daily", "dangerous-depths-daily", "spike-daily"]
                    .iter()
                    .any(|owner| {
                        callback
                            .key
                            .starts_with(&format!("oteryn:quest-callback/{owner}/"))
                    })
                    && callback.item_on_target.is_some()
            })
            .collect();
        assert_eq!(tools.len(), 138);
        assert!(tools.iter().all(|callback| accepts(callback)));
        let mut unrelated = tools[0].clone();
        unrelated.quest = "oteryn:quest.tibia_tales".into();
        assert!(!accepts(&unrelated));
        Ok(())
    }

    #[test]
    fn children_selected_tools_reach_the_carried_tool_owner() -> Result<(), String> {
        let callbacks = world_callbacks::load()?;
        let children: Vec<_> = callbacks
            .iter()
            .filter(|callback| {
                callback.key.starts_with("oteryn:quest-callback/children-")
                    && callback
                        .item_on_target
                        .as_ref()
                        .is_some_and(|tool| tool.selected_instance)
            })
            .collect();
        assert_eq!(children.len(), 2);
        let unrouted: Vec<_> = children
            .iter()
            .filter(|callback| !accepts(callback))
            .map(|callback| callback.key.as_str())
            .collect();
        assert!(unrouted.is_empty(), "unrouted selected tools: {unrouted:?}");
        Ok(())
    }

    #[test]
    fn thieves_guild_tools_use_the_selected_carried_instance() -> Result<(), String> {
        let callbacks = world_callbacks::load()?;
        for name in ["cathedral-note", "fish-room-key", "sarina-vase"] {
            let key = format!("oteryn:quest-callback/thieves-guild-{name}");
            let callback = callbacks
                .iter()
                .find(|callback| callback.key == key)
                .ok_or(key)?;
            assert!(accepts(callback));
        }
        Ok(())
    }

    #[test]
    fn mirror_and_eclipse_brews_reach_the_carried_tool_owner() -> Result<(), String> {
        let callbacks = world_callbacks::load()?;
        let routes: Vec<_> = callbacks
            .iter()
            .filter(|callback| {
                callback.key == "oteryn:quest-callback/elvenbane-mirror-crystal"
                    || callback
                        .key
                        .starts_with("oteryn:quest-callback/inquisition-eclipse-brew-")
            })
            .collect();
        assert_eq!(routes.len(), 5);
        for callback in routes {
            assert!(accepts(callback), "{}", callback.key);
        }
        Ok(())
    }

    #[test]
    fn authored_daily_task_tools_reach_the_fenced_world_owner() -> Result<(), String> {
        let callbacks = world_callbacks::load()?;
        for (prefix, expected) in [("authored-venore-machine-", 9), ("authored-repenters-", 14)] {
            let tools: Vec<_> = callbacks
                .iter()
                .filter(|callback| {
                    callback
                        .key
                        .strip_prefix("oteryn:quest-callback/")
                        .is_some_and(|key| key.starts_with(prefix))
                })
                .collect();
            assert_eq!(tools.len(), expected);
            for callback in tools {
                assert!(callback.requires_world_admission);
                assert!(accepts(callback), "unrouted task tool {}", callback.key);
            }
        }
        Ok(())
    }

    #[test]
    fn explorer_society_selected_tools_reach_the_fenced_world_owner() -> Result<(), String> {
        let callbacks = world_callbacks::load()?;
        let tools: Vec<_> = callbacks
            .iter()
            .filter(|callback| callback.quest == "oteryn:quest.the_explorer_society_quest")
            .filter(|callback| {
                callback
                    .item_on_target
                    .as_ref()
                    .is_some_and(|tool| tool.selected_instance)
            })
            .collect();
        assert_eq!(tools.len(), 11);
        let unrouted: Vec<_> = tools
            .iter()
            .filter(|callback| !callback.requires_world_admission || !accepts(callback))
            .map(|callback| callback.key.as_str())
            .collect();
        assert!(
            unrouted.is_empty(),
            "unrouted Explorer Society tools: {unrouted:?}"
        );
        Ok(())
    }

    #[test]
    fn blood_brothers_tear_and_plants_reach_the_selected_tool_owner() -> Result<(), String> {
        let callbacks = world_callbacks::load()?;
        let tools: Vec<_> = callbacks
            .iter()
            .filter(|callback| callback.quest == "oteryn:quest.blood_brothers_quest")
            .filter(|callback| callback.item_on_target.is_some())
            .collect();
        for key in [
            "oteryn:quest-callback/blood-brothers-arthei-tear",
            "oteryn:quest-callback/blood-brothers-boreth-plant-1-last",
        ] {
            assert!(tools.iter().any(|callback| callback.key == key), "{key}");
        }
        let unrouted: Vec<_> = tools
            .iter()
            .filter(|callback| !accepts(callback))
            .map(|callback| callback.key.as_str())
            .collect();
        assert!(
            unrouted.is_empty(),
            "unrouted Blood Brothers tools: {unrouted:?}"
        );
        Ok(())
    }

    #[test]
    fn rafzan_swamp_gas_reaches_the_selected_tool_owner() -> Result<(), String> {
        let callbacks = world_callbacks::load()?;
        let sites = callbacks
            .iter()
            .filter(|callback| {
                callback
                    .key
                    .starts_with("oteryn:quest-callback/rafzan-swamp-gas-")
            })
            .collect::<Vec<_>>();
        assert_eq!(sites.len(), 3);
        for site in sites {
            assert!(accepts(site));
            let tool = site.item_on_target.as_ref().ok_or("gas tool")?;
            assert_eq!(tool.item, "oteryn:item.tibia.i17672");
            assert_eq!(
                tool.replacement.as_deref(),
                Some("oteryn:item.tibia.i17673")
            );
        }
        Ok(())
    }

    #[test]
    fn forgotten_knowledge_tools_reach_the_carried_tool_owner() -> Result<(), String> {
        let callbacks = world_callbacks::load()?;
        let tools: Vec<_> = callbacks
            .iter()
            .filter(|callback| {
                callback.quest == "oteryn:quest.forgotten_knowledge_quest"
                    && callback
                        .item_on_target
                        .as_ref()
                        .is_some_and(|tool| tool.selected_instance)
            })
            .collect();
        assert_eq!(tools.len(), 68);
        let unrouted: Vec<_> = tools
            .iter()
            .filter(|callback| !accepts(callback))
            .map(|callback| callback.key.as_str())
            .collect();
        assert!(unrouted.is_empty(), "unrouted selected tools: {unrouted:?}");
        Ok(())
    }

    #[test]
    fn rafzan_signs_and_trunks_reach_the_selected_tool_owner() -> Result<(), String> {
        let callbacks = world_callbacks::load()?;
        let sites = callbacks
            .iter()
            .filter(|callback| {
                matches!(callback.selector.appearance, Some(17677 | 17679))
                    && callback
                        .key
                        .starts_with("oteryn:quest-callback/questpc7-goblin-")
            })
            .collect::<Vec<_>>();
        assert_eq!(sites.len(), 9);
        for site in sites {
            let tool = site.item_on_target.as_ref().ok_or("site tool")?;
            assert!(tool.selected_instance, "{}", site.key);
            assert!(accepts(site), "{}", site.key);
            assert_eq!(
                tool.reusable,
                tool.item.ends_with("17676") && !site.key.ends_with("-last")
            );
        }
        Ok(())
    }

    #[test]
    fn registered_ice_paint_callbacks_reach_the_carried_tool_owner() -> Result<(), String> {
        let callbacks = world_callbacks::load()?;
        let paint: Vec<_> = callbacks
            .iter()
            .filter(|c| matches!(c.native_rule, Some(NativeRule::IceSealPaint { .. })))
            .collect();
        assert_eq!(paint.len(), 198);
        assert!(
            paint.iter().all(|callback| accepts(callback)),
            "registered seal tools cannot fall through to unrelated mining"
        );
        let ram = callbacks
            .iter()
            .find(|c| c.key == targuna_ram::KEY)
            .ok_or("Targuna callback")?;
        assert!(accepts(ram));
        let retained: Vec<_> = callbacks
            .iter()
            .filter(|callback| {
                oteryn_gameplay_quests::quest::ice_seal_paint::historical_only(&callback.key)
            })
            .collect();
        assert_eq!(retained.len(), 9);
        assert!(retained.iter().all(|callback| !accepts(callback)));
        let mut missing_tool = (*paint[0]).clone();
        missing_tool.item_on_target = None;
        assert!(!accepts(&missing_tool));
        let mut unrelated = (*paint[0]).clone();
        unrelated.native_rule = None;
        assert!(!accepts(&unrelated));
        unrelated.key = "oteryn:quest-callback/unrelated".into();
        assert!(!accepts(&unrelated));
        Ok(())
    }
    #[test]
    fn authored_top_of_the_city_dig_reaches_the_carried_tool_owner() -> Result<(), String> {
        let bindings =
            oteryn_gameplay_quests::quest::authored_bindings::Bindings::parse(include_bytes!(
                "../../../../../../content/quests/authored-bindings/top_of_the_city_quest.json"
            ))?;
        let dig = bindings
            .world_callbacks()
            .find(|callback| callback.key == ROUTES.dig)
            .ok_or("Top of the City dig callback")?;
        let tool = dig
            .item_on_target
            .as_ref()
            .ok_or("dig requires a carried tool")?;
        assert_eq!(
            tool.item, "oteryn:item.tibia.i3456",
            "the pick is the selected tool"
        );
        assert!(
            accepts(dig),
            "pick-on-dirt must reach the fenced tool owner"
        );
        assert!(tool.selected_instance);
        assert!(is_required_tool(tool, "oteryn:item.tibia.i3456"));
        assert!(
            !is_required_tool(tool, "oteryn:item.tibia.i3457"),
            "a shovel is the wrong tool"
        );
        let fenced_without_pick = ["oteryn:item.tibia.i3457", "oteryn:item.tibia.i3003"];
        assert!(
            !fenced_without_pick
                .iter()
                .any(|key| is_required_tool(tool, key)),
            "a fenced inventory without the pick selects nothing"
        );
        let others: Vec<_> = bindings
            .world_callbacks()
            .filter(|callback| callback.key != ROUTES.dig)
            .collect();
        assert!(!others.is_empty());
        assert!(others.iter().all(|callback| !accepts(callback)));
        let mut bare_use = dig.clone();
        bare_use.item_on_target = None;
        assert!(!accepts(&bare_use), "a bare USE is not a carried-tool use");
        let mut unrelated = dig.clone();
        unrelated.key = "oteryn:quest-callback/authored-top-of-the-city-crate".into();
        assert!(!accepts(&unrelated));
        Ok(())
    }
    #[test]
    fn world_tool_source_accepts_current_definition_and_exact_handle() -> Result<(), String> {
        use oteryn_protocol_oteryn::{item_view::ItemHandle, world_object::UseTarget};
        let definition = std::num::NonZeroU32::MIN;
        let other = std::num::NonZeroU32::new(2).ok_or("other definition")?;
        let hotkey = UseTarget::ItemByDefinition(definition);
        assert!(matches_source(&hotkey, None, [1; 16], Some(definition)));
        assert!(!matches_source(&hotkey, None, [1; 16], None));
        assert!(!matches_source(&hotkey, None, [1; 16], Some(other)));
        assert!(!matches_source(
            &hotkey,
            Some([1; 16]),
            [1; 16],
            Some(definition)
        ));
        let handle = UseTarget::Item(ItemHandle::new(7).ok_or("handle")?);
        assert!(matches_source(
            &handle,
            Some([1; 16]),
            [1; 16],
            Some(definition)
        ));
        assert!(!matches_source(
            &handle,
            Some([2; 16]),
            [1; 16],
            Some(definition)
        ));
        assert!(!matches_source(&handle, None, [1; 16], Some(definition)));
        Ok(())
    }

    #[test]
    fn tibia_tales_selected_tools_reach_the_world_receipt_owner() -> Result<(), String> {
        let callbacks = world_callbacks::load()?;
        let tools: Vec<_> = callbacks
            .iter()
            .filter(|callback| {
                callback
                    .key
                    .starts_with("oteryn:quest-callback/tibia-tales/")
                    && callback.item_on_target.is_some()
            })
            .collect();
        assert_eq!(tools.len(), 45);
        // Owner-approved 2026-12-14: Crystal 201189f8 construction_kits.lua:97-114 places
        // Jack's furniture on a plain use inside the house, so the five kits reach the
        // owner through its direct-use branch (`admits_direct_use`), not a targeted use.
        let (direct, targeted): (Vec<_>, Vec<_>) = tools
            .into_iter()
            .partition(|callback| callback.effects.direct_use_area.is_some());
        let direct_keys: std::collections::BTreeSet<_> = direct
            .iter()
            .map(|callback| callback.key.as_str())
            .collect();
        assert_eq!(
            direct_keys,
            [2775, 2797, 2799, 2800, 2805]
                .map(|id| format!("oteryn:quest-callback/tibia-tales/jack-kit-{id}"))
                .iter()
                .map(String::as_str)
                .collect()
        );
        for callback in direct {
            let [first, last] = callback.effects.direct_use_area.ok_or("room")?;
            assert!(callback.admits_direct_use(first) && callback.admits_direct_use(last));
            assert!(callback.selector.position.is_some() && callback.selector.ordinal.is_some());
        }
        assert_eq!(targeted.len(), 40);
        assert!(targeted.into_iter().all(accepts));
        Ok(())
    }
}
