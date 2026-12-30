//! Core part of `gameplay_transport::quest_callbacks`, moved unchanged from `oteryn-gameplay-dispatch`.

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CallbackRoutes<'a> {
    pub eroth_authored_mirror: &'a str,
    pub orchid: &'a str,
    pub fire_door: &'a str,
    pub aster: &'a str,
    pub palace_door: &'a str,
    pub authored: &'a str,
    pub supplemental: &'a str,
    pub preferred: std::collections::BTreeMap<&'a str, &'a str>,
    pub animals: Vec<&'a str>,
    pub ape_pairs: std::collections::BTreeMap<&'a str, &'a str>,
    pub chest_owners: std::collections::BTreeMap<&'a str, &'a str>,
    pub ape_stage: &'a str,
    pub inscription: &'a str,
    pub sign: &'a str,
    pub nightmare_entry: &'a str,
    pub grave: &'a str,
    pub frontier: &'a str,
    pub spirithunters: &'a str,
    pub hidden_threats: &'a str,
    pub rookie_pile: &'a str,
    pub spike_transform: &'a str,
    pub shrine_reply: &'a str,
    pub first_unique: u16,
    pub last_unique: u16,
    pub bear_actions: Vec<&'a str>,
    pub bear_ordinal: u8,
    pub ingresses: std::collections::BTreeMap<&'a str, u8>,
    pub elevators: Vec<&'a str>,
    pub elevator_appearances: [u16; 2],
    pub desk: (u16, u16, i8),
    pub desk_appearance: u16,
    pub waterfalls: Vec<&'a str>,
    pub waterfall_action: u16,
    pub net_ordinal: u8,
}

// Malformed embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static ROUTES: std::sync::LazyLock<CallbackRoutes<'static>> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../content/quests/callback-routes.json"
    ))
    .expect("invalid embedded callback-routes")
});

#[test]
fn loads_callback_routes() {
    assert!(
        ROUTES.first_unique <= ROUTES.last_unique
            && !ROUTES.ape_pairs.is_empty()
            && CLEARING.min.floor == CLEARING.max.floor
    );
}

pub mod annihilator;
pub mod chest_feedback;
pub mod court_warlock;
pub mod creature_effects;
pub mod daily_world_gates;
pub mod definition_target;
pub mod dreamer_puzzles;
pub mod encounter;
pub mod endurance;
pub mod fireworks;
pub mod fuses;
pub mod live_targets;
pub mod maior;
pub mod make_believe;
pub mod monsters;
pub mod mummy;
pub mod party_transfer;
pub mod personal_encounter;
pub mod personal_trial;
pub mod phosphorus;
pub mod scene_items;
pub mod scheduler;
pub mod script_actors;
pub mod script_debts;
pub mod scripts;
pub mod shared_latch;
pub mod soul_war_reward;
pub mod source_transforms;
pub mod startup_transforms;
pub mod target_range;
pub mod timed_encounter;
pub mod timira;
pub mod timira_bonus;
pub mod vitals;

use super::AdmissionOwners;
use super::actor_spell::ChannelSpellStates;
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::durability::quest_state::QuestCause;
use crate::durability::quest_state::QuestTransitionRequest;
use crate::durability::quest_world_callback::QuestWorldContext;
use crate::durability::quest_world_callback::paid_projection::PaidArrival;
use crate::foundation::ChannelRuntimeV1;
use crate::foundation::CommandId;
use crate::foundation::CommandRef;
use crate::foundation::ExactActorRef;
use crate::foundation::GameSessionId;
use crate::foundation::MovementLocalPosition;
use crate::foundation::MovementPositionSnapshot;
use crate::map::boot::BundleMap;
use crate::map::overlay::TilePos;
use crate::map::view::MapFacts;
use crate::map::view::placement_key;
pub use encounter::room_contains;
use oteryn_gameplay_quests::quest::world_callbacks;
use oteryn_gameplay_quests::quest::world_callbacks::Callback;
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_gameplay_quests::quest::world_callbacks::Trigger;
use oteryn_gameplay_quests::quest::world_callbacks::VampireCoffinKind;
use oteryn_protocol_oteryn::world_object::UseDisposition;
#[cfg(any(test, feature = "test-support"))]
use std::sync::OnceLock;

/// The boot refuses invalid embedded callbacks with the quest state catalogue.
pub fn callbacks() -> &'static [Callback] {
    world_callbacks::embedded_callbacks().unwrap_or_default()
}

pub fn tile(p: Position) -> TilePos {
    TilePos {
        x: p.x,
        y: p.y,
        floor: p.floor,
    }
}

pub fn local(p: Position) -> MovementLocalPosition {
    MovementLocalPosition {
        x: i32::from(p.x),
        y: i32::from(p.y),
        floor: -i16::from(p.floor),
    }
}

pub fn native(p: MovementLocalPosition) -> Option<TilePos> {
    Some(TilePos {
        x: p.x.try_into().ok()?,
        y: p.y.try_into().ok()?,
        floor: i8::try_from(p.floor).ok()?.checked_neg()?,
    })
}

pub struct MerchantClearing {
    pub merchant: &'static str,
    pub net: u16,
    pub corpse: u16,
    pub min: Position,
    pub max: Position,
}

