//! Routes searched beside the Channel owner, taken at a later turn of it.
use super::*;
use crate::movement::monster_map::MonsterPass;

/// A finished search with the facts it answers for.
pub(in crate::ai_think) struct PathAnswer {
    pub(in crate::ai_think) actor: ExactActorRef,
    pub(in crate::ai_think) asked_us: u64,
    pub(in crate::ai_think) start: MovementLocalPosition,
    pub(in crate::ai_think) target: MovementLocalPosition,
    pub(in crate::ai_think) exact: bool,
    /// The first tile of the route, and whether nobody stood on it.
    pub(in crate::ai_think) first: Option<(MovementLocalPosition, bool)>,
    pub(in crate::ai_think) route: Option<Vec<crate::movement::CardinalStep>>,
    pub(in crate::ai_think) work: usize,
}

impl CreatureAiTable {
    /// Gives each waiting creature of `order` its answered route, if the creature and the target
    /// still stand where they stood and the first tile is as free as it was. A creature without
    /// such an answer keeps waiting and is asked about again; nothing is searched here. The
    /// shared ledger is charged as if the owner had searched, in the same order.
    pub(super) fn take_planned_routes(
        &mut self,
        runtime: &ChannelRuntimeV1,
        order: &[(u64, u32, ExactActorRef)],
        now: u64,
        budget: &mut ChannelPathBudget,
        player_waiting: bool,
        admits: impl Fn(MovementLocalPosition, MonsterPass) -> bool,
    ) {
        for &(pending, slot, actor) in order {
            let Some(entry) = self.entry(actor) else {
                continue;
            };
            let Some((target, exact)) = entry.motion.goal.searched() else {
                continue;
            };
            // A target that moved ends the goal, as it does at the step that would follow it;
            // the next think chooses again.
            if let Some((followed, at)) = entry.motion.goal.target()
                && runtime
                    .read_actor_position(followed)
                    .is_ok_and(|position| position.position() != at)
            {
                if let Some(entry) = self.entry_mut(actor) {
                    entry.motion.stop();
                }
                continue;
            }
            let pass = entry.state.pass();
            let Some(answer) = self.plans.routes.get(&slot) else {
                continue;
            };
            let fits = answer.actor == actor
                && answer.target == target
                && answer.exact == exact
                && runtime
                    .read_actor_position(actor)
                    .is_ok_and(|position| position.position() == answer.start)
                && answer.first.is_none_or(|(first, free)| {
                    admits(first, pass)
                        && (!free || runtime.position_occupied_by_other(actor, first) == Ok(false))
                });
            if !fits {
                self.plans.routes.remove(&slot);
                continue;
            }
            if !budget.admits(now, false, player_waiting) {
                break;
            }
            let Some(answer) = self.plans.routes.remove(&slot) else {
                continue;
            };
            budget.charge(false, answer.work);
            if let Some(entry) = self.entry_mut(actor) {
                super::creature_paths::install_route(
                    entry,
                    runtime,
                    answer.start,
                    answer.route,
                    answer.work,
                );
                let motion = &mut entry.motion;
                if motion.route.is_some() && motion.due.is_none() {
                    motion.route_asked = Some(answer.asked_us.max(pending));
                }
            }
        }
    }
}
