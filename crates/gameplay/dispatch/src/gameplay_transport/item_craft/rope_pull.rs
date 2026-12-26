use super::*;
use crate::content::CollisionClass;
use crate::foundation::{GameSessionId, SourceStepCommitProof};
use crate::gameplay_transport::paced_movement::special_movement::ghost_swimming_blocked;
use crate::gameplay_transport::world_map::MapViewSource;
use crate::map::boot::BundleMap;
use crate::map::floor::{self, BundleDoors, CellBlocker};
use crate::map::overlay::TilePos;
use crate::map::view::{EntrySource, MapFacts};
use oteryn_gameplay_entities::SceneActorKind;

// Crystal 201189f8 data-global/scripts/lib/register_actions.lua:1,337.
// The selected entry must be the hole, including a currently opened terrain transform.
pub(in crate::gameplay_transport) fn is_hole(
    map: &MapViewSource<'_, impl MapFacts>,
    placement: u64,
) -> bool {
    let Some((pos, ordinal)) = view::placement_of(placement) else {
        return false;
    };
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
        .and_then(|(&id, _)| map.facts.base_entry(pos, ordinal, id))
        .is_some_and(|entry| PULL.holes.binary_search(&entry.appearance_id).is_ok())
}

pub(super) enum Pull {
    Item {
        item: ItemKey,
        from: TilePos,
        landings: Vec<TilePos>,
    },
    Player {
        actor: ExactActorRef,
        session: GameSessionId,
        origin: MovementLocalPosition,
        revision: u64,
    },
    Creature,
}

fn position(tile: TilePos) -> MovementLocalPosition {
    MovementLocalPosition {
        x: i32::from(tile.x),
        y: i32::from(tile.y),
        floor: -i16::from(tile.floor),
    }
}

