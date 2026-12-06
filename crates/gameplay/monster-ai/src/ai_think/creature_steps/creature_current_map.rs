//! Current transaction reads feed the existing goal, search and DEADLINE_STATE owners.
use super::creature_step_timer::CurrentStepMap;
use super::*;
use crate::ai_think::{ThinkOccurrence, profile_schedule::decision_occurrence};
use crate::durability::spell_item_transaction::SpellItemError;
use crate::movement::monster_map::{CurrentMonsterMap, MonsterPushPreparation};
use crate::movement::path_search::PathOccupancy;
use crate::movement::path_search::current_path::{PathTileReader, measured_current_route};
use oteryn_simulation_determinism::deterministic_decision_u64;
use std::collections::BTreeSet;

struct PathRead<'a, 'tx, 'db> {
    map: &'a mut CurrentMonsterMap<'tx, 'db>,
    runtime: &'a ChannelRuntimeV1,
    occupancy: &'a PathOccupancy,
    start: MovementLocalPosition,
    target: MovementLocalPosition,
    exact: bool,
    push_items: bool,
    walks_on_fields: [bool; 3],
}
impl PathTileReader for PathRead<'_, '_, '_> {
    async fn cost(&mut self, at: MovementLocalPosition) -> Option<u32> {
        if !self.exact && at == self.target {
            return None;
        }
        self.map.read(self.runtime, at).await;
        if !self.map.view().admits_monster_items(at, self.push_items) {
            return None;
        }
        self.occupancy
            .extra_cost(at, self.start)
            .checked_add(self.map.view().field_path_cost(at, self.walks_on_fields)?)
    }
}
impl CreatureAiTable {
    #[allow(clippy::too_many_arguments)]
    pub async fn drive_current_movement(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        cells: &NativeEntryMovementCells,
        blocking: &dyn CellBlocker,
        source: &(impl CurrentCreatureSpeedReader + Sync),
        root: &GameplayDecisionRoot,
        players: &[TargetCandidate],
        now: u64,
        budget: &mut ChannelPathBudget,
        player_waiting: bool,
        map: &mut CurrentMonsterMap<'_, '_>,
    ) -> Result<Option<u64>, SpellItemError> {
        self.drive_current_movement_through(
            runtime,
            cells,
            blocking,
            source,
            root,
            players,
            now,
            now,
            budget,
            player_waiting,
            map,
        )
        .await
    }

