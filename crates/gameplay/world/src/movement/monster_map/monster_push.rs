//! Crystal monster.cpp:1462–1559. The due step owns Item pushes first,
//! then applies creature pushes against the resulting physical tile.
use super::*;
use crate::content::ReferenceItemField::Known;
use crate::durability::item_loop_move::{
    MonsterGroundPush, MonsterGroundStep, monster_ground_item_movable,
    monster_ground_matching_stack, monster_ground_step_committed,
    push_monster_ground_items_in_transaction,
};
use crate::durability::spell_items_abi::{DurableTileItem, DurableTileItems};

#[derive(Clone, Copy)]
pub struct MonsterPushStep {
    pub actor: ExactActorRef,
    pub before: MovementPositionSnapshot,
    pub direction: CardinalStep,
    pub due_us: u64,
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

pub enum MonsterPushPreparation {
    Ready,
    Blocked,
    DeferredLanding(SpellItemError),
}

enum ItemPushError {
    Landing(SpellItemError),
    Other(SpellItemError),
}

impl From<SpellItemError> for ItemPushError {
    fn from(error: SpellItemError) -> Self {
        Self::Other(error)
    }
}

impl CurrentMonsterMap<'_, '_> {
    pub async fn prepare_monster_push(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        step: MonsterPushStep,
        creature_directions: impl Fn(ExactActorRef) -> Option<[CardinalStep; 4]>,
        now: u64,
    ) -> Result<MonsterPushPreparation, SpellItemError> {
        if !self.validate_transaction(runtime).await
            || push_destination(step.before.position(), step.direction) != Some(step.next)
            || runtime.read_actor_position(step.actor) != Ok(step.before)
            || runtime.native_callback_movement_locked(step.actor) != Ok(false)
            || runtime.native_summon_role(step.actor) != Ok(None)
        {
            return Ok(MonsterPushPreparation::Blocked);
        }
        if step.items {
            let source = self.read_items(runtime, step.next).await?;
            if source
                .items
                .iter()
                .any(|item| item.blocks_movement || item_blocks_path(self.room, item))
            {
                let key = MonsterGroundStep {
                    actor: step.actor,
                    position_revision: step.before.revision(),
                    due_us: step.due_us,
                };
                // A retained step may resume only after qualifying its current
                // path. It can't transfer another cohort for the same timer.
                if monster_ground_step_committed(self.tx, self.authority, key, &source.target)
                    .await?
                {
                    return Ok(MonsterPushPreparation::Blocked);
                }
                return self
                    .prepare_item_transfers(runtime, step, key, &source)
                    .await;
            }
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
        Ok(
            if self.view.matches(runtime)
                && runtime.read_actor_position(step.actor) == Ok(step.before)
            {
                MonsterPushPreparation::Ready
            } else {
                MonsterPushPreparation::Blocked
            },
        )
    }

    async fn prepare_item_transfers(
        &mut self,
        runtime: &ChannelRuntimeV1,
        step: MonsterPushStep,
        key: MonsterGroundStep,
        source: &DurableTileItems,
    ) -> Result<MonsterPushPreparation, SpellItemError> {
        // A push can transfer several blockers. Keep all tentative receipts
        // and custody writes together until every landing read is complete.
        self.ground_scope_empty = None;
        sqlx::query("SAVEPOINT monster_item_push_step")
            .execute(&mut **self.tx)
            .await?;
        let mut moved = Vec::new();
        let result = self
            .push_items(runtime, step, key, source, &mut moved)
            .await;
        if result.is_err() {
            sqlx::query("ROLLBACK TO SAVEPOINT monster_item_push_step")
                .execute(&mut **self.tx)
                .await?;
            // Reads during the attempt can have observed its uncommitted writes.
            self.empty_tiles.clear();
            self.read_chunks.clear();
        }
        sqlx::query("RELEASE SAVEPOINT monster_item_push_step")
            .execute(&mut **self.tx)
            .await?;
        match result {
            Ok(()) if moved.is_empty() => Ok(MonsterPushPreparation::Blocked),
            Ok(()) => {
                for at in moved {
                    self.view.tiles.remove(&(at.x, at.y, at.floor));
                }
                self.ground_push_written = true;
                Ok(MonsterPushPreparation::Ready)
            }
            Err(ItemPushError::Landing(error)) => {
                Ok(MonsterPushPreparation::DeferredLanding(error))
            }
            Err(ItemPushError::Other(error)) => Err(error),
        }
    }

    async fn push_items(
        &mut self,
        runtime: &ChannelRuntimeV1,
        step: MonsterPushStep,
        key: MonsterGroundStep,
        source: &DurableTileItems,
        moved: &mut Vec<MovementLocalPosition>,
    ) -> Result<(), ItemPushError> {
        let directions = match step.direction {
            CardinalStep::East | CardinalStep::West => [CardinalStep::North, CardinalStep::South],
            CardinalStep::North | CardinalStep::South => [CardinalStep::West, CardinalStep::East],
            CardinalStep::NorthWest => [CardinalStep::North, CardinalStep::West],
            CardinalStep::NorthEast => [CardinalStep::North, CardinalStep::East],
            CardinalStep::SouthWest => [CardinalStep::South, CardinalStep::West],
            CardinalStep::SouthEast => [CardinalStep::South, CardinalStep::East],
        };
        let destinations = directions.map(|direction| push_destination(step.next, direction));
        // Crystal inserts at the front of the down-item list and pushes from its end.
        for item in source.items.iter().rev() {
            if moved.len() == 20 {
                break;
            }
            let Some(policy) = self.content.item_policy(
                &item.definition.production_key,
                &item.definition.revision_ref,
            ) else {
                continue;
            };
            if !movable_blocker(self.room, policy, item)
                || !monster_ground_item_movable(self.tx, self.authority, item).await?
            {
                continue;
            }
            let stack_limit = match &policy.record().semantics.stack {
                Known(stack) if stack.stackable == Known(true) => match stack.stack_max {
                    Known(maximum) if maximum > 1 => Some(maximum),
                    _ => None,
                },
                _ => None,
            };
            for at in destinations.into_iter().flatten() {
                // A failed proof or item read defers the entire step. Only a
                // proven incompatible or absent tile is another candidate.
                let items = self
                    .read_items(runtime, at)
                    .await
                    .map_err(ItemPushError::Landing)?;
                // Validate source movement evidence without retaining a
                // step-in cohort for a transfer which may still roll back.
                self.read_source_ground_tile(runtime, at, &items)
                    .await
                    .map_err(ItemPushError::Landing)?;
                let Some(tile) = self
                    .qualify_tile_with_items(runtime, at, &items)
                    .await
                    .map_err(ItemPushError::Landing)?
                else {
                    continue;
                };
                if !tile.ground_clear
                    || tile.source_placement.floor_change
                    || tile.source_placement.teleport
                    || (item.blocks_movement
                        && runtime.position_occupied_by_other(step.actor, at) != Ok(false))
                {
                    continue;
                }

                let mut stack = None;
                let mut fully_merged = false;
                if let Some(maximum) = stack_limit
                    && let Some(top) = items.items.iter().find(|item| {
                        self.content
                            .item_policy(
                                &item.definition.production_key,
                                &item.definition.revision_ref,
                            )
                            .is_some_and(|policy| {
                                policy.record().attributes.always_on_top == Some(false)
                            })
                    })
                    && let Some((matched, full)) =
                        monster_ground_matching_stack(self.tx, self.authority, item, top, maximum)
                            .await
                            .map_err(ItemPushError::Landing)?
                {
                    stack = Some(matched);
                    fully_merged = full;
                }
                if !fully_merged
                    && items.items.len()
                        >= crate::durability::ground_cell_limit::GROUND_CELL_ROOT_LIMIT
                {
                    continue;
                }

                let node = self.monster_push_holder.ok_or(SpellItemError::Rejected(
                    "monster push has no current holder",
                ))?;
                push_monster_ground_items_in_transaction(
                    self.tx,
                    self.authority,
                    node,
                    key,
                    source,
                    &[MonsterGroundPush {
                        item,
                        destination: at,
                        stack,
                    }],
                )
                .await?;
                self.empty_tiles.remove(&items.target.spatial_position);
                moved.push(at);
                break;
            }
        }
        Ok(())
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
