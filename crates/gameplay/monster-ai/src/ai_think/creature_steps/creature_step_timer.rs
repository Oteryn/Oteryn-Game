//! DEADLINE_STATE steps: one pending deadline per exact actor, cancelled on idle/refusal.
use super::step_lane::DueStep;
use super::*;
use std::cell::OnceCell;
use std::collections::BTreeSet;

use crate::ai_think::near_players::NearPlayers;
use crate::ai_think::targeting::TargetCandidate;

use crate::movement::monster_map::{MonsterMap, MonsterPass, MonsterPushStep};
use crate::movement::pacing::PacingTime;

#[derive(Clone, Copy)]
pub(in crate::ai_think) struct CurrentStepMap<'a> {
    pub view: &'a MonsterMap,
    pub content: &'a crate::content::native_gameplay::NativeGameplayState,
    pub resolved: Option<(ExactActorRef, bool)>,
    pub deferred: &'a BTreeSet<u32>,
}

use crate::movement::speed::creature_step_duration;
use crate::movement::{MovementEngineeringSelection, step_cardinal};

impl CreatureAiTable {
    #[allow(clippy::too_many_arguments)]
    pub(in crate::ai_think) fn fire_steps_through(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        cells: &NativeEntryMovementCells,
        blocking: &dyn CellBlocker,
        current: Option<CurrentStepMap<'_>>,
        source: &dyn CurrentCreatureSpeedReader,
        ground: &dyn GroundSpeedSource,
        root: &GameplayDecisionRoot,
        players: &[TargetCandidate],
        through_us: u64,
        now: u64,
    ) -> Option<MonsterPushStep> {
        let current_map = current.map(|map| map.view);
        if through_us > now || current_map.is_some_and(MonsterMap::source_ground_step_pending) {
            return None;
        }
        let cadence_now = oteryn_simulation_determinism::SemanticTimeMicros::from_micros(now);
        if self.step_timers.is_none() {
            let b = runtime.binding();
            self.step_timers = Some(StepLane::new(b.runtime_scope(), b.scope_generation()));
        }
        let mut timers = self.step_timers.take()?;
        for actor in self.entries.take_stepless() {
            timers.cancel(actor);
        }
        let near = OnceCell::new();
        loop {
            if current_map.is_some_and(|map| map.source_ground_step_pending()) {
                // The completed movement published its original Item cohort.
                // Leave every later timer and prepared motion exactly where
                // its real owner scheduled it, including the original due.
                self.step_timers = Some(timers);
                return None;
            }
            let Ok(fence) = runtime.owner_fence() else {
                self.step_timers = Some(timers);
                return None;
            };
            let mut preparation = None;
            let fired = timers.take_due(
                fence,
                through_us,
                |actor| runtime.contains_live_creature(actor),
                |actor| {
                    if current.is_some_and(|map| map.deferred.contains(&actor.actor_local_id())) {
                        return DueStep::Skip;
                    }
                    let Some(map) = current else {
                        return DueStep::Fire;
                    };
                    if map.resolved.is_some_and(|(ready, _)| ready == actor) {
                        return DueStep::Fire;
                    }
                    let Some(entry) = self.entry(actor) else {
                        return DueStep::Fire;
                    };
                    let movement = &entry.state.profile.behavior().movement;
                    let Some((direction, next, beside)) = entry.motion.prepared else {
                        return DueStep::Fire;
                    };
                    let Ok(before) = runtime.read_actor_position(actor) else {
                        return DueStep::Fire;
                    };
                    if (!movement.push_items && !movement.push_creatures)
                        || !step_is_current(runtime, &entry.motion, actor, before)
                        || map.view.blocks_solid(next).is_none()
                        || (matches!(entry.motion.goal, MovementGoal::WalkBack { .. })
                            && walk_back_player_in_view(
                                runtime,
                                &near,
                                players,
                                entry.state.profile.is_native(),
                                before.position(),
                            ))
                        || creature_step_duration(
                            runtime,
                            actor,
                            source,
                            ground,
                            cell(next),
                            cadence_now,
                        )
                        .and_then(|duration| duration.checked_mul(step_cost(direction, beside)))
                        .and_then(|duration| cadence_now.checked_after(duration))
                        .is_none()
                    {
                        return DueStep::Fire;
                    }
                    let creatures = movement.push_creatures
                        && runtime.position_occupied_by_other(actor, next) == Ok(true);
                    if !movement.push_items && !creatures {
                        return DueStep::Fire;
                    }
                    let Some(due_us) = entry.motion.due else {
                        return DueStep::Fire;
                    };
                    preparation = Some(MonsterPushStep {
                        actor,
                        due_us,
                        before,
                        direction,
                        next,
                        items: movement.push_items,
                        creatures,
                    });
                    DueStep::Hold
                },
            );
            if preparation.is_some() {
                // Leave the original timer in place until the borrowed Item
                // transaction has prepared this exact step.
                self.step_timers = Some(timers);
                return preparation;
            }
            let Some(actor) = fired else {
                break;
            };
            let Some(entry) = self.entry_mut(actor) else {
                continue;
            };
            let pass = entry.state.pass();
            let motion = &mut entry.motion;
            motion.due = None;
            let Some((step, next, beside)) = motion.prepared.take() else {
                continue;
            };
            let Ok(snapshot) = runtime.read_actor_position(actor) else {
                motion.stop();
                continue;
            };
            if !step_is_current(runtime, motion, actor, snapshot)
                || current.and_then(|map| map.resolved) == Some((actor, false))
                || !current_map.map_or_else(
                    || admits(cells, blocking, None, next),
                    |map| {
                        map.admits_monster(
                            next,
                            MonsterPass {
                                push_items: false,
                                ..pass
                            },
                        )
                    },
                )
            {
                motion.stop();
                continue;
            }
            if runtime.position_occupied_by_other(actor, next) != Ok(false) {
                // A path runs over another actor only where no short detour exists, so a taken
                // step means the target cannot be reached (CREATURE-AI-0 §4.3 item 2). Without
                // this the creature would hold the same target beside one it can attack.
                let unreachable = motion.route.is_some() && motion.goal.target().is_some();
                motion.stop();
                entry.state.unreachable |= unreachable;
                continue;
            }
            // Crystal monster.cpp:1604-1612 checks for returning players on every
            // walk-back step. The movement cadence can fire between two thinks.
            if matches!(motion.goal, MovementGoal::WalkBack { .. })
                && walk_back_player_in_view(
                    runtime,
                    &near,
                    players,
                    entry.state.profile.is_native(),
                    snapshot.position(),
                )
            {
                motion.stop();
                entry.due_us = Some(entry.due_us.map_or(now, |due| due.min(now)));
                continue;
            }
            // Preflight the next cadence before publishing a position at an exhausted clock.
            let duration =
                creature_step_duration(runtime, actor, source, ground, cell(next), cadence_now);
            if duration
                .and_then(|duration| duration.checked_mul(step_cost(step, beside)))
                .and_then(|duration| cadence_now.checked_after(duration))
                .is_none()
            {
                motion.stop();
                continue;
            }
            let selection = MovementEngineeringSelection {
                owner_context: snapshot.context(),
                content_scope: cells.scope(),
            };
            let moved = match current_map {
                Some(map) => map.step_with(runtime, cells, actor, snapshot, step, pass),
                None => step_cardinal(
                    &mut runtime.borrow_movement_position(),
                    actor,
                    snapshot,
                    &selection,
                    cells.index(),
                    step,
                ),
            };
            if moved.is_err() {
                motion.stop();
                continue;
            }
            if let (Ok(after), Some(duration)) = (
                moved.as_ref(),
                duration.and_then(|duration| duration.checked_mul(step_cost(step, beside))),
            ) {
                runtime.record_walk(actor, *after, duration);
            }
            motion.last_step_cost = step.pacing_cost();
            // Crystal201189f game.cpp `internalMoveCreature`: east/west wins on a diagonal.
            entry.state.read_physical_facing(Some(step.facing()));
            motion.expected = moved.ok();
            if motion.route.is_some() {
                motion.cursor += 1;
            }
            motion.step_sequence = motion.step_sequence.saturating_add(1);
            if let MovementGoal::WalkBack { spawn } = motion.goal
                && (walk_back_player_in_view(
                    runtime,
                    &near,
                    players,
                    entry.state.profile.is_native(),
                    next,
                ) || spawn == next)
            {
                motion.stop();
                // The next think owns the idle transition and its damage reset.
                entry.due_us = Some(entry.due_us.map_or(now, |due| due.min(now)));
            }
        }
        for key in self.entries.open() {
            let Some(entry) = self.entries.get_mut(&key) else {
                continue;
            };
            let actor = entry.state.actor;
            let motion = &mut entry.motion;
            if motion.due.is_some() || matches!(motion.goal, MovementGoal::Stand) {
                continue;
            }
            let asked = motion
                .route_asked
                .take()
                .map(|asked| {
                    oteryn_simulation_determinism::SemanticTimeMicros::from_micros(asked.min(now))
                })
                .unwrap_or(cadence_now);
            let Ok(snapshot) = runtime.read_actor_position(actor) else {
                motion.stop();
                continue;
            };
            let at = snapshot.position();
            if !motion.target_is_current(runtime) {
                motion.stop();
                continue;
            }
            if !motion.keep_following(runtime, at, now) {
                motion.stop();
                continue;
            }
            if let Some((target, _)) = motion.goal.target() {
                let Ok(position) = runtime.read_actor_position(target) else {
                    motion.stop();
                    continue;
                };
                let target_at = position.position();
                if target_at.floor != at.floor {
                    motion.stop();
                    continue;
                }
                motion.goal = match motion.goal {
                    MovementGoal::Chase { .. } => MovementGoal::Chase {
                        actor: target,
                        at: target_at,
                    },
                    MovementGoal::KeepDistance { distance, .. } => MovementGoal::KeepDistance {
                        actor: target,
                        at: target_at,
                        distance,
                    },
                    MovementGoal::Flee { .. } => MovementGoal::Flee {
                        actor: target,
                        at: target_at,
                    },
                    other => other,
                };
            }
            if let Some(route) = &motion.route
                && route
                    .revalidate(super::creature_paths::provenance(runtime, actor, motion))
                    .is_err()
            {
                motion.stop();
                continue;
            }
            let movement = &entry.state.profile.behavior().movement;
            let pass = entry.state.pass();
            let near = motion.near.evaluate(at, motion.goal);
            let goal_target = motion.goal.dance().unwrap_or(motion.goal).target();
            let Some(step) = motion.choose_step(
                actor,
                at,
                entry.state.profile.targeting().static_attack_chance_ppm,
                |from| {
                    goal_target
                        .is_none_or(|(_, target)| sight(cells, blocking, current_map, from, target))
                },
                root,
                |next| {
                    let terrain_admits = match current {
                        Some(map) => map.view.admits_monster(next, pass),
                        None => admits(cells, blocking, None, next),
                    };
                    terrain_admits
                        && match runtime.position_occupied_by_other(actor, next) {
                            Ok(false) => true,
                            Ok(true) if movement.push_creatures => current.is_some_and(|map| {
                                runtime.positioned_creatures_at(next).into_iter().any(
                                    |(other, _)| {
                                        other != actor
                                            && runtime.monster_is_pushable(map.content, other)
                                    },
                                )
                            }),
                            _ => false,
                        }
                },
            ) else {
                // Budget-waiting requests keep their goal/path and hold without retrying a search.
                if motion.pending.is_none() {
                    motion.stop();
                }
                continue;
            };
            let Some(next) = destination(at, step) else {
                motion.stop();
                continue;
            };
            let base =
                creature_step_duration(runtime, actor, source, ground, cell(next), cadence_now);
            // Crystal201189f creature.cpp:88-99,1514-1521: the wait carries the
            // cost of the diagonal step just taken.
            let Some(duration) = base
                .and_then(|duration| duration.checked_mul(if near { 2 } else { 1 }))
                .and_then(|duration| duration.checked_mul(motion.last_step_cost))
            else {
                motion.stop();
                continue;
            };
            let duration = match motion.goal {
                MovementGoal::Wander { interval_ms, .. } => {
                    duration.max(std::time::Duration::from_millis(interval_ms))
                }
                _ => duration,
            };
            let Some(due) = asked
                .checked_after(duration)
                .map(|deadline| deadline.get().max(now))
            else {
                motion.stop();
                continue;
            };
            let Ok(stamp) = runtime.issue_owner_work() else {
                motion.stop();
                continue;
            };
            let Ok(fence) = runtime.owner_fence() else {
                motion.stop();
                continue;
            };
            if timers.schedule(fence, stamp, actor, due) {
                motion.expected = Some(snapshot);
                motion.target_snapshot = motion.goal.target().and_then(|(target, _)| {
                    runtime
                        .read_actor_position(target)
                        .ok()
                        .map(|snapshot| (target, snapshot))
                });
                motion.due = Some(due);
                motion.prepared = Some((step, next, near));
            }
        }
        self.step_timers = Some(timers);
        None
    }
}