    /// An original retained pass limits which scheduled inputs may fire.
    /// Current speed/conditions, path accounting and new cadence use the real
    /// execution clock, while all later original deadlines stay in their lane.
    #[allow(clippy::too_many_arguments)]
    pub async fn drive_current_movement_through(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        cells: &NativeEntryMovementCells,
        blocking: &dyn CellBlocker,
        source: &(impl CurrentCreatureSpeedReader + Sync),
        root: &GameplayDecisionRoot,
        players: &[TargetCandidate],
        through_us: u64,
        execution_now: u64,
        budget: &mut ChannelPathBudget,
        player_waiting: bool,
        map: &mut CurrentMonsterMap<'_, '_>,
    ) -> Result<Option<u64>, SpellItemError> {
        let now = execution_now;
        if !map.view().matches(runtime)
            || through_us > execution_now
            || cells.scope().world_id != runtime.binding().world_id()
            || cells.scope().generation_digest != runtime.content_pin().server_artifact_digest()
        {
            return Ok(None);
        }
        if map.view().source_ground_step_pending() {
            // A prior real translation is awaiting its original physical Item
            // outcome. Do not refresh goals, paths or consume later deadlines.
            return Ok(self
                .entries
                .values()
                .filter_map(|entry| entry.motion.due)
                .min());
        }
        self.forget_dead(runtime);
        // All awaited reads precede goal/timer publication. Dropping this future retains inputs,
        // route cursor and cadence. A fresh physical transaction always starts with a fresh cache.
        // The whole current census is already held by this Channel owner. Batch its
        // exact addresses before the per-actor reads: actors spread across a World
        // must not issue one 256-cell query for each mostly empty spatial chunk.
        let mut positions = Vec::new();
        for entry in self.entries.values() {
            let Ok(snapshot) = runtime.read_actor_position(entry.state.actor) else {
                continue;
            };
            if snapshot.context() != runtime.pinned_movement_context() {
                return Ok(None);
            }
            let at = snapshot.position();
            positions.push(at);
            for step in [
                crate::movement::CardinalStep::North,
                crate::movement::CardinalStep::East,
                crate::movement::CardinalStep::South,
                crate::movement::CardinalStep::West,
            ] {
                if let Some(next) = destination(at, step) {
                    positions.push(next);
                }
            }
            positions.extend(entry.state.spawn);
        }
        if map.prefetch_empty_tiles(runtime, &positions).await.is_err() {
            return Ok(None);
        }
        for entry in self.entries.values() {
            let Ok(snapshot) = runtime.read_actor_position(entry.state.actor) else {
                continue;
            };
            if snapshot.context() != runtime.pinned_movement_context() {
                return Ok(None);
            }
            let at = snapshot.position();
            map.read(runtime, at).await;
            for step in [
                crate::movement::CardinalStep::North,
                crate::movement::CardinalStep::East,
                crate::movement::CardinalStep::South,
                crate::movement::CardinalStep::West,
            ] {
                if let Some(next) = destination(at, step) {
                    map.read(runtime, next).await;
                }
            }
            if let Some(home) = entry.state.spawn {
                map.read(runtime, home).await;
            }
            if let Some((_, target)) = entry.state.last.as_ref().and_then(|r| r.goal.target()) {
                map.read_sight(runtime, at, target).await;
            }
            if let Some((_, next, _)) = entry.motion.prepared {
                map.read(runtime, next).await;
            }
            // Reachability from a retained route rereads its entire remaining suffix.
            if let Some(route) = &entry.motion.route {
                let mut cursor = at;
                for step in route.steps().iter().skip(entry.motion.cursor) {
                    let direction = match step.node() {
                        0 => crate::movement::CardinalStep::North,
                        1 => crate::movement::CardinalStep::East,
                        2 => crate::movement::CardinalStep::South,
                        _ => crate::movement::CardinalStep::West,
                    };
                    if let Some(next) = destination(cursor, direction) {
                        map.read(runtime, next).await;
                        cursor = next;
                    }
                }
            }
        }
        if !map.validate_transaction(runtime).await {
            return Ok(None);
        }
        let navigation = runtime.content_pin().map_revision_digest();
        self.refresh_goals(
            runtime,
            cells,
            blocking,
            Some(map.view()),
            navigation,
            now,
            source,
        );
        let mut order: Vec<_> = self
            .entries
            .values()
            .filter_map(|entry| {
                Some((
                    entry.motion.pending?,
                    entry.state.actor.actor_local_id(),
                    entry.state.actor,
                ))
            })
            .collect();
        order.sort_by_key(|(due, identity, _)| (*due, *identity));
        budget.declare_creatures(order.len());
        let occupancy = PathOccupancy::current(runtime);
        for (_, _, actor) in order {
            if !budget.admits(now, false, player_waiting) {
                break;
            }
            let Some(entry) = self.entry(actor) else {
                continue;
            };
            let (target, exact) = match entry.motion.goal {
                MovementGoal::Chase { at, .. } | MovementGoal::KeepDistance { at, .. } => {
                    (at, false)
                }
                MovementGoal::WalkBack { spawn } => (spawn, true),
                _ => continue,
            };
            let Ok(position) = runtime.read_actor_position(actor) else {
                return Ok(None);
            };
            let start = position.position();
            let movement = &entry.state.profile.behavior().movement;
            let mut reader = PathRead {
                map,
                runtime,
                occupancy: &occupancy,
                start,
                target,
                exact,
                push_items: movement.push_items,
                walks_on_fields: [
                    movement.walks_on_fire,
                    movement.walks_on_energy,
                    movement.walks_on_poison,
                ],
            };
            let (route, work) =
                measured_current_route(start, target, exact, false, &mut reader, budget).await;
            // No await between charging the completed search and retaining its result.
            if let Some(entry) = self.entry_mut(actor) {
                super::creature_paths::install_route(entry, runtime, start, route, work);
            }
        }
        if !map.validate_transaction(runtime).await {
            return Ok(None);
        }
        let mut resolved = None;
        let mut deferred = BTreeSet::new();
        while let Some(step) = self.fire_steps_through(
            runtime,
            cells,
            blocking,
            Some(CurrentStepMap {
                view: map.view(),
                content: map.push_content(),
                resolved,
                deferred: &deferred,
            }),
            source,
            map.view(),
            root,
            players,
            through_us,
            now,
        ) {
            let Some(entry) = self.entry(step.actor) else {
                return Ok(None);
            };
            let motion = &entry.motion;
            let occurrence = decision_occurrence(ThinkOccurrence {
                actor: step.actor,
                sequence: motion.seen_think,
            });
            let sequence = motion.step_sequence;
            let preparation = map
                .prepare_monster_push(
                    runtime,
                    step,
                    |blocker| {
                        let mut directions = [
                            crate::movement::CardinalStep::North,
                            crate::movement::CardinalStep::West,
                            crate::movement::CardinalStep::East,
                            crate::movement::CardinalStep::South,
                        ];
                        let draw = deterministic_decision_u64(
                            root,
                            occurrence,
                            "AI_PUSH_CREATURE",
                            sequence ^ u64::from(blocker.actor_local_id()).rotate_left(32),
                        )
                        .ok()?;
                        for (index, upper) in (1..directions.len()).rev().enumerate() {
                            let roll = usize::from(draw.to_le_bytes()[index]);
                            directions.swap(upper, roll % (upper + 1));
                        }
                        Some(directions)
                    },
                    now,
                )
                .await?;
            if map.ground_push_written() {
                // The original timer is still queued. The profile owner must
                // commit Ground before another pass can publish this position.
                return Ok(Some(step.due_us));
            }
            if !map.view().matches(runtime) {
                return Ok(None);
            }
            let ready = match preparation {
                MonsterPushPreparation::Ready => true,
                MonsterPushPreparation::Blocked => false,
                MonsterPushPreparation::DeferredLanding(_) => {
                    // Keep the original timer queued and select the next actor
                    // in deadline order. A later pass can reread this landing.
                    deferred.insert(step.actor.actor_local_id());
                    continue;
                }
            };
            resolved = Some((step.actor, ready));
        }
        let next = self
            .entries
            .values()
            .filter(|entry| !deferred.contains(&entry.state.actor.actor_local_id()))
            .filter_map(|entry| entry.motion.due)
            .min();
        if !deferred.is_empty()
            || self
                .entries
                .values()
                .any(|entry| entry.motion.pending.is_some())
        {
            let window = (now / crate::movement::path_budget::PATH_WINDOW_US)
                .checked_add(1)
                .and_then(|window| {
                    window.checked_mul(crate::movement::path_budget::PATH_WINDOW_US)
                });
            Ok(window.map(|window| next.map_or(window, |next| next.min(window))))
        } else {
            Ok(next)
        }
    }
}