// Use the same Rottin Wood wave and loot selectors as the quest owner.
#[allow(clippy::expect_used)]
pub static CLEARING: std::sync::LazyLock<MerchantClearing> = std::sync::LazyLock::new(|| {
    let rows = world_callbacks::embedded_callbacks().expect("invalid merchant callbacks");
    let wave = rows
        .iter()
        .find(|row| row.starts_merchant_wave())
        .expect("missing merchant wave");
    let room = wave
        .effects
        .encounter
        .as_ref()
        .expect("missing merchant clearing");
    let corpse = rows
        .iter()
        .find(|row| row.effects.loot_merchant)
        .and_then(|row| row.selector.appearance)
        .expect("missing merchant corpse");
    MerchantClearing {
        merchant: room
            .monsters
            .first()
            .expect("missing merchant")
            .creature
            .as_str(),
        net: wave.effects.place_item.expect("missing merchant net"),
        corpse,
        min: room.room_min,
        max: room.room_max,
    }
});
pub fn captured_merchant(
    map: &BundleMap,
    key: u64,
) -> Option<(TilePos, crate::map::view::EntryFacts)> {
    use crate::map::view::{EntrySource, MapFacts};
    if key >> 62 != 2 {
        return None;
    }
    let (pos, id) = map.facts.movement_item(key)?;
    let entry = map.facts.movement_items(pos).into_iter().find(|entry| {
        entry.source == EntrySource::Added(id) && entry.facts.appearance_id == CLEARING.corpse
    })?;
    (!entry.facts.pickupable && !map.facts.house_tile(pos)).then_some((pos, entry.facts))
}

/// Resolve only a closed authored shared callback's actual server-created object.
/// The stable origin and current custody must agree; a dropped lookalike fails.
pub fn shared_added_source(
    map: &BundleMap,
    callback: &Callback,
    key: u64,
) -> Option<(crate::map::overlay::TilePos, crate::map::view::EntryFacts)> {
    use crate::map::view::{EntrySource, MapFacts};
    if callback.effects.loot_merchant {
        let (pos, facts) = captured_merchant(map, key)?;
        return callback
            .selector
            .matches_position(Position {
                x: pos.x,
                y: pos.y,
                floor: pos.floor,
            })
            .then_some((pos, facts));
    }
    let (appearance, x, y, z) =
        oteryn_gameplay_items::event_planting::world_change_item_source(key)?;
    let pos = crate::map::overlay::TilePos {
        x,
        y,
        floor: -(i8::try_from(z).ok()?),
    };
    let timira_sparkle = super::world_respawns::timira_water::matches_source(
        callback,
        Position {
            x,
            y,
            floor: pos.floor,
        },
        appearance,
    );
    if (!timira_sparkle && callback.selector.position.map(tile) != Some(pos))
        || callback.selector.appearance != Some(appearance)
        || callback.selector.unique.is_some()
        || callback.selector.action.is_some()
        || !(world_callbacks::light_period::owns(callback)
            || oteryn_gameplay_quests::quest::shared_world_progress::callbacks()
                .iter()
                .any(|expected| expected == callback)
            || oteryn_gameplay_quests::quest::lightbearer::callbacks()
                .is_ok_and(|callbacks| callbacks.contains(callback))
            || oteryn_gameplay_quests::quest::fire_feathered_native::callbacks()
                .iter()
                .any(|expected| expected == callback)
            || super::world_respawns::raven_herb::matches_source(
                callback,
                Position {
                    x,
                    y,
                    floor: pos.floor,
                },
                appearance,
            )
            || super::world_respawns::secret_chamber_blooms::matches_source(
                callback,
                Position {
                    x,
                    y,
                    floor: pos.floor,
                },
                appearance,
            )
            || timira_sparkle
            || timira_bonus::matches_source(callback, pos, appearance)
            || encounter::escape_sources::matches_source(
                callback,
                Position {
                    x,
                    y,
                    floor: pos.floor,
                },
                appearance,
            )
            || oteryn_gameplay_quests::quest::nimmersatt::callbacks()
                .is_ok_and(|expected| expected.iter().any(|expected| expected == callback))
            || oteryn_gameplay_quests::quest::deepling_boss_access::matches(
                &callback.key,
                Position {
                    x: pos.x,
                    y: pos.y,
                    floor: pos.floor,
                },
                appearance,
            ))
        || map.facts.house_tile(pos)
        || map.facts.movement_item(key)?.0 != pos
    {
        return None;
    }
    let entry = map
        .facts
        .movement_items(pos)
        .into_iter()
        .find(|entry| matches!(entry.source,EntrySource::Added(id) if id.get()==key))?;
    (!entry.facts.pickupable && entry.facts.bound && entry.facts.appearance_id == appearance)
        .then_some((pos, entry.facts))
}

