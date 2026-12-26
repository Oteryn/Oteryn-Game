//! Creature movement state and the Channel-owned step timer, independent of the think cadence.
use super::CreatureAiTable;
use super::movement_goal::{MovementGoal, NearCounter, destination};
use super::targeting::TargetCandidate;
use crate::ai::PathProposal;
use crate::content::{LogicalCell, NativeEntryMovementCells};
use crate::foundation::{
    ChannelRuntimeV1, ExactActorRef, MovementLocalPosition, MovementPositionSnapshot,
};
use crate::map::floor::CellBlocker;
use crate::movement::path_budget::ChannelPathBudget;
use crate::movement::speed::{CurrentCreatureSpeedReader, GroundSpeedSource};
use oteryn_simulation_determinism::GameplayDecisionRoot;

mod companion_follow;
mod creature_current_map;
mod creature_goal_adoption;
mod creature_paths;
mod creature_step_choice;
mod creature_step_timer;
mod planned_route;
pub(super) mod step_lane;

pub(super) use planned_route::PathAnswer;
pub(super) use step_lane::StepLane;

#[derive(Debug)]
pub(super) struct CreatureMotion {
    pub(super) goal: MovementGoal,
    pub(super) near: NearCounter,
    pub(super) seen_think: u64,
    pub(super) step_sequence: u64,
    /// Crystal201189f `lastStepCost`: 3 after a diagonal step, else 1.
    pub(super) last_step_cost: u32,
    pub(super) content: [u8; 32],
    pub(super) navigation: [u8; 32],
    pub(super) pending: Option<u64>,
    /// When the route just taken was asked for: its first step counts from then.
    pub(super) route_asked: Option<u64>,
    pub(super) route: Option<PathProposal>,
    pub(super) cursor: usize,
    pub(super) expected: Option<MovementPositionSnapshot>,
    pub(super) target_snapshot: Option<(ExactActorRef, MovementPositionSnapshot)>,
    pub(super) due: Option<u64>,
    pub(super) prepared: Option<(crate::movement::CardinalStep, MovementLocalPosition, bool)>,
}
impl Default for CreatureMotion {
    fn default() -> Self {
        Self {
            goal: MovementGoal::Stand,
            near: NearCounter::default(),
            seen_think: 0,
            step_sequence: 0,
            last_step_cost: 1,
            content: [0; 32],
            navigation: [0; 32],
            pending: None,
            route_asked: None,
            route: None,
            cursor: 0,
            expected: None,
            target_snapshot: None,
            due: None,
            prepared: None,
        }
    }
}
impl CreatureMotion {
    fn target_is_current(&self, runtime: &ChannelRuntimeV1) -> bool {
        self.target_snapshot
            .is_none_or(|(actor, expected)| runtime.read_actor_position(actor) == Ok(expected))
    }
    fn stop(&mut self) {
        self.goal = MovementGoal::Stand;
        self.pending = None;
        self.route_asked = None;
        self.route = None;
        self.expected = None;
        self.target_snapshot = None;
        self.due = None;
        self.prepared = None;
    }
}

impl CreatureAiTable {
    /// Composes goals, bounded paths and step deadlines under the actual Channel owner.
    /// Think reports never commit movement. `navigation` is the active map revision.
    #[allow(clippy::too_many_arguments)]
    pub fn drive_movement(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        cells: &NativeEntryMovementCells,
        blocking: &dyn CellBlocker,
        navigation: [u8; 32],
        source: &dyn CurrentCreatureSpeedReader,
        ground: &dyn GroundSpeedSource,
        root: &GameplayDecisionRoot,
        players: &[TargetCandidate],
        now: u64,
        budget: &mut ChannelPathBudget,
        player_waiting: bool,
    ) -> Option<u64> {
        runtime.owner_fence().ok()?;
        if cells.scope().world_id != runtime.binding().world_id()
            || cells.scope().generation_digest != runtime.content_pin().server_artifact_digest()
            || navigation != runtime.content_pin().map_revision_digest()
        {
            for key in self.entries.keys() {
                if let Some(entry) = self.entries.get_mut(&key) {
                    entry.motion.stop();
                }
            }
            self.step_timers = None;
            return None;
        }
        self.forget_dead(runtime);
        self.follow_orders(runtime, navigation, now);
        let all = self.entries.keys();
        self.refresh_goals(
            &all, runtime, cells, blocking, None, navigation, now, source,
        );
        if self.plans.on {
            let order = self.waiting_routes();
            budget.declare_creatures(order.len());
            self.take_planned_routes(runtime, &order, now, budget, player_waiting, |at, _| {
                admits(cells, blocking, None, at)
            });
        } else {
            self.drain_creature_paths(runtime, cells, blocking, now, budget, player_waiting);
        }
        let _ = self.fire_steps_through(
            runtime, cells, blocking, None, source, ground, root, players, now, now,
        );
        let mut next = self.entries.first_step(|_| true);
        if self.entries.path_waits() {
            let window = (now / crate::movement::path_budget::PATH_WINDOW_US)
                .checked_add(1)
                .and_then(|window| {
                    window.checked_mul(crate::movement::path_budget::PATH_WINDOW_US)
                });
            if let Some(window) = window {
                next = Some(next.map_or(window, |due| due.min(window)));
            }
        }
        next
    }
}

fn cell(at: MovementLocalPosition) -> LogicalCell {
    LogicalCell {
        x: at.x,
        y: at.y,
        z: i32::from(at.floor),
    }
}

fn admits(
    cells: &NativeEntryMovementCells,
    blocking: &dyn CellBlocker,
    current: Option<&crate::movement::monster_map::MonsterMap>,
    at: MovementLocalPosition,
) -> bool {
    current.map_or_else(
        || crate::movement::relocate::creature_cell_admissible(cells, blocking, at),
        |map| map.admits(at),
    )
}
fn sight(
    cells: &NativeEntryMovementCells,
    blocking: &dyn CellBlocker,
    current: Option<&crate::movement::monster_map::MonsterMap>,
    from: MovementLocalPosition,
    to: MovementLocalPosition,
) -> bool {
    current.map_or_else(
        || crate::movement::relocate::creature_sight_clear(cells, blocking, from, to),
        |map| map.sight(from, to),
    )
}
