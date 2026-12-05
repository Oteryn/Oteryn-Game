//! Crystal monster.cpp:1462–1559. The due step owns Item pushes first,
//! then applies creature pushes against the resulting physical tile.
use super::*;
use crate::content::ReferenceItemField::Known;
use crate::durability::item_loop_move::{
    MonsterGroundPush, push_monster_ground_items_in_transaction,
};
use crate::durability::spell_items_abi::DurableTileItem;

#[derive(Clone, Copy)]
pub struct MonsterPushStep {
    pub actor: ExactActorRef,
    pub before: MovementPositionSnapshot,
    pub direction: CardinalStep,
    pub next: MovementLocalPosition,
    pub items: bool,
    pub creatures: bool,
}

impl MonsterMap {
    pub fn admits_monster_items(&self, at: MovementLocalPosition, push_items: bool) -> bool {
        self.tile(at)
            .is_some_and(|tile| tile.admits || (push_items && tile.admits_after_item_push))
    }

    fn push_effect(&self, runtime: &ChannelRuntimeV1, at: MovementLocalPosition, effect: u16) {
        let NativeMovementCollisionIndex::Bundle(collision) = self.cells.index() else {
            return;
        };
        let (Ok(x), Ok(y), Some(floor)) = (
            u16::try_from(at.x),
            u16::try_from(at.y),
            at.floor
                .checked_neg()
                .and_then(|floor| i8::try_from(floor).ok()),
        ) else {
            return;
        };
        let position = crate::map::overlay::TilePos { x, y, floor };
        let facts = &collision.map().facts;
        let binding = runtime.binding();
        if matches!(
            binding.runtime_scope(),
            crate::foundation::RuntimeScopeRefV1::Instance { .. }
        ) {
            facts.emit_scoped_movement_effect(
                binding.runtime_scope(),
                binding.scope_generation(),
                position,
                effect,
            );
        } else {
            facts.emit_movement_effect(position, effect);
        }
    }
}

pub(super) fn movable_blocker(
    room: &QualifiedNativeEntryRoom,
    policy: crate::content::native_gameplay::QualifiedItemPolicy<'_>,
    item: &DurableTileItem,
) -> bool {
    let record = policy.record();
    if item.immovable_block_solid
        || record.attributes.always_on_top != Some(false)
        || !matches!(&record.semantics.physical, Known(physical) if physical.movable == Known(true))
    {
        return false;
    }
    item.blocks_movement || item_blocks_path(room, item)
}

fn source_placement<'a>(
    room: &'a QualifiedNativeEntryRoom,
    item: &DurableTileItem,
) -> Option<&'a crate::content::native_spell_world::QualifiedMutableSourcePlacement> {
    room.movement_cells()
        .source_world()?
        .pending_mutable_placements()
        .iter()
        .find(|placement| placement.binding().target.key == item.definition.production_key)
}

pub(super) fn item_blocks_path(room: &QualifiedNativeEntryRoom, item: &DurableTileItem) -> bool {
    source_placement(room, item).is_some_and(|placement| placement.block_pathfind())
}

fn push_destination(
    at: MovementLocalPosition,
    direction: CardinalStep,
) -> Option<MovementLocalPosition> {
    let (dx, dy) = direction.delta();
    Some(MovementLocalPosition {
        x: at.x.checked_add(dx)?,
        y: at.y.checked_add(dy)?,
        floor: at.floor,
    })
}

impl CurrentMonsterMap<'_, '_> {
    pub async fn prepare_monster_push(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        step: MonsterPushStep,
        creature_directions: impl Fn(ExactActorRef) -> Option<[CardinalStep; 4]>,
        now: u64,
    ) -> bool {
        if !self.validate_transaction(runtime).await
            || push_destination(step.before.position(), step.direction) != Some(step.next)
            || runtime.read_actor_position(step.actor) != Ok(step.before)
            || runtime.native_callback_movement_locked(step.actor) != Ok(false)
            || runtime.native_summon_role(step.actor) != Ok(None)
        {
            return false;
        }
        if step.items && self.push_items(runtime, step).await.is_err() {
            self.view.valid = false;
            return false;
        }
        if step.creatures && runtime.position_occupied_by_other(step.actor, step.next) == Ok(true) {
            for direction in [
                CardinalStep::North,
                CardinalStep::West,
                CardinalStep::East,
                CardinalStep::South,
            ] {
                if let Some(at) = push_destination(step.next, direction) {
                    self.read(runtime, at).await;
                }
            }
            self.push_creatures(runtime, step, creature_directions, now);
        }
        self.view.matches(runtime) && runtime.read_actor_position(step.actor) == Ok(step.before)
    }