// The shared claim proof authorizes a retained UID at the callback's exact
// selector. An object with a different action keeps that action's owner.
fn matches_legacy_chest_uid(
    map: &BundleMap,
    callback: &Callback,
    key: u64,
    appearance: u16,
) -> bool {
    map.facts.quest_callback_source_bound(key)
        && map.facts.action_at(key).is_none()
        && !map.facts.base_hidden(key)
        && world_callbacks::legacy_world_source_unique(callback).is_ok_and(|unique| {
            unique.is_some_and(|uid| {
                map.facts
                    .quest_callback_matches(key, Some(uid), None, Some(appearance))
            })
        })
}

pub fn native_source_matches(
    map: &BundleMap,
    callback: &Callback,
    key: u64,
    id: u32,
    appearance: u16,
) -> bool {
    if let Some(from) = callback.effects.native_teleport_from {
        map.facts
            .quest_callback_native_teleport(key, appearance, tile(from))
    } else {
        map.facts.quest_callback_native_object(key, id, appearance)
    }
}

/// The appearance a placement shows now, through transforms and open swaps.
fn current_form(map: &BundleMap, key: u64) -> Option<u16> {
    let (pos, ordinal) = crate::map::view::placement_of(key)?;
    let id = map
        .overlay
        .base()
        .tile(pos.x, pos.y, pos.floor)
        .and_then(|base| {
            base.ids()
                .iter()
                .zip(base.depths())
                .filter(|(_, depth)| **depth == 0)
                .nth(usize::from(ordinal))
                .map(|(id, _)| *id)
        })?;
    map.facts
        .base_entry(pos, ordinal, id)
        .map(|facts| facts.appearance_id)
}

