//! Source selection and native placement matching for quest callbacks.
#[cfg(test)]
use crate::content;
use crate::{durability, foundation, map};
use durability::quest_world_callback::may_debit;
use foundation::{CommandId, CommandRef, ExactActorRef, GameSessionId, MovementLocalPosition};
use map::{
    boot::BundleMap,
    overlay::TilePos,
    view::{EntryFacts, MapFacts, placement_key},
};
use oteryn_gameplay_quests::quest::world_callbacks::{self, Callback, Position, Trigger};
use std::sync::OnceLock;

pub fn changes_carried_items(callback: &Callback) -> bool {
    may_debit(callback)
        || callback.item_reward().is_some()
        || callback
            .monk_reward
            .as_ref()
            .is_some_and(|reward| reward.item_source_id.is_some())
}

pub fn callbacks() -> &'static [Callback] {
    static DATA: OnceLock<Vec<Callback>> = OnceLock::new();
    DATA.get_or_init(|| world_callbacks::load().unwrap_or_default())
}
// A shared native station may author disjoint stages. The session copy selects
// a candidate only; the durable Quest owner rechecks every gate before effects.
const EROTH_AUTHORED_MIRROR: &str = "oteryn:quest-callback/to-blind-the-enemy/mirror";
const EROTH_LEGACY_MIRROR: &str = "oteryn:quest-callback/elvenbane-mirror-crystal";
const WOLF_TENT: &str = "oteryn:quest-callback/authored-threatened-dreams/wolf-tent";
const POACHER_DISCOVERY: [&str; 3] = [
    "oteryn:quest-callback/threatened-dreams-poacher-discovery-32949",
    "oteryn:quest-callback/threatened-dreams-poacher-discovery-32950",
    "oteryn:quest-callback/threatened-dreams-poacher-discovery-32951",
];

pub const ORCHID: &str = "oteryn:quest-callback/engenc/asura/orchid/entry";

pub fn unique_eligible<'a>(
    candidates: impl IntoIterator<Item = &'a Callback>,
    tracks: &std::collections::BTreeMap<String, i64>,
    actor_at: Option<MovementLocalPosition>,
) -> Option<&'a Callback> {
    unique_eligible_at(candidates, tracks, actor_at, None)
}

pub fn unique_eligible_at<'a>(
    candidates: impl IntoIterator<Item = &'a Callback>,
    tracks: &std::collections::BTreeMap<String, i64>,
    actor_at: Option<MovementLocalPosition>,
    database_now: Option<i64>,
) -> Option<&'a Callback> {
    let mut candidates = candidates.into_iter().peekable();
    let first = candidates.next()?;
    let second = candidates.next();
    let passes_storage = |callback: &&Callback| {
        callback.storage.iter().all(|storage| {
            (storage.minimum..=storage.maximum)
                .contains(&tracks.get(&storage.track).copied().unwrap_or(-1))
        })
    };
    if let Some(second) = second
        && candidates.peek().is_none()
        && let Some((authored, supplemental)) = ape_city_route_pair(first, second)
    {
        // The saved route owns the placement even when its use gate is closed.
        // Falling through then could grant the other route's reward or bypass its switches.
        let stage = tracks
            .get("oteryn:quest-progress/chosen/ape-city/stage")
            .copied()
            .unwrap_or_default();
        let selected = if stage > 0 { authored } else { supplemental };
        return passes_storage(&selected).then_some(selected);
    }
    let mut eligible = std::iter::once(first)
        .chain(second)
        .chain(candidates)
        .filter(passes_storage);
    let selected = eligible.next()?;
    let Some(alternative) = eligible.next() else {
        return Some(selected);
    };
    if eligible.next().is_some() {
        return None;
    }
    // The native inscription supplies the milestone when both scroll routes qualify.
    for (native, tales) in [(selected, alternative), (alternative, selected)] {
        if let Some(animal @ ("hyena" | "lizard" | "scorpion" | "snake")) = native
            .key
            .strip_prefix("oteryn:quest-callback/authored-lions-rock-inscription-")
            && tales
                .key
                .strip_prefix("oteryn:quest-callback/tibia-tales/lion-sign-")
                == Some(animal)
        {
            return Some(native);
        }
    }
    // The fire door and Orchid share a placement. Only the Orchid staging
    // tile can start that encounter; the chamber side still opens the door.
    const FIRE_DOOR: &str = "oteryn:quest-callback/engenc/asura/s3/door";
    let (door, orchid) = match (selected.key.as_str(), alternative.key.as_str()) {
        (FIRE_DOOR, ORCHID) => (selected, alternative),
        (ORCHID, FIRE_DOOR) => (alternative, selected),
        // The authored skull sacrifice adds its story proof once eligible.
        (
            "oteryn:quest-callback/paradox-skulls",
            "oteryn:quest-callback/paradox-tower/native-skulls",
        )
        | (EROTH_LEGACY_MIRROR, EROTH_AUTHORED_MIRROR) => return Some(alternative),
        (
            "oteryn:quest-callback/paradox-tower/native-skulls",
            "oteryn:quest-callback/paradox-skulls",
        )
        | (EROTH_AUTHORED_MIRROR, EROTH_LEGACY_MIRROR) => return Some(selected),
        (WOLF_TENT, legacy) if POACHER_DISCOVERY.contains(&legacy) => return Some(selected),
        (legacy, WOLF_TENT) if POACHER_DISCOVERY.contains(&legacy) => return Some(alternative),
        _ => return None,
    };
    let at_staging = orchid.effects.encounter.as_ref().is_some_and(|encounter| {
        encounter
            .players
            .iter()
            .any(|member| actor_at == Some(local(member.from)))
    });
    if at_staging
        && let Some(now) = database_now
        && orchid.operations().all(|operation| {
            use oteryn_gameplay_quests::quest::reward_callbacks::StateCondition;
            match operation.from {
                StateCondition::ElapsedAtLeast { seconds } => tracks
                    .get(&operation.track)
                    .is_some_and(|last| now.saturating_sub(*last) >= i64::from(seconds)),
                _ => true,
            }
        })
    {
        Some(orchid)
    } else {
        Some(door)
    }
}

