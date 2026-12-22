//! Value-free monster plates derive occupancy from the current creature carrier.
use super::*;
use crate::map::facts::QuestCallbackProjection;
use crate::map::view::{EntryFacts, MapFacts};

pub(in crate::gameplay_transport) fn settle_monster_puzzles(
    runtime: &ChannelRuntimeV1,
    map: &BundleMap,
    registry: &[Callback],
) {
    // This runs on every encounter turn: read only the authored plates' own cells.
    let plates = || {
        registry
            .iter()
            .filter(|callback| callback.actor_kind == world_callbacks::ActorKind::Monster)
            .filter_map(|callback| Some((callback, callback.selector.position?)))
    };
    let cells = plates().map(|(_, at)| local(at)).collect::<Vec<_>>();
    if cells.is_empty() {
        return;
    }
    // Refuse a partial census. Reconciliation also closes plates after death/despawn.
    let Ok(occupied) = runtime.live_creature_cells_among(&cells) else {
        return;
    };
    for (callback, at) in plates() {
        let position = tile(at);
        let close = callback.trigger == Trigger::StepOut;
        if close == occupied.contains(&local(at))
            || (!close && !world_requirements_match(map, callback))
        {
            continue;
        }
        let Some((key, before)) = unique_monster_plate(map, callback, position) else {
            continue;
        };
        let Some(appearance) = callback.effects.transform else {
            continue;
        };
        if before.appearance_id == appearance {
            continue;
        }
        let Some(after) = map.facts.quest_callback_replacement(key, appearance) else {
            continue;
        };
        if after.pickupable {
            continue;
        }
        let projection = if let Some(presence) = &callback.effects.item_presence {
            let pos = tile(presence.position);
            let Some(entry) = map.facts.movement_item_facts(presence.appearance) else {
                continue;
            };
            if entry.pickupable
                || !crate::map::floor::is_ladder_appearance(entry.appearance_id)
                || map.facts.house_tile(pos)
                || map.overlay.base().tile(pos.x, pos.y, pos.floor).is_none()
            {
                continue;
            }
            Some(QuestCallbackProjection::ItemPresence {
                position: pos,
                entry,
            })
        } else {
            None
        };
        let revision = map.facts.object_revision(key);
        let _ = map.facts.apply_quest_callback(
            key,
            revision,
            after,
            &[],
            &[],
            close,
            projection.as_ref(),
        );
    }
}

fn unique_monster_plate(
    map: &BundleMap,
    callback: &Callback,
    position: TilePos,
) -> Option<(u64, EntryFacts)> {
    if map.facts.house_tile(position) {
        return None;
    }
    let base = map
        .overlay
        .base()
        .tile(position.x, position.y, position.floor)?;
    let mut sources = base
        .ids()
        .iter()
        .zip(base.depths())
        .filter(|(_, depth)| **depth == 0)
        .enumerate()
        .filter_map(|(ordinal, (id, _))| {
            let ordinal = u8::try_from(ordinal).ok()?;
            let key = placement_key(position, ordinal)?;
            if !matches(map, callback, key) {
                return None;
            }
            let entry = map.facts.base_entry(position, ordinal, *id)?;
            (!entry.pickupable).then_some((key, entry))
        });
    // A plate already in the requested form still counts toward source ambiguity.
    let source = sources.next()?;
    sources.next().is_none().then_some(source)
}

pub(in crate::gameplay_transport) fn settle_authored_monster_puzzles(
    runtime: &ChannelRuntimeV1,
    map: &BundleMap,
) {
    settle_monster_puzzles(runtime, map, callbacks());
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn attempt_weapon_destruction_spawn(
        &self,
        runtime: &mut ChannelRuntimeV1,
        map: &BundleMap,
        spawn: &world_callbacks::EncounterMonster,
    ) {
        use crate::content::{CollisionClass, LogicalCell};

        let at = local(spawn.position);
        if self.movement_cells.index().lookup(
            self.movement_cells.scope(),
            LogicalCell {
                x: at.x,
                y: at.y,
                z: i32::from(at.floor),
            },
        ) != Ok(CollisionClass::Walkable)
            || map
                .facts
                .quest_callback_blocked(map.overlay.base(), tile(spawn.position), false)
            || runtime.positioned_melee_census().map_or(true, |census| {
                census
                    .iter()
                    .any(|(_, position, _)| position.position() == at)
            })
        {
            return;
        }
        if let Ok(policy) = runtime.companion_policy(&spawn.creature) {
            let _ = runtime.commit_quest_creature_spawn(&[(
                spawn.creature.as_str(),
                policy.maximum_health,
                at,
            )]);
        }
    }
}