pub fn matches(map: &BundleMap, callback: &Callback, key: u64) -> bool {
    if callback.effects.survey.is_some() {
        return false;
    }
    if callback
        .effects
        .requires_swap
        .as_deref()
        .is_some_and(|name| !map.facts.timed_swap_open(name))
        || callback
            .effects
            .requires_form
            .is_some_and(|form| current_form(map, key) != Some(form))
    {
        return false;
    }
    if let Some(matches) = super::world_respawns::timira_water::matches_shore(map, callback, key) {
        return matches;
    }
    if let Some(variant) = callback.key.strip_prefix(ROUTES.nightmare_entry)
        && !daily_world_gates::nightmare_entry_active(map, variant)
    {
        return false;
    }
    if callback.effects.loot_merchant
        || oteryn_gameplay_items::event_planting::world_change_item_source(key).is_some()
    {
        return shared_added_source(map, callback, key).is_some();
    }
    if world_callbacks::light_period::owns(callback) {
        return false;
    }
    let Some((pos, ordinal)) = crate::map::view::placement_of(key) else {
        return false;
    };
    if callback.effects.startup_transform.is_some() {
        return startup_transforms::matches_active(map, callback, key);
    }
    if callback.opens_quest_door() && map.facts.doors().opening_requirement(key).is_none() {
        return false;
    }
    // Crystal actions_trap.lua bounds the encounter and its cleanup to this clearing.
    if callback.effects.place_item.is_some()
        && callback.effects.place_item == Some(CLEARING.net)
        && (ordinal != ROUTES.net_ordinal
            || pos.floor != CLEARING.min.floor
            || !(CLEARING.min.x..=CLEARING.max.x).contains(&pos.x)
            || !(CLEARING.min.y..=CLEARING.max.y).contains(&pos.y))
    {
        return false;
    }
    if let Some(row) = oteryn_gameplay_quests::quest::live_targets::of(&callback.key) {
        return live_targets::matches(map, callback, row, key);
    }
    // Definition selectors are admitted through live Ground handles.
    if callback.selector.target_definition.is_some() {
        return false;
    }
    if callback.key == oteryn_gameplay_quests::quest::barbarian_mead::AWAKE_BEAR
        || ROUTES.bear_actions.contains(&callback.key.as_str())
    {
        // Bear actions are selected by the live form at the same source cell.
        // The original palette identity stays awake even during a stun.
        return ordinal == ROUTES.bear_ordinal
            && !map.facts.base_hidden(key)
            && callback
                .selector
                .position
                .is_some_and(|expected| tile(expected) == pos)
            && map
                .overlay
                .base()
                .tile(pos.x, pos.y, pos.floor)
                .and_then(|base| {
                    base.ids()
                        .iter()
                        .zip(base.depths())
                        .filter(|(_, depth)| **depth == 0)
                        .nth(usize::from(ordinal))
                })
                .and_then(|(id, _)| map.facts.base_entry(pos, ordinal, *id))
                .is_some_and(|live| callback.selector.appearance == Some(live.appearance_id));
    }
    // These source-bound World ingresses retain no startup UID/AID in B3.
    // An appearance elsewhere in the stack cannot impersonate their source.
    let source_ordinal = ROUTES.ingresses.get(callback.key.as_str()).copied();
    if source_ordinal.is_some_and(|source| source != ordinal) {
        return false;
    }
    if let Some(outcome) = &callback.effects.random_outcome
        && callback.selector.native.is_none()
    {
        return callback.selector.matches_position(Position {
            x: pos.x,
            y: pos.y,
            floor: pos.floor,
        }) && callback.selector.ordinal == Some(u16::from(ordinal))
            && !map.facts.quest_callback_source_bound(key)
            && !map.facts.house_tile(pos)
            && !map.facts.base_hidden(key)
            && map
                .overlay
                .base()
                .tile(pos.x, pos.y, pos.floor)
                .and_then(|base| {
                    let (id, _) = base
                        .ids()
                        .iter()
                        .zip(base.depths())
                        .filter(|(_, depth)| **depth == 0)
                        .nth(usize::from(ordinal))?;
                    (map.facts.quest_callback_base_appearance(pos, ordinal, *id)
                        == Some(outcome.base_appearance))
                    .then(|| map.facts.base_entry(pos, ordinal, *id))
                    .flatten()
                })
                .is_some_and(|entry| Some(entry.appearance_id) == callback.selector.appearance);
    }
    if let Some(binding) = &callback.selector.native {
        // Eroth's authored route shares the donor crystal's retained AID with
        // the legacy route. Require the exact source action and native placement.
        let eroth_crystal = callback.key == ROUTES.eroth_authored_mirror
            && callback.selector.action.is_some_and(|action| {
                map.facts
                    .quest_callback_matches(key, None, Some(action), Some(binding.appearance))
            })
            && !map.facts.house_tile(pos)
            && !map.facts.base_hidden(key);
        let matched = tile(binding.position) == pos
            && ordinal == binding.ordinal
            && map
                .overlay
                .base()
                .tile(pos.x, pos.y, pos.floor)
                .and_then(|base| {
                    base.ids()
                        .iter()
                        .zip(base.depths())
                        .filter(|(_, depth)| **depth == 0)
                        .nth(usize::from(ordinal))
                        .map(|(id, _)| *id)
                })
                .is_some_and(|id| {
                    if let Some(appearance) = callback.effects.source_appearance
                        && !map
                            .facts
                            .base_entry(pos, ordinal, id)
                            .is_some_and(|facts| facts.appearance_id == appearance)
                    {
                        return false;
                    }
                    if dreamer_puzzles::matches_source(map, callback, key, binding.appearance) {
                        return true;
                    }
                    use world_callbacks::StepInTransition;
                    match callback.effects.step_in_transition {
                        Some(StepInTransition::FloorChange) => {
                            map.floors.contains(pos)
                                && map.facts.quest_callback_native_object(
                                    key,
                                    id,
                                    binding.appearance,
                                )
                        }
                        Some(StepInTransition::Teleport { destination })
                            if callback.effects.scripted_teleport =>
                        {
                            if callback.key == encounter::thalassara_access::PORTAL {
                                return encounter::thalassara_access::matches_open_portal(
                                    map, key, id,
                                );
                            }
                            if callback.key == encounter::thalassara_access::EXIT {
                                return encounter::thalassara_access::matches_exit(
                                    map,
                                    key,
                                    binding.appearance,
                                );
                            }
                            map.facts
                                .quest_callback_native_object(key, id, binding.appearance)
                                || (map.floors.teleport(pos) == Some(tile(destination))
                                    && map.facts.quest_callback_native_teleport(
                                        key,
                                        binding.appearance,
                                        tile(destination),
                                    ))
                        }
                        Some(StepInTransition::Teleport { destination }) => {
                            map.floors.teleport(pos) == Some(tile(destination))
                                && map.facts.quest_callback_native_teleport(
                                    key,
                                    binding.appearance,
                                    tile(destination),
                                )
                        }
                        None => {
                            eroth_crystal
                                || native_source_matches(map, callback, key, id, binding.appearance)
                                || matches_legacy_chest_uid(map, callback, key, binding.appearance)
                                // The grave retains its epitaph as a sparse map attribute.
                                || (callback.key == ROUTES.grave
                                    && !map.facts.base_hidden(key)
                                    && !map.facts.quest_callback_source_bound(key)
                                    && map.facts.quest_callback_matches(
                                        key,
                                        None,
                                        None,
                                        Some(binding.appearance),
                                    ))
                        }
                    }
                });
        // Counterpart adapters retain a separately authoritative legacy route.
        // Native-only selectors must never become an unconstrained fallback.
        if matched
            || callback.key == oteryn_gameplay_quests::quest::threatened_dreams::KROAZUR_ENTRY
            || callback.effects.step_in_transition.is_some()
            || (callback.selector.position.is_none()
                && callback.selector.unique.is_none()
                && callback.selector.action.is_none())
        {
            return matched;
        }
    }
    if callback.selector.native.is_some()
        && callback
            .item_on_target
            .as_ref()
            .is_some_and(|item| item.selected_instance)
    {
        return false;
    }
    if oteryn_gameplay_quests::quest::shared_switches::native::bindings(&callback.key)
        .iter()
        .any(|binding| {
            tile(binding.position) == pos
                && ordinal == binding.ordinal
                && map
                    .overlay
                    .base()
                    .tile(pos.x, pos.y, pos.floor)
                    .and_then(|base| {
                        base.ids()
                            .iter()
                            .zip(base.depths())
                            .filter(|(_, depth)| **depth == 0)
                            .nth(usize::from(ordinal))
                            .map(|(id, _)| *id)
                    })
                    .is_some_and(|id| {
                        map.facts
                            .quest_callback_native_object(key, id, binding.appearance)
                    })
        })
    {
        return true;
    }
    if let Some(binding) =
        oteryn_gameplay_quests::quest::carried_step::native_binding(&callback.key)
        && tile(binding.position) == pos
        && ordinal == binding.ordinal
        && map.facts.quest_callback_native_teleport(
            key,
            binding.appearance,
            tile(binding.raw_destination),
        )
    {
        return true;
    }
    let selector = &callback.selector;
    // A native-only selector has no legacy alternative. Empty legacy terms
    // must not turn an exact source mismatch into a wildcard over every tile.
    if selector.position.is_none()
        && selector.unique.is_none()
        && selector.action.is_none()
        && selector.appearance.is_none()
    {
        return false;
    }
    // Crystal action_elevator.lua:18–52 switches between 2772 (travel) and
    // 2773 (reset) on the same placement. Bind the bare source lever once
    // and select the callback from its live appearance after each use.
    if callback
        .key
        .strip_prefix(ROUTES.frontier)
        .is_some_and(|key| ROUTES.elevators.contains(&key))
    {
        return selector.position
            == Some(Position {
                x: pos.x,
                y: pos.y,
                floor: pos.floor,
            })
            && selector.ordinal == Some(u16::from(ordinal))
            && map
                .overlay
                .base()
                .tile(pos.x, pos.y, pos.floor)
                .and_then(|base| {
                    base.ids()
                        .iter()
                        .zip(base.depths())
                        .filter(|(_, depth)| **depth == 0)
                        .nth(usize::from(ordinal))
                        .map(|(id, _)| *id)
                })
                .is_some_and(|id| {
                    ROUTES.elevator_appearances.into_iter().any(|appearance| {
                        map.facts.quest_callback_native_object(key, id, appearance)
                    }) && map
                        .facts
                        .base_entry(pos, ordinal, id)
                        .is_some_and(|entry| selector.appearance == Some(entry.appearance_id))
                });
    }
    // The graves around the Isle of the Kings keep the action id of the holy water
    // quest. The spirit meter measures the same stones by its own selected tool, so
    // the two owners never compete for one USE.
    if callback.quest == ROUTES.spirithunters
        && selector.action.is_none()
        && let (Some(position), Some(expected), Some(appearance), Some(tool)) = (
            selector.position,
            selector.ordinal,
            selector.appearance,
            &callback.item_on_target,
        )
    {
        return tool.selected_instance
            && tile(position) == pos
            && expected == u16::from(ordinal)
            && !map.facts.base_hidden(key)
            && map
                .facts
                .quest_callback_matches(key, None, None, Some(appearance));
    }
    if selector.unique.is_none()
        && selector.action.is_none()
        && map.facts.quest_callback_source_bound(key)
    {
        // Only the exact immutable World/legacy claim pair can share this UID.
        // Position and current appearance are still checked below.
        let Ok(Some(unique)) = world_callbacks::legacy_world_source_unique(callback) else {
            return false;
        };
        if !map
            .facts
            .quest_callback_matches(key, Some(unique), None, selector.appearance)
        {
            return false;
        }
    }
    // A guildhall may hold a wagon that only carries its user away (Crystal ore_wagons.lua:34,
    // the Lost Cavern). Every other quest object stays off house tiles.
    if map.facts.house_tile(pos) {
        return selector.position
            == Some(Position {
                x: pos.x,
                y: pos.y,
                floor: pos.floor,
            })
            && selector.ordinal == Some(u16::from(ordinal))
            && selector.unique.is_none()
            && selector.action.is_none()
            && callback.only_carries_its_user()
            && selector.appearance.is_some_and(|appearance| {
                map.overlay
                    .base()
                    .tile(pos.x, pos.y, pos.floor)
                    .and_then(|base| {
                        base.ids()
                            .iter()
                            .zip(base.depths())
                            .filter(|(_, depth)| **depth == 0)
                            .nth(usize::from(ordinal))
                    })
                    .is_some_and(|(id, _)| {
                        map.facts.quest_callback_bare_object(key, *id, appearance)
                    })
            });
    }
    if selector.ordinal.is_some()
        && selector.unique.is_none()
        && selector.action.is_none()
        && let Some(appearance) = selector.appearance
        && !map
            .overlay
            .base()
            .tile(pos.x, pos.y, pos.floor)
            .and_then(|base| {
                base.ids()
                    .iter()
                    .zip(base.depths())
                    .filter(|(_, depth)| **depth == 0)
                    .nth(usize::from(ordinal))
                    .map(|(id, _)| *id)
            })
            .is_some_and(|id| map.facts.quest_callback_native_object(key, id, appearance))
    {
        // An authored ordinal alias describes a bare native object. Retained
        // UID/AID bindings keep their existing source owner, including chests.
        return false;
    }
    if callback.effects.reward_draw.is_some() && selector.position.is_none() {
        return selector.appearance.is_some_and(|appearance| {
            map.overlay
                .base()
                .tile(pos.x, pos.y, pos.floor)
                .and_then(|base| {
                    base.ids()
                        .iter()
                        .zip(base.depths())
                        .filter(|(_, depth)| **depth == 0)
                        .nth(usize::from(ordinal))
                })
                .is_some_and(|(id, _)| map.facts.quest_callback_native_object(key, *id, appearance))
        });
    }
    // A position-registered USE acts on the resolved object the player clicked;
    // its native placement may be above ground. STEP still selects the floor.
    selector.matches_position(Position {
        x: pos.x,
        y: pos.y,
        floor: pos.floor,
    }) && selector
        .ordinal
        .is_none_or(|expected| expected == u16::from(ordinal))
        && (selector.position.is_none()
            || selector.unique.is_some()
            || selector.action.is_some()
            || selector.appearance.is_some()
            || callback.trigger == Trigger::Use
            || ordinal == 0)
        && (map
            .facts
            .quest_callback_matches(key, selector.unique, selector.action, None)
            || (selector.action.is_some()
                && selector.appearance.is_some_and(|appearance| {
                    matches_legacy_chest_uid(map, callback, key, appearance)
                })))
        && (map
            .facts
            .quest_callback_matches(key, None, None, selector.appearance)
            || ((selector.position.is_some()
                || callback.effects.place_item.is_some()
                || callback.key == oteryn_gameplay_quests::quest::rotten_blood::SACRIFICE
                || oteryn_gameplay_quests::quest::rotten_blood::flames::by_key(&callback.key)
                    .is_some())
                && selector.appearance.is_some_and(|appearance| {
                    // The Crystal plate callback is registered by item appearance. Plain
                    // placements are omitted from the sparse attribute index. Resolve
                    // their palette through the selected base stack, never a client item id.
                    map.overlay
                        .base()
                        .tile(pos.x, pos.y, pos.floor)
                        .and_then(|tile| {
                            tile.ids()
                                .iter()
                                .zip(tile.depths())
                                .filter(|(_, depth)| **depth == 0)
                                .nth(usize::from(ordinal))
                        })
                        .is_some_and(|(id, _)| {
                            map.facts.quest_callback_base_appearance(pos, ordinal, *id)
                                == Some(appearance)
                                || map
                                    .facts
                                    .base_entry(pos, ordinal, *id)
                                    .is_some_and(|facts| {
                                        facts.appearance_id == appearance
                                            || (callback.reversible
                                                && callback.lever.is_some_and(|pair| {
                                                    pair.contains(&appearance)
                                                        && pair.contains(&facts.appearance_id)
                                                }))
                                    })
                        })
                })))
}

