use crate::{BundleMap, Callback, UseDisposition, map, placement_key, tile};
use map::{
    facts::QuestCallbackProjection,
    view::{EntryFacts, MapFacts},
};
use oteryn_gameplay_quests::quest::world_callbacks::{Facing, TargetTransform};

pub const DREAD_LORD_SCROLL: &str = "oteryn:quest-callback/dreamer-dread-lord-scroll";

pub fn facing(direction: Facing) -> crate::foundation::MovementFacing {
    use crate::foundation::MovementFacing as F;
    match direction {
        Facing::North => F::North,
        Facing::East => F::East,
        Facing::South => F::South,
        Facing::West => F::West,
    }
}

pub fn prepare_quest_projection(
    map: &BundleMap,
    callback: &Callback,
    close: bool,
    after: &mut EntryFacts,
    now: impl FnOnce() -> u64,
) -> Result<Option<QuestCallbackProjection>, UseDisposition> {
    if let Some(target) = &callback.effects.target_transform {
        return prepare_target_transform(map, target).map(Some);
    }
    if let Some(presence) = &callback.effects.item_presence {
        let pos = tile(presence.position);
        let facts = map
            .facts
            .movement_item_facts(presence.appearance)
            .ok_or(UseDisposition::Rejected)?;
        // Initially admit known walkable ladders; projections cannot mint portable value
        // or introduce collision without an owning collision catalogue.
        if map.facts.house_tile(pos)
            || facts.pickupable
            || !crate::map::floor::is_ladder_appearance(facts.appearance_id)
            || map.overlay.base().tile(pos.x, pos.y, pos.floor).is_none()
        {
            return Err(UseDisposition::Rejected);
        }
        return Ok(Some(QuestCallbackProjection::ItemPresence {
            position: pos,
            entry: facts,
        }));
    }
    if callback.effects.scene.is_some() {
        return crate::scene::prepare_quest_scene(map, callback, close);
    }
    if let Some(pair) = &callback.effects.portals {
        let facts = map
            .facts
            .movement_item_facts(pair.appearance)
            .ok_or(UseDisposition::Rejected)?;
        if facts.pickupable {
            return Err(UseDisposition::Rejected);
        }
        let endpoint = |index: usize| {
            let portal = &pair.portals[index];
            let at = tile(portal.position);
            let to = tile(portal.destination);
            if map.facts.house_tile(at)
                || map.facts.house_tile(to)
                || map.overlay.base().tile(at.x, at.y, at.floor).is_none()
                || map.overlay.base().tile(to.x, to.y, to.floor).is_none()
            {
                return Err(UseDisposition::Rejected);
            }
            Ok((at, to, facts))
        };
        let expires = pair
            .lifetime_us
            .map(|delay| now().checked_add(delay).ok_or(UseDisposition::Exhausted))
            .transpose()?;
        return Ok(Some(QuestCallbackProjection::Portals {
            endpoints: [endpoint(0)?, endpoint(1)?],
            expires,
        }));
    }
    if let Some(cycle) = &callback.effects.item_cycle {
        let pos = tile(cycle.position);
        if map.facts.house_tile(pos) {
            return Err(UseDisposition::Rejected);
        }
        let base = map
            .overlay
            .base()
            .tile(pos.x, pos.y, pos.floor)
            .ok_or(UseDisposition::Rejected)?;
        let mut candidates = base
            .ids()
            .iter()
            .zip(base.depths())
            .filter(|(_, d)| **d == 0)
            .enumerate()
            .filter_map(|(o, (id, _))| {
                let ordinal = u8::try_from(o).ok()?;
                let k = placement_key(pos, ordinal)?;
                let facts = map.facts.base_entry(pos, ordinal, *id)?;
                (facts.appearance_id == cycle.remove && !map.facts.base_hidden(k)).then_some(k)
            });
        let remove = candidates.next();
        if candidates.next().is_some() {
            return Err(UseDisposition::Rejected);
        }
        // Crystal's asymmetric branch never resurrects the removed 1270.
        // A subsequent use without it creates 1025 without toggling the lever.
        let create = if close || remove.is_none() {
            if !close {
                after.appearance_id = callback.lever.ok_or(UseDisposition::Rejected)?[0];
            }
            Some(
                map.facts
                    .movement_item_facts(cycle.create)
                    .ok_or(UseDisposition::Rejected)?,
            )
        } else {
            None
        };
        if create.is_some_and(|facts| facts.pickupable) {
            return Err(UseDisposition::Rejected);
        }
        return Ok(Some(QuestCallbackProjection::ItemCycle {
            position: pos,
            remove: if create.is_none() { remove } else { None },
            create,
        }));
    }
    Ok(None)
}

fn prepare_target_transform(
    map: &BundleMap,
    target: &TargetTransform,
) -> Result<QuestCallbackProjection, UseDisposition> {
    let at = tile(target.position);
    if map.facts.house_tile(at) {
        return Err(UseDisposition::Rejected);
    }
    let base = map
        .overlay
        .base()
        .tile(at.x, at.y, at.floor)
        .ok_or(UseDisposition::Rejected)?;
    let mut candidates = base
        .ids()
        .iter()
        .zip(base.depths())
        .filter(|(_, depth)| **depth == 0)
        .enumerate()
        .filter_map(|(ordinal, (id, _))| {
            let ordinal = u8::try_from(ordinal).ok()?;
            let key = placement_key(at, ordinal)?;
            let before = map.facts.base_entry(at, ordinal, *id)?;
            (!map.facts.base_hidden(key)
                && before.appearance_id == target.from
                && !before.pickupable)
                .then_some((key, before))
        });
    let (key, restore) = candidates.next().ok_or(UseDisposition::NothingToUse)?;
    if candidates.next().is_some() {
        return Err(UseDisposition::Rejected);
    }
    let expected = map.facts.object_revision(key);
    if !map.facts.quest_callback_capacity(key, expected, 0) {
        return Err(UseDisposition::Exhausted);
    }
    let after = map
        .facts
        .quest_callback_replacement(key, target.to)
        .filter(|facts| !facts.pickupable)
        .ok_or(UseDisposition::Rejected)?;
    Ok(QuestCallbackProjection::TimedTargetTransform {
        key,
        expected,
        after,
        restore,
        due: 0,
    })
}

pub fn hoard_message(item: &str) -> Option<String> {
    let treasure = match item {
        "oteryn:item.tibia.i3035" => "a platinum coins",
        "oteryn:item.tibia.i3029" => "some gems",
        "oteryn:item.tibia.i3089" => "a life ring",
        "oteryn:item.tibia.i3039" => "a red gem",
        "oteryn:item.tibia.i237" => "a mana potion",
        "oteryn:item.tibia.i236" => "a health potion",
        _ => return None,
    };
    Some(format!(
        "It is impossible to take along all of the treasures here. But you pick out {treasure}"
    ))
}