fn ape_city_route_pair<'a>(
    first: &'a Callback,
    second: &'a Callback,
) -> Option<(&'a Callback, &'a Callback)> {
    const AUTHORED: &str = "oteryn:quest-callback/authored-ape-city-";
    const SUPPLEMENTAL: &str = "oteryn:quest-callback/ape-city-";
    let (authored, supplemental) = if first.key.starts_with(AUTHORED) {
        (first, second)
    } else {
        (second, first)
    };
    let authored_source = authored.key.strip_prefix(AUTHORED)?;
    let supplemental_source = supplemental.key.strip_prefix(SUPPLEMENTAL)?;
    let counterpart = match authored_source {
        "deepest-catacombs" => "catacombs-amphora-gate",
        "gate" => "wall-1040",
        "exit-gate" => "wall-1041",
        "holy-hair" | "lever-1" | "lever-2" | "lever-3" | "lever-4" | "lever-5" | "lever-6" => {
            authored_source
        }
        _ => return None,
    };
    (supplemental_source == counterpart).then_some((authored, supplemental))
}

// Retain published keys for receipt reconciliation. Fresh USE has one owner
// for each of these chests when both source programmes are loaded.
pub fn superseded_chest(callback: &Callback, callbacks: &[Callback]) -> bool {
    let owner = match callback.key.as_str() {
        "oteryn:quest-callback/outlaw-camp-treasure" => {
            "oteryn:quest-callback/authored-outlaw-camp-s3-treasure"
        }
        "oteryn:quest-callback/paradox-tower/talons" => "oteryn:quest-callback/paradox-claim-talon",
        _ => return false,
    };
    callbacks.iter().any(|candidate| candidate.key == owner)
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
        entry.source == EntrySource::Added(id) && entry.facts.appearance_id == 12189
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
    if callback.selector.position.map(tile) != Some(pos)
        || callback.selector.appearance != Some(appearance)
        || callback.selector.unique.is_some()
        || callback.selector.action.is_some()
        || !(oteryn_gameplay_quests::quest::shared_world_progress::callbacks()
            .iter()
            .any(|expected| expected == callback)
            || oteryn_gameplay_quests::quest::fire_feathered_native::callbacks()
                .iter()
                .any(|expected| expected == callback)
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

pub fn callback_source_entry(
    map: &BundleMap,
    callback: &Callback,
    key: u64,
) -> Option<(TilePos, EntryFacts)> {
    if callback.effects.loot_merchant
        || oteryn_gameplay_items::event_planting::world_change_item_source(key).is_some()
    {
        return shared_added_source(map, callback, key);
    }
    let (pos, ordinal) = crate::map::view::placement_of(key)?;
    let base = map.overlay.base().tile(pos.x, pos.y, pos.floor)?;
    let (id, _) = base
        .ids()
        .iter()
        .zip(base.depths())
        .filter(|(_, depth)| **depth == 0)
        .nth(usize::from(ordinal))?;
    Some((pos, map.facts.base_entry(pos, ordinal, *id)?))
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

pub fn matches(map: &BundleMap, callback: &Callback, key: u64) -> bool {
    if callback.effects.loot_merchant
        || oteryn_gameplay_items::event_planting::world_change_item_source(key).is_some()
    {
        return shared_added_source(map, callback, key).is_some();
    }
    let Some((pos, ordinal)) = crate::map::view::placement_of(key) else {
        return false;
    };
    // Crystal actions_trap.lua bounds the encounter and its cleanup to this clearing.
    if callback.effects.place_item == Some(12187)
        && (ordinal != 0
            || pos.floor != -7
            || !(32651..=32668).contains(&pos.x)
            || !(32178..=32190).contains(&pos.y))
    {
        return false;
    }
    // Definition selectors are admitted through live Ground handles.
    if callback.selector.target_definition.is_some() {
        return false;
    }
    if matches!(
        callback.key.as_str(),
        oteryn_gameplay_quests::quest::barbarian_mead::AWAKE_BEAR
            | "oteryn:quest-callback/barbarian-test/stun-bear"
            | "oteryn:quest-callback/barbarian-test/hug-bear"
    ) {
        // Bear actions are selected by the live form at the same source cell.
        // The original palette identity stays awake even during a stun.
        return ordinal == 2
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
    let source_ordinal = match callback.key.as_str() {
        "oteryn:quest-callback/grimvale-full-moon-entry"
        | "oteryn:quest-callback/mages-tower-entry" => Some(1),
        "oteryn:quest-callback/mages-tower-exit" => Some(2),
        _ => None,
    };
    if source_ordinal.is_some_and(|source| source != ordinal) {
        return false;
    }
    if let Some(binding) = &callback.selector.native {
        // Eroth's authored route shares the donor crystal's retained AID with
        // the legacy route. Require the exact source action and native placement.
        let eroth_crystal = callback.key == EROTH_AUTHORED_MIRROR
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
                    eroth_crystal
                        || map
                            .facts
                            .quest_callback_native_object(key, id, binding.appearance)
                        || matches_legacy_chest_uid(map, callback, key, binding.appearance)
                });
        // Counterpart adapters retain a separately authoritative legacy route.
        // Native-only selectors must never become an unconstrained fallback.
        if matched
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
        .strip_prefix("oteryn:quest-callback/authored-new-frontier/")
        .is_some_and(|key| {
            matches!(
                key,
                "mine-lift"
                    | "mine-lift-reset"
                    | "mine-return"
                    | "mine-return-reset"
                    | "route-to-zao"
                    | "route-to-zao-reset"
                    | "route-to-farmine"
                    | "route-to-farmine-reset"
            )
        })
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
                    [2772, 2773].into_iter().any(|appearance| {
                        map.facts.quest_callback_native_object(key, id, appearance)
                    }) && map
                        .facts
                        .base_entry(pos, ordinal, id)
                        .is_some_and(|entry| selector.appearance == Some(entry.appearance_id))
                });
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

pub fn step_command(
    actor: ExactActorRef,
    session: GameSessionId,
    revision: u64,
    epoch: u64,
) -> Option<CommandRef> {
    use sha2::{Digest, Sha256};
    let digest = Sha256::new()
        .chain_update(b"oteryn:quest-world-step:v1")
        .chain_update(actor.placement_identity())
        .chain_update(epoch.to_be_bytes())
        .chain_update(revision.to_be_bytes())
        .finalize();
    let mut id = [0; 8];
    id.copy_from_slice(&digest[..8]);
    // The full actor, movement revision and epoch also enter the durable binding:
    // a compact-id collision refuses, rather than replaying another step's reward.
    CommandId::new(u64::from_be_bytes(id).max(1))
        .ok()
        .map(|id| CommandRef::new(session, id))
}

/// A conditional source callback owns the route only when its full native binding
/// matches and callback selection at this tile is unambiguous. Ordinary step proofs
/// still enforce entry collision, doors, pacing, occupancy and protection-zone rules.
pub struct CallbackPortals<'a> {
    pub inner: &'a dyn crate::map::floor::CellBlocker,
    pub map: Option<&'a BundleMap>,
    pub callbacks: &'a [Callback],
}
impl crate::map::floor::CellBlocker for CallbackPortals<'_> {
    fn blocks(&self, cell: crate::content::LogicalCell) -> bool {
        self.inner.blocks(cell)
    }
    fn owns_native_transition(&self, cell: crate::content::LogicalCell) -> bool {
        let Some(map) = self.map else {
            return false;
        };
        let Some(at) = native(MovementLocalPosition {
            x: cell.x,
            y: cell.y,
            floor: match i16::try_from(cell.z) {
                Ok(z) => z,
                Err(_) => return false,
            },
        }) else {
            return false;
        };
        let guarded = |c: &Callback| {
            c.trigger == Trigger::StepIn
                && c.actor_kind == world_callbacks::ActorKind::Player
                && c.teleport.is_some()
                && c.return_on_failure
                && (c.has_state() || !c.world_requirements.is_empty())
                && c.selector
                    .native
                    .as_ref()
                    .is_some_and(|source| tile(source.position) == at)
        };
        if !self.callbacks.iter().any(|c| {
            guarded(c)
                || oteryn_gameplay_quests::quest::carried_step::native_binding(&c.key)
                    .is_some_and(|b| tile(b.position) == at)
        }) {
            return false;
        }
        let Some(base) = map.overlay.base().tile(at.x, at.y, at.floor) else {
            return false;
        };
        let mut selected = None;
        for (ordinal, (&id, _)) in base
            .ids()
            .iter()
            .zip(base.depths())
            .filter(|(_, depth)| **depth == 0)
            .enumerate()
        {
            let Ok(ordinal) = u8::try_from(ordinal) else {
                return false;
            };
            let Some(key) = placement_key(at, ordinal) else {
                return false;
            };
            if map.facts.base_hidden(key) {
                continue;
            }
            for callback in self.callbacks.iter().filter(|c| {
                c.actor_kind == world_callbacks::ActorKind::Player
                    && c.trigger == Trigger::StepIn
                    && matches(map, c, key)
            }) {
                if selected.replace((callback, key, ordinal, id)).is_some() {
                    return false;
                }
            }
        }
        selected.is_some_and(|(c, key, ordinal, id)| {
            (guarded(c)
                && c.selector.native.as_ref().is_some_and(|source| {
                    source.ordinal == ordinal
                        && map
                            .facts
                            .quest_callback_native_object(key, id, source.appearance)
                }))
                || oteryn_gameplay_quests::quest::carried_step::native_binding(&c.key).is_some_and(
                    |b| {
                        map.facts.quest_callback_native_teleport(
                            key,
                            b.appearance,
                            tile(b.raw_destination),
                        )
                    },
                )
        })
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

pub fn room_contains(
    encounter: &oteryn_gameplay_quests::quest::world_callbacks::Encounter,
    at: MovementLocalPosition,
) -> bool {
    bounds_contain(encounter.room_min, encounter.room_max, at)
}

pub fn bounds_contain(
    min: oteryn_gameplay_quests::quest::world_callbacks::Position,
    max: oteryn_gameplay_quests::quest::world_callbacks::Position,
    at: MovementLocalPosition,
) -> bool {
    at.floor == -i16::from(min.floor)
        && (i32::from(min.x)..=i32::from(max.x)).contains(&at.x)
        && (i32::from(min.y)..=i32::from(max.y)).contains(&at.y)
}

#[cfg(test)]
mod native_selector_tests {
    use super::*;

    #[test]
    fn trade_guard_covers_every_callback_that_can_debit_an_item() -> Result<(), String> {
        for callback in world_callbacks::load()? {
            if may_debit(&callback) {
                assert!(changes_carried_items(&callback), "{}", callback.key);
            }
        }
        Ok(())
    }

    #[test]
    fn orchid_cooldown_leaves_the_staging_door_usable() -> Result<(), String> {
        let loaded = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("asura")
            .map_err(|error| format!("{error:?}"))?;
        let callbacks = world_callbacks::load_for(loaded.catalogue())?;
        let find = |suffix: &str| {
            let key = format!("oteryn:quest-callback/engenc/asura/{suffix}");
            callbacks
                .iter()
                .find(|callback| callback.key == key)
                .ok_or(key)
        };
        let door = find("s3/door")?;
        let orchid = find("orchid/entry")?;
        let encounter = orchid.effects.encounter.as_ref().ok_or("encounter")?;
        let staging = Some(local(encounter.players.first().ok_or("staging tile")?.from));
        let mut tracks: std::collections::BTreeMap<_, _> = door
            .storage
            .iter()
            .chain(&orchid.storage)
            .map(|gate| (gate.track.clone(), gate.minimum))
            .collect();
        let clock = &orchid.operations().next().ok_or("Orchid cooldown")?.track;
        let now = 1_800_000_000;
        for (last_kill, expected) in [
            (now, door),
            (now - 71_999, door),
            (now - 72_000, orchid),
            (0, orchid),
        ] {
            tracks.insert(clock.clone(), last_kill);
            for pair in [[door, orchid], [orchid, door]] {
                assert_eq!(
                    unique_eligible_at(pair, &tracks, staging, Some(now)),
                    Some(expected)
                );
            }
        }
        Ok(())
    }

    #[test]
    fn unread_lion_sign_selects_one_milestone_in_either_order() -> Result<(), String> {
        let callbacks = world_callbacks::load()?;
        for animal in ["snake", "lizard", "scorpion", "hyena"] {
            let find = |prefix| {
                let key = format!("oteryn:quest-callback/{prefix}{animal}");
                callbacks.iter().find(|row| row.key == key).ok_or(key)
            };
            let native = find("authored-lions-rock-inscription-")?;
            let tales = find("tibia-tales/lion-sign-")?;
            let mut tracks = std::collections::BTreeMap::from([
                (native.storage[0].track.clone(), 0),
                (native.storage[1].track.clone(), 5),
            ]);
            for order in [[native, tales], [tales, native]] {
                assert_eq!(
                    unique_eligible(order, &tracks, None).map(|c| &c.key),
                    Some(&native.key)
                );
            }
            tracks.insert(native.storage[0].track.clone(), 1);
            assert!(unique_eligible([native, tales], &tracks, None).is_none());
        }
        Ok(())
    }

    #[test]
    fn native_selector_mismatch_never_falls_back_to_empty_legacy_selector()
    -> Result<(), Box<dyn std::error::Error>> {
        use crate::map::boot::BundleCollisionIndexExt;
        let world = crate::map::boot::tests::door_world()?;
        let mut world_bytes = [1; 16];
        world_bytes[6] = 0x70;
        world_bytes[8] = 0x80;
        let world_id = crate::foundation::WorldId::decode(&world_bytes)?;
        let room = crate::content::qualify_native_entry_room(world_id)?;
        let cells = world.movement_cells(room.movement_cells())?;
        let crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle(index) =
            cells.index()
        else {
            return Err("bundle index".into());
        };
        let map = index.map();
        let position = crate::map::boot::tests::DOOR_AT;
        let key = crate::map::view::placement_key(position, 1).ok_or("source key")?;
        let base = map
            .overlay
            .base()
            .tile(position.x, position.y, position.floor)
            .ok_or("source tile")?;
        let id = *base
            .ids()
            .iter()
            .zip(base.depths())
            .filter(|(_, depth)| **depth == 0)
            .nth(1)
            .ok_or("source object")?
            .0;
        let appearance = map
            .facts
            .base_entry(position, 1, id)
            .ok_or("source appearance")?
            .appearance_id;
        let mut callback = world_callbacks::load()?
            .into_iter()
            .next()
            .ok_or("callback")?;
        callback.key = "oteryn:quest-callback/native-selector-regression".into();
        callback.selector.position = None;
        callback.selector.unique = None;
        callback.selector.action = None;
        callback.selector.appearance = None;
        callback.selector.native = Some(world_callbacks::NativeSelector {
            position: Position {
                x: position.x,
                y: position.y,
                floor: position.floor,
            },
            ordinal: 1,
            appearance,
        });
        assert!(
            matches(map, &callback, key),
            "real bare source binds exactly"
        );
        callback
            .selector
            .native
            .as_mut()
            .ok_or("selector")?
            .position
            .x += 1;
        assert!(
            !matches(map, &callback, key),
            "wrong native position must not use all-None legacy fallback"
        );
        callback.selector.appearance = Some(appearance);
        assert!(
            !matches(map, &callback, key),
            "appearance alone cannot authorize native mismatch fallback"
        );
        callback.selector.position = Some(Position {
            x: position.x,
            y: position.y,
            floor: position.floor,
        });
        assert!(
            matches(map, &callback, key),
            "retained exact legacy source position and door appearance remain valid"
        );
        callback.selector.position = None;
        callback.selector.appearance = None;

        callback
            .selector
            .native
            .as_mut()
            .ok_or("selector")?
            .position
            .x -= 1;
        callback
            .selector
            .native
            .as_mut()
            .ok_or("selector")?
            .appearance = appearance.checked_add(1).ok_or("appearance")?;
        assert!(
            !matches(map, &callback, key),
            "wrong native appearance must not use legacy fallback"
        );
        callback
            .selector
            .native
            .as_mut()
            .ok_or("selector")?
            .appearance = appearance;
        callback.selector.native.as_mut().ok_or("selector")?.ordinal = 0;
        assert!(
            !matches(map, &callback, key),
            "wrong native stack ordinal must not use legacy fallback"
        );
        Ok(())
    }
}