pub type FencedSceneReservation =
    std::sync::Arc<std::sync::Mutex<Option<crate::map::facts::PreparedSceneClose>>>;

impl PendingCallbacks {
    pub fn timira_shared_charge_active(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        now: u64,
    ) -> Option<bool> {
        timira_bonus::shared_charge_active(&self.timira_bonus, runtime, (actor, session), now)
    }
}

#[derive(Clone)]
pub struct Pending {
    pub actor: ExactActorRef,
    pub session: GameSessionId,
    pub expected: MovementPositionSnapshot,
    pub callback: String,
    pub key: u64,
    pub revision: u64,
    pub cause: QuestCause,
    pub origin: Option<MovementPositionSnapshot>,
    pub context: Option<QuestWorldContext>,
    pub paid_arrivals: Vec<PaidArrival>,
    pub flame: Option<crate::durability::quest_state::rotten_flame::RottenFlameUse>,
    pub gate_admitted: bool,
    pub ingress_settled: bool,
    pub nest_spawn: Option<&'static str>,
    pub participants: Vec<GameSessionId>,
    pub projection_target: Option<u64>,
    pub ground_actors: Option<definition_target::PendingGroundActors>,
    pub flame_effect_sent: bool,
    /// The exact carried tool bound into the durable World context, if any.
    pub selected_tool: Option<([u8; 16], Vec<u8>)>,
    pub fenced_scene: Option<FencedSceneReservation>,
}

