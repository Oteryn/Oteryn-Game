//! Crystal monster.cpp:1462–1559. The due step owns Item pushes first,
//! then applies creature pushes against the resulting physical tile.
use super::*;
use crate::content::ReferenceItemField::Known;
use crate::durability::item_loop_move::{
    MonsterGroundPush, MonsterGroundStep, monster_ground_item_movable,
    monster_ground_matching_stack, monster_ground_step_committed,
    push_monster_ground_items_in_transaction,
};
use crate::durability::native_world_items::SpellGroundTarget;
use crate::durability::runtime_scope_assignment::NodeIncarnationProof;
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

/// A push a memory turn decided. It carries no authority: the writer reads
/// every tile again under its own Ground lock and refuses what changed.
#[derive(Debug)]
pub struct PlannedMonsterPush {
    step: MonsterGroundStep,
    source: SpellGroundTarget,
    items: Vec<([u8; 16], u64)>,
    landings: Vec<PlannedLanding>,
}

#[derive(Debug)]
struct PlannedLanding {
    at: MovementLocalPosition,
    target: SpellGroundTarget,
    occupied: bool,
}

impl PlannedMonsterPush {
    pub fn step(&self) -> MonsterGroundStep {
        self.step
    }
}

fn push_directions(direction: CardinalStep) -> [CardinalStep; 2] {
    match direction {
        CardinalStep::East | CardinalStep::West => [CardinalStep::North, CardinalStep::South],
        CardinalStep::North | CardinalStep::South => [CardinalStep::West, CardinalStep::East],
        CardinalStep::NorthWest => [CardinalStep::North, CardinalStep::West],
        CardinalStep::NorthEast => [CardinalStep::North, CardinalStep::East],
        CardinalStep::SouthWest => [CardinalStep::South, CardinalStep::West],
        CardinalStep::SouthEast => [CardinalStep::South, CardinalStep::East],
    }
}

fn stack_limit(policy: crate::content::native_gameplay::QualifiedItemPolicy<'_>) -> Option<u16> {
    match &policy.record().semantics.stack {
        Known(stack) if stack.stackable == Known(true) => match stack.stack_max {
            Known(maximum) if maximum > 1 => Some(maximum),
            _ => None,
        },
        _ => None,
    }
}

fn top_down_item<'a>(
    content: &NativeGameplayState,
    items: &'a DurableTileItems,
) -> Option<&'a DurableTileItem> {
    items.items.iter().find(|item| {
        content
            .item_policy(
                &item.definition.production_key,
                &item.definition.revision_ref,
            )
            .is_some_and(|policy| policy.record().attributes.always_on_top == Some(false))
    })
}

/// Execute a planned push in the caller's Ground write transaction, without the
/// runtime. `false` when nothing could move: the step then stays blocked.
pub async fn apply_planned_monster_push(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    authority: &SpellItemScopeAuthority,
    node: &NodeIncarnationProof,
    room: &QualifiedNativeEntryRoom,
    content: &NativeGameplayState,
    plan: &PlannedMonsterPush,
) -> Result<bool, SpellItemError> {
    let source = read_creature_scope_tile_in_transaction(tx, authority, &plan.source).await?;
    if monster_ground_step_committed(tx, authority, plan.step, &source.target).await? {
        return Ok(false);
    }
    let mut moved = 0;
    for item in source.items.iter().rev() {
        if moved == 20 {
            break;
        }
        // A changed or newly dropped item was not part of this step's decision.
        if !plan
            .items
            .contains(&(item.item_instance_id, item.state_revision))
        {
            continue;
        }
        let Some(policy) = content.item_policy(
            &item.definition.production_key,
            &item.definition.revision_ref,
        ) else {
            continue;
        };
        if !movable_blocker(room, policy, item)
            || !monster_ground_item_movable(tx, authority, item).await?
        {
            continue;
        }
        for landing in &plan.landings {
            let items =
                read_creature_scope_tile_in_transaction(tx, authority, &landing.target).await?;
            let Ok(Some(tile)) =
                crate::native_world_read::tile::<std::convert::Infallible>(room, landing.at)
            else {
                continue;
            };
            let tile = merge_current_tile(room, content, landing.at, &tile, &items)
                .ok_or(SpellItemError::Rejected("current tile collision evidence"))?;
            if !tile.ground_clear
                || tile.source_placement.floor_change
                || tile.source_placement.teleport
                || (item.blocks_movement && landing.occupied)
            {
                continue;
            }
            let mut stack = None;
            let mut fully_merged = false;
            if let Some(maximum) = stack_limit(policy)
                && let Some(top) = top_down_item(content, &items)
                && let Some((matched, full)) =
                    monster_ground_matching_stack(tx, authority, item, top, maximum).await?
            {
                stack = Some(matched);
                fully_merged = full;
            }
            if !fully_merged
                && items.items.len() >= crate::durability::ground_cell_limit::GROUND_CELL_ROOT_LIMIT
            {
                continue;
            }
            push_monster_ground_items_in_transaction(
                tx,
                authority,
                node,
                plan.step,
                &source,
                &[MonsterGroundPush {
                    item,
                    destination: landing.at,
                    stack,
                }],
            )
            .await?;
            moved += 1;
            break;
        }
    }
    Ok(moved > 0)
}