#[allow(
    clippy::too_many_arguments,
    reason = "one Channel turn binds the hole, current custody and landing"
)]
pub(super) fn pull(
    runtime: &mut ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    cells: &NativeEntryMovementCells,
    map: &BundleMap,
    ground: &MapViewSource<'_, impl MapFacts>,
    channel: &crate::gameplay_transport::channel_states::ChannelSessionStates,
    spot: TilePos,
    now: SemanticTimeMicros,
    optional_pvp: Option<bool>,
) -> Result<Pull, UseDisposition> {
    let impossible = UseDisposition::NotPossible;
    let from = TilePos {
        floor: spot
            .floor
            .checked_sub(1)
            .filter(|&floor| floor >= -15)
            .ok_or(impossible)?,
        ..spot
    };
    let stack = view::compose_tile(ground.overlay, ground.facts, from)
        .map_err(|_| impossible)?
        .ok_or(impossible)?;
    let doors = BundleDoors(&map.facts);
    // Crystal Position:moveUpstairs tries south, then north/east/west and the diagonals.
    let landings = || {
        [
            (0, 1),
            (0, -1),
            (1, 0),
            (-1, 0),
            (-1, 1),
            (1, 1),
            (-1, -1),
            (1, -1),
        ]
        .into_iter()
        .filter_map(|(dx, dy)| {
            let tile = TilePos {
                x: spot.x.checked_add_signed(dx)?,
                y: spot.y.checked_add_signed(dy)?,
                floor: spot.floor,
            };
            let at = position(tile);
            let cell = LogicalCell {
                x: at.x,
                y: at.y,
                z: i32::from(at.floor),
            };
            let stack = view::compose_tile(ground.overlay, ground.facts, tile).ok()??;
            (stack.ground_speed > 0
                && stack
                    .entries
                    .iter()
                    .all(|entry| !entry.facts.blocks_projectile)
                && cells.index().lookup(cells.scope(), cell) == Ok(CollisionClass::Walkable)
                && !floor::is_teleport(cells, cell)
                && map.facts.house_id(tile).is_none())
            .then_some(tile)
        })
    };

    // Crystal's top visible thing gives a creature precedence over tile items.
    let actors = runtime.scene_actor_census().map_err(|_| impossible)?;
    if let Some(target) = actors.into_iter().rev().find(|entry| {
        let session = match entry.kind {
            SceneActorKind::Player(session) => Some(session),
            _ => None,
        };
        entry.position.position() == position(from)
            && states.native_actor_invisible(runtime, entry.actor, session, now) != Some(true)
    }) {
        if states.is_dead(target.actor) || runtime.actor_spell_reserved(target.actor) {
            return Err(impossible);
        }
        return match target.kind {
            SceneActorKind::Npc => Err(impossible),
            SceneActorKind::Creature => {
                let mut attack = channel.attack.try_lock().map_err(|_| impossible)?;
                let moved = landings()
                    .find_map(|tile| {
                        let destination = position(tile);
                        if runtime
                            .scene_destination_reserved(destination)
                            .unwrap_or(true)
                        {
                            return None;
                        }
                        crate::movement::relocate::relocate_creature(
                            runtime,
                            target.actor,
                            cells,
                            &doors,
                            destination,
                        )
                        .ok()
                    })
                    .ok_or(impossible)?;
                crate::movement::monster_map::apply_committed_step_in(
                    runtime,
                    cells,
                    target.actor,
                    moved.position(),
                );
                map.facts
                    .record_monster_step(crate::map::facts::MonsterStep {
                        actor: target.actor,
                        from: target.position.position(),
                        to: moved.position(),
                    });
                crate::gameplay_transport::paced_movement::monster_trap::apply_monster_trap_steps(
                    runtime,
                    states,
                    &mut attack,
                    map,
                    now.get(),
                );
                Ok(Pull::Creature)
            }
            SceneActorKind::Player(session) => {
                let access = crate::gameplay_transport::paced_movement::PlayerDoorAccess {
                    inner: &doors,
                    level: states
                        .get(runtime, target.actor, session)
                        .map(|state| state.character_facts().level),
                    states: channel,
                    session,
                };
                if !states.spell_idle(runtime, target.actor, session) {
                    return Err(impossible);
                }
                use oteryn_gameplay_spell_rules::cast::{STAIRHOP_COOLDOWN_KEY, STAIRHOP_MICROS};
                let until = now.checked_add(STAIRHOP_MICROS).map_err(|_| impossible)?;
                let blocked = crate::gameplay_transport::pvp_live::pz_blocked(
                    states,
                    target.actor,
                    session,
                    now,
                );
                let proof = landings()
                    .find_map(|tile| {
                        let destination = position(tile);
                        let cell = LogicalCell {
                            x: destination.x,
                            y: destination.y,
                            z: i32::from(destination.floor),
                        };
                        if floor::player_door_entry_blocked(cells, cell, &access)
                            || runtime
                                .scene_destination_reserved(destination)
                                .unwrap_or(true)
                        {
                            return None;
                        }
                        floor::prepare_quest_callback_teleport(
                            runtime,
                            cells,
                            target.actor,
                            session,
                            target.position,
                            destination,
                            blocked,
                            &access,
                        )
                        .ok()
                    })
                    .ok_or(impossible)?;
                let (_, _, destination, _) = proof.parts();
                if ghost_swimming_blocked(runtime, map, target.actor, destination) {
                    return Err(impossible);
                }
                let after = runtime.commit_source_step(proof).map_err(|_| impossible)?;
                if let Some(state) = states.get_mut(runtime, target.actor, session) {
                    state
                        .cooldowns
                        .groups
                        .insert(STAIRHOP_COOLDOWN_KEY.into(), until);
                }
                let origin = target.position.position();
                states.stage_special_movement_step(
                    runtime,
                    map,
                    target.actor,
                    session,
                    now.get(),
                    Some(origin),
                    after.position(),
                    optional_pvp,
                );
                use crate::gameplay_transport::paced_movement::underwater_drown::underwater;
                states.stage_underwater_step(
                    runtime,
                    target.actor,
                    session,
                    now.get(),
                    underwater(map, origin),
                    underwater(map, after.position()),
                );
                Ok(Pull::Player {
                    actor: target.actor,
                    session,
                    origin: target.position.position(),
                    revision: after.revision(),
                })
            }
        };
    }

    // House furniture and bound authored placements stay with their respective owners.
    if map.facts.house_id(from).is_some() {
        return Err(impossible);
    }
    let entry = stack.entries.last().ok_or(impossible)?;
    let item = match entry.source {
        EntrySource::Ground(id) if entry.facts.pickupable => ItemKey::Instance(id),
        EntrySource::Base {
            placement_key,
            movable: true,
            ..
        } => ItemKey::MapBase {
            bundle_digest: map.overlay.base().digest(),
            placement_key,
            reset_epoch: ground.reset_epoch,
        },
        _ => return Err(impossible),
    };
    Ok(Pull::Item {
        item,
        from,
        landings: landings()
            .filter(|tile| {
                let at = position(*tile);
                !doors.blocks(LogicalCell {
                    x: at.x,
                    y: at.y,
                    z: i32::from(at.floor),
                })
            })
            .collect(),
    })
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct PullContent {
    #[serde(borrow)]
    tools: Vec<&'static str>,
    holes: Vec<u16>,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
static PULL: std::sync::LazyLock<PullContent> = std::sync::LazyLock::new(|| {
    let content: PullContent = serde_json::from_str(include_str!(
        "../../../../../../content/interactions/rope-holes.json"
    ))
    .expect("invalid interactions/rope-holes content");
    assert!(content.holes.windows(2).all(|pair| pair[0] < pair[1]));
    content
});

#[test]
fn load_pull_content() {
    assert!(!PULL.holes.is_empty() && !PULL.tools.is_empty());
}

pub(super) fn ordinary_rope(key: &str) -> bool {
    PULL.tools.contains(&key)
}