impl CreatureAiTable {
    pub(in crate::ai_think) fn retained_summon_route(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
    ) -> Option<(ExactActorRef, Vec<MovementLocalPosition>)> {
        let entry = self.entry(actor)?;
        let motion = &entry.motion;
        let (target, target_at) = motion.goal.target()?;
        if motion.content != runtime.content_pin().server_artifact_digest()
            || motion.navigation != runtime.content_pin().map_revision_digest()
            || runtime.read_actor_position(target).ok()?.position() != target_at
        {
            return None;
        }
        let snapshot = runtime.read_actor_position(actor).ok()?;
        let mut at = snapshot.position();
        if motion.expected != Some(snapshot) || !motion.target_is_current(runtime) {
            return None;
        }
        let mut suffix = Vec::new();
        for step in motion.route.as_ref()?.steps().iter().skip(motion.cursor) {
            let direction = match step.node() {
                0 => crate::movement::CardinalStep::North,
                1 => crate::movement::CardinalStep::East,
                2 => crate::movement::CardinalStep::South,
                3 => crate::movement::CardinalStep::West,
                _ => return None,
            };
            at = destination(at, direction)?;
            suffix.push(at);
        }
        (crate::movement::path_search::chebyshev(at, target_at) == 1).then_some((target, suffix))
    }
}