#[derive(Default)]
pub struct PendingCallbacks {
    pub source_boss: std::sync::Mutex<Option<court_warlock::PendingSourceBoss>>,
    pub boreth_deaths: std::sync::Mutex<
        oteryn_gameplay_encounters::bosses::boreth::native_death::BorethDeathLedger,
    >,
    pub elemental: std::sync::Mutex<std::collections::HashMap<[u8; 16], ExactActorRef>>,
    pub personal: personal_encounter::Cohorts,
    pub temporary: std::sync::Mutex<Vec<creature_effects::TemporaryActor>>,
    pub mummy: std::sync::Mutex<std::collections::HashMap<GameSessionId, mummy::Pending>>,
    pub scene_item_receipts: scene_items::SceneItemReceipts,
    #[cfg(any(test, feature = "test-support"))]
    pub nest_draw: std::sync::atomic::AtomicU8,
    #[cfg(any(test, feature = "test-support"))]
    pub mound_draw: std::sync::atomic::AtomicU8,
    #[cfg(any(test, feature = "test-support"))]
    pub delay_scene_commit_ack: std::sync::atomic::AtomicBool,
    #[cfg(any(test, feature = "test-support"))]
    pub fixture_outcome_roll: std::sync::atomic::AtomicU8,
    #[cfg(any(test, feature = "test-support"))]
    pub lose_coffin_delivery_ack: std::sync::atomic::AtomicBool,
    #[cfg(any(test, feature = "test-support"))]
    pub lose_source_boss_commit_ack: std::sync::atomic::AtomicBool,
    #[cfg(any(test, feature = "test-support"))]
    pub interrupt_source_boss_before_projection: std::sync::atomic::AtomicBool,
    pub endurance: std::sync::Mutex<endurance::Trials>,
    pub target_lanes: std::sync::Mutex<target_range::Lanes>,
    pub fuses: std::sync::Mutex<fuses::Fuses>,
    pub scripts: std::sync::Mutex<scripts::Scripts>,
    pub harm_wards_due_us: std::sync::atomic::AtomicU64,
    pub fireworks: std::sync::Mutex<fireworks::Fireworks>,
    pub shared_trials: std::sync::Mutex<timed_encounter::shared_trial::Registry>,
    pub gong: std::sync::Mutex<make_believe::GongPulses>,
    pub source_boss_parties: std::sync::Arc<court_warlock::PublishingParties>,
    pub timed: std::sync::Mutex<scheduler::QuestScheduler<timed_encounter::TimedEncounter>>,
    pub encounters: std::sync::Mutex<encounter::EncounterVisits>,
    pub phosphorus_selections: std::sync::Mutex<
        std::collections::HashMap<
            CommandRef,
            crate::durability::quest_world_callback::phosphorus_world::PhosphorusSelection,
        >,
    >,
    pub timira_bonus: std::sync::Mutex<Option<timira_bonus::Attempt>>,
    pub cancelled_creature_uses: std::sync::Mutex<Vec<ExactActorRef>>,
    pub ground_use_cleanup: std::sync::Mutex<Vec<definition_target::GroundUseTurn>>,
    pub ground_uses: std::sync::Mutex<
        std::collections::HashMap<GameSessionId, definition_target::PendingGroundUse>,
    >,
    #[cfg(any(test, feature = "test-support"))]
    pub interrupt_ground_use_after_commit: std::sync::atomic::AtomicBool,
    pub records: std::sync::Mutex<std::collections::HashMap<GameSessionId, Pending>>,
    pub closing: std::sync::Mutex<std::collections::HashSet<GameSessionId>>,
    pub carrot_refusal:
        std::sync::Mutex<Option<(ExactActorRef, GameSessionId, MovementPositionSnapshot)>>,
    pub soul_rewards:
        std::sync::Mutex<std::collections::HashMap<GameSessionId, soul_war_reward::Pending>>,
    #[cfg(any(test, feature = "test-support"))]
    pub fixture: OnceLock<Vec<Callback>>,
    #[cfg(any(test, feature = "test-support"))]
    pub reward_claims_fixture: OnceLock<Vec<String>>,
    #[cfg(any(test, feature = "test-support"))]
    pub interrupt_after_commit: std::sync::atomic::AtomicBool,
    #[cfg(any(test, feature = "test-support"))]
    pub phase_read_unavailable: std::sync::atomic::AtomicBool,
    #[cfg(any(test, feature = "test-support"))]
    pub step_fence_read_unavailable: std::sync::atomic::AtomicBool,
    #[cfg(any(test, feature = "test-support"))]
    pub before_commit:
        std::sync::Mutex<Option<std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>>>,
    #[cfg(any(test, feature = "test-support"))]
    pub observed_corpse_expiry: std::sync::Mutex<Option<CorpseExpiryProbe>>,
    #[cfg(any(test, feature = "test-support"))]
    pub shared_switch_occurred_test: std::sync::Mutex<Option<i64>>,
    #[cfg(any(test, feature = "test-support"))]
    pub use_fence_read_busy: std::sync::atomic::AtomicBool,
}