impl From<SpellItemError> for ItemPushError {
    fn from(error: SpellItemError) -> Self {
        Self::Other(error)
    }
}

impl<'db> CurrentMonsterMap<'_, 'db> {
    /// The write a memory turn asks for, once its guards are released.
    pub fn take_planned_push(&mut self) -> Option<Box<PlannedMonsterPush>> {
        self.planned_push.take()
    }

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
                if let Some(facts) = self.facts() {
                    if facts.resolved_pushes().contains(key) {
                        return Ok(MonsterPushPreparation::Blocked);
                    }
                    return self.plan_item_transfers(runtime, step, key, &source).await;
                }
                if let Some((tx, authority)) = self.database()
                    && monster_ground_step_committed(tx, authority, key, &source.target).await?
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

    /// The memory turn's half of a push. Tiles the copy already shows closed are
    /// left out, so a step that cannot succeed asks for no write at all.
    async fn plan_item_transfers(
        &mut self,
        runtime: &ChannelRuntimeV1,
        step: MonsterPushStep,
        key: MonsterGroundStep,
        source: &DurableTileItems,
    ) -> Result<MonsterPushPreparation, SpellItemError> {
        let items = source
            .items
            .iter()
            .filter(|item| {
                self.content
                    .item_policy(
                        &item.definition.production_key,
                        &item.definition.revision_ref,
                    )
                    .is_some_and(|policy| movable_blocker(self.room, policy, item))
            })
            .map(|item| (item.item_instance_id, item.state_revision))
            .collect::<Vec<_>>();
        let mut landings = Vec::new();
        for direction in push_directions(step.direction) {
            let Some(at) = push_destination(step.next, direction) else {
                continue;
            };
            let landing = match self.read_items(runtime, at).await {
                Ok(landing) => landing,
                Err(error) => return Ok(MonsterPushPreparation::DeferredLanding(error)),
            };
            let tile = match self.qualify_tile_with_items(runtime, at, &landing).await {
                Ok(Some(tile)) => tile,
                Ok(None) => continue,
                Err(error) => return Ok(MonsterPushPreparation::DeferredLanding(error)),
            };
            if tile.ground_clear
                && !tile.source_placement.floor_change
                && !tile.source_placement.teleport
            {
                landings.push(PlannedLanding {
                    at,
                    target: landing.target,
                    occupied: runtime.position_occupied_by_other(step.actor, at) != Ok(false),
                });
            }
        }
        if items.is_empty() || landings.is_empty() {
            return Ok(MonsterPushPreparation::Blocked);
        }
        self.planned_push = Some(Box::new(PlannedMonsterPush {
            step: key,
            source: source.target.clone(),
            items,
            landings,
        }));
        self.ground_push_written = true;
        Ok(MonsterPushPreparation::Ready)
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
        self.savepoint("SAVEPOINT monster_item_push_step").await?;
        let mut moved = Vec::new();
        let result = self
            .push_items(runtime, step, key, source, &mut moved)
            .await;
        if result.is_err() {
            self.savepoint("ROLLBACK TO SAVEPOINT monster_item_push_step")
                .await?;
            // Reads during the attempt can have observed its uncommitted writes.
            self.empty_tiles.clear();
            self.read_chunks.clear();
        }
        self.savepoint("RELEASE SAVEPOINT monster_item_push_step")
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

    async fn savepoint(&mut self, statement: &'static str) -> Result<(), SpellItemError> {
        let (tx, _) = self.push_transaction()?;
        sqlx::query(statement).execute(&mut **tx).await?;
        Ok(())
    }

    fn push_transaction(
        &mut self,
    ) -> Result<
        (
            &mut sqlx::Transaction<'db, sqlx::Postgres>,
            &SpellItemScopeAuthority,
        ),
        SpellItemError,
    > {
        self.database().ok_or(SpellItemError::Rejected(
            "monster push has no Ground transaction",
        ))
    }

    async fn push_items(
        &mut self,
        runtime: &ChannelRuntimeV1,
        step: MonsterPushStep,
        key: MonsterGroundStep,
        source: &DurableTileItems,
        moved: &mut Vec<MovementLocalPosition>,
    ) -> Result<(), ItemPushError> {
        let destinations =
            push_directions(step.direction).map(|direction| push_destination(step.next, direction));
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
            if !movable_blocker(self.room, policy, item) {
                continue;
            }
            let (tx, authority) = self.push_transaction()?;
            if !monster_ground_item_movable(tx, authority, item).await? {
                continue;
            }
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
                if let Some(maximum) = stack_limit(policy)
                    && let Some(top) = top_down_item(self.content, &items)
                {
                    let (tx, authority) = self.push_transaction()?;
                    if let Some((matched, full)) =
                        monster_ground_matching_stack(tx, authority, item, top, maximum)
                            .await
                            .map_err(ItemPushError::Landing)?
                    {
                        stack = Some(matched);
                        fully_merged = full;
                    }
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
                let (tx, authority) = self.push_transaction()?;
                push_monster_ground_items_in_transaction(
                    tx,
                    authority,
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