/// Crystal201189f creature.cpp:1492-1511: the duration of one step. A diagonal step costs
/// three base durations and never also the target-nearby double.
fn step_cost(step: crate::movement::CardinalStep, near: bool) -> u32 {
    if step.is_diagonal() {
        step.pacing_cost()
    } else if near {
        2
    } else {
        1
    }
}

fn step_is_current(
    runtime: &ChannelRuntimeV1,
    motion: &CreatureMotion,
    actor: ExactActorRef,
    snapshot: crate::foundation::MovementPositionSnapshot,
) -> bool {
    motion.content == runtime.content_pin().server_artifact_digest()
        && motion.expected.is_none_or(|expected| expected == snapshot)
        && motion.target_is_current(runtime)
        && motion.goal.target().is_none_or(|(target, at)| {
            runtime
                .read_actor_position(target)
                .is_ok_and(|position| position.position() == at)
        })
        && runtime.native_summon_role(actor) == Ok(None)
}

/// No player moves while an owner fires its steps, so one look at where they stand, taken when
/// the first creature asks, serves every creature that walks back.
fn walk_back_player_in_view(
    runtime: &ChannelRuntimeV1,
    near: &OnceCell<NearPlayers>,
    players: &[TargetCandidate],
    native: bool,
    at: MovementLocalPosition,
) -> bool {
    near.get_or_init(|| {
        NearPlayers::new(players.iter().filter_map(|player| {
            let position = runtime.read_actor_position(player.actor).ok()?.position();
            Some(TargetCandidate {
                position,
                ..*player
            })
        }))
    })
    .any_perceived(native, at)
}