#[cfg(any(test, feature = "test-support"))]
pub struct CorpseExpiryProbe {
    pub observed: tokio::sync::oneshot::Sender<tokio::time::Instant>,
    pub resume: tokio::sync::oneshot::Receiver<()>,
}

pub struct PaidCallbackClose<'a> {
    pub callbacks: &'a PendingCallbacks,
    pub session: GameSessionId,
}

impl Drop for PaidCallbackClose<'_> {
    fn drop(&mut self) {
        if let Ok(mut closing) = self.callbacks.closing.lock() {
            closing.remove(&self.session);
        }
    }
}

impl PendingCallbacks {
    pub fn next_gong_due_us(&self) -> Option<u64> {
        self.gong.lock().ok()?.next_due_us()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn discard_session_projection(&self, session: GameSessionId) -> bool {
        self.records
            .lock()
            .is_ok_and(|mut records| records.remove(&session).is_some())
    }

    pub fn begin_paid_callback_close(
        &self,
        session: GameSessionId,
    ) -> Option<PaidCallbackClose<'_>> {
        if !self.closing.lock().ok()?.insert(session) {
            return None;
        }
        Some(PaidCallbackClose {
            callbacks: self,
            session,
        })
    }

    pub fn closing(&self, session: GameSessionId) -> bool {
        self.closing
            .lock()
            .map_or(true, |closing| closing.contains(&session))
    }