    async fn push_items(
        &mut self,
        runtime: &ChannelRuntimeV1,
        step: MonsterPushStep,
    ) -> Result<(), SpellItemError> {
        let source = self.read_items(runtime, step.next).await?;
        let directions = match step.direction {
            CardinalStep::East | CardinalStep::West => [CardinalStep::North, CardinalStep::South],
            CardinalStep::North | CardinalStep::South => [CardinalStep::West, CardinalStep::East],
            CardinalStep::NorthWest => [CardinalStep::North, CardinalStep::West],
            CardinalStep::NorthEast => [CardinalStep::North, CardinalStep::East],
            CardinalStep::SouthWest => [CardinalStep::South, CardinalStep::West],
            CardinalStep::SouthEast => [CardinalStep::South, CardinalStep::East],
        };
        let mut moved = 0;
        let mut candidates = [None; 2];
        let destinations = directions.map(|direction| push_destination(step.next, direction));
        let mut pushes = Vec::new();
        // Crystal inserts at the front of the down-item list and pushes from its end.
        for item in source.items.iter().rev() {
            let Some(policy) = self.content.item_policy(
                &item.definition.production_key,
                &item.definition.revision_ref,
            ) else {
                continue;
            };
            if !movable_blocker(self.room, policy, item) {
                continue;
            }
            let mut destination = None;
            if moved < 20 {
                for (at, capacity) in destinations.iter().zip(&mut candidates) {
                    let Some(at) = *at else { continue };
                    let remaining = match *capacity {
                        Some(remaining) => remaining,
                        None => {
                            self.read(runtime, at).await;
                            let remaining = if self.view.tile(at).is_some_and(|tile| {
                                tile.ground_clear
                                    && !tile.source_placement.floor_change
                                    && !tile.source_placement.teleport
                            }) {
                                self.read_items(runtime, at).await.map_or(0, |items| {
                                    crate::durability::ground_cell_limit::GROUND_CELL_ROOT_LIMIT
                                        .saturating_sub(items.items.len())
                                })
                            } else {
                                0
                            };
                            *capacity = Some(remaining);
                            remaining
                        }
                    };
                    if remaining > 0
                        && (!item.blocks_movement
                            || runtime.position_occupied_by_other(step.actor, at) == Ok(false))
                    {
                        destination = Some(at);
                        *capacity = Some(if item.blocks_movement {
                            0
                        } else {
                            remaining - 1
                        });
                        moved += 1;
                        break;
                    }
                }
            }
            pushes.push(MonsterGroundPush { item, destination });
        }
        if pushes.is_empty() {
            return Ok(());
        }
        let changed = push_monster_ground_items_in_transaction(
            self.tx,
            self.authority,
            step.actor,
            &source,
            &pushes,
        )
        .await?;
        if changed != 0 {
            self.ground_push_written = true;
            self.invalidate_push_tile(step.next);
            self.read(runtime, step.next).await;
            for at in destinations.into_iter().flatten() {
                if pushes.iter().any(|push| push.destination == Some(at)) {
                    self.invalidate_push_tile(at);
                    self.read(runtime, at).await;
                }
            }
        }
        if changed > moved {
            self.view.push_effect(runtime, step.next, 3);
        }
        Ok(())
    }

    fn invalidate_push_tile(&mut self, at: MovementLocalPosition) {
        self.view.tiles.remove(&(at.x, at.y, at.floor));
        let mut position = Vec::with_capacity(10);
        position.extend_from_slice(&at.x.to_be_bytes());
        position.extend_from_slice(&at.y.to_be_bytes());
        position.extend_from_slice(&at.floor.to_be_bytes());
        self.empty_tiles.remove(&position);
    }

    fn push_creatures(
        &self,
        runtime: &mut ChannelRuntimeV1,
        step: MonsterPushStep,
        directions: impl Fn(ExactActorRef) -> Option<[CardinalStep; 4]>,
        now: u64,
    ) {
        let Ok(census) = runtime.positioned_melee_census() else {
            return;
        };
        let mut killed = false;
        for (actor, before, _) in census {
            if before.position() != step.next || !runtime.monster_is_pushable(self.content, actor) {
                continue;
            }
            let Some(directions) = directions(actor) else {
                continue;
            };
            let mut moved = false;
            for direction in directions {
                let Some(at) = push_destination(step.next, direction) else {
                    continue;
                };
                if !self
                    .view
                    .tile(at)
                    .is_some_and(|tile| tile.admits && !tile.block_path)
                    || runtime.position_occupied_by_other(actor, at) != Ok(false)
                {
                    continue;
                }
                if self
                    .view
                    .step(runtime, &self.view.cells, actor, before, direction)
                    .is_ok()
                {
                    moved = true;
                    break;
                }
            }
            if !moved && runtime.kill_blocking_monster(step.actor, actor, now) == Ok(true) {
                killed = true;
            }
        }
        if killed {
            self.view.push_effect(runtime, step.next, 4);
        }
    }
}