    pub fn forget(&self, session: GameSessionId) {
        if let Ok(mut records) = self.records.lock() {
            records.remove(&session);
        }
        if let Ok(mut selections) = self.phosphorus_selections.lock() {
            selections.retain(|command, _| command.game_session_id() != session);
        }
    }

    pub fn complete_native_quest(
        &self,
        runtime: &mut ChannelRuntimeV1,
        receipt: &crate::durability::quest_state::CommittedQuestTransition,
        session: GameSessionId,
        observed_revision: u64,
    ) -> Result<(), UseDisposition> {
        if !receipt.completes {
            return Ok(());
        }
        if !matches!(receipt.cause, QuestCause::CreatureDeath(_))
            || observed_revision > receipt.original_character_revision.get()
        {
            return Err(UseDisposition::Rejected);
        }
        self.personal
            .complete(
                runtime,
                receipt.character_id.as_bytes(),
                session,
                &receipt.quest_key,
                observed_revision,
            )
            .map(|_| ())
    }
}

impl PendingCallbacks {
    pub fn next_encounter_due_us(&self) -> Option<u64> {
        let timed = self.timed.lock().ok().and_then(|timed| timed.next_due_us());
        let (returns, recovery) = self
            .encounters
            .lock()
            .ok()
            .map(|visits| (visits.next_due_us(), visits.next_recovery_due_us()))
            .unwrap_or_default();
        let trials = self
            .shared_trials
            .lock()
            .ok()
            .and_then(|trials| trials.next_due());
        timed
            .into_iter()
            .chain(returns)
            .chain(recovery)
            .chain(trials)
            .chain(
                self.temporary
                    .lock()
                    .ok()?
                    .iter()
                    .map(|entry| entry.expires_at),
            )
            .min()
    }
}

impl PendingCallbacks {
    pub(super) fn forget_ground_use(&self, session: GameSessionId) {
        if let Ok(mut uses) = self.ground_uses.lock() {
            uses.remove(&session);
        }
    }

    pub fn finish_cancelled_ground_uses(&self, runtime: &mut ChannelRuntimeV1) {
        for actor in self
            .cancelled_creature_uses
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .drain(..)
        {
            if runtime.binding().runtime_scope() == actor.runtime_scope()
                && runtime.binding().scope_generation() == actor.scope_generation()
            {
                runtime.retire_owner_cycle();
            }
        }
        if let Ok(mut pending) = self.ground_use_cleanup.lock() {
            for turn in pending.drain(..) {
                turn.release(runtime);
            }
        }
    }
}

pub fn world_requirements_match(map: &BundleMap, callback: &Callback) -> bool {
    callback.world_requirements.iter().all(|requirement| {
        // Closed Ground-only slots have no static anchor; the refreshed Ground
        // owner and fenced SQL read-set prove their portable roots separately.
        if requirement.appearance == 0 {
            let position = tile(requirement.position);
            return (requirement.ground_stack.is_some()
                || (requirement.ground.is_some() && callback.has_personal_state()))
                && !map.facts.house_tile(position)
                && map
                    .overlay
                    .base()
                    .tile(position.x, position.y, position.floor)
                    .is_some();
        }
        let position = tile(requirement.position);
        !map.facts.house_tile(position)
            && map
                .overlay
                .base()
                .tile(position.x, position.y, position.floor)
                .is_some_and(|base| {
                    base.ids()
                        .iter()
                        .zip(base.depths())
                        .filter(|(_, depth)| **depth == 0)
                        .enumerate()
                        .any(|(ordinal, (id, _))| {
                            let Ok(ordinal) = u8::try_from(ordinal) else {
                                return false;
                            };
                            let Some(key) = placement_key(position, ordinal) else {
                                return false;
                            };
                            if requirement.hidden {
                                return map.facts.base_hidden(key)
                                    && map
                                        .facts
                                        .quest_callback_base_appearance(position, ordinal, *id)
                                        == Some(requirement.appearance);
                            }
                            !map.facts.base_hidden(key)
                                && map.facts.base_entry(position, ordinal, *id).is_some_and(
                                    |entry| {
                                        !entry.pickupable
                                            && entry.appearance_id == requirement.appearance
                                    },
                                )
                        })
                })
    })
}

pub type CallbackGuards<'a> = (
    tokio::sync::MutexGuard<'a, ChannelRuntimeV1>,
    tokio::sync::MutexGuard<'a, ChannelSpellStates>,
);

impl AdmissionOwners<'_, '_, '_> {
    pub async fn quest_turn_with<'a, T>(
        &'a self,
        other: &'a tokio::sync::Mutex<T>,
    ) -> (
        tokio::sync::MutexGuard<'a, ChannelRuntimeV1>,
        tokio::sync::MutexGuard<'a, T>,
    ) {
        loop {
            let runtime = self.runtime.lock().await;
            if let Ok(state) = other.try_lock() {
                return (runtime, state);
            }
            drop(runtime);
            let state = other.lock().await;
            if let Ok(runtime) = self.runtime.try_lock() {
                return (runtime, state);
            }
        }
    }

    pub async fn lock_callback_guards(&self) -> CallbackGuards<'_> {
        self.quest_turn_with(&self.states.spell_states).await
    }
}
