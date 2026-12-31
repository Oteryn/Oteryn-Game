//! Evaluate one local goal or consume one immutable route waypoint at a step deadline.
use super::*;
use crate::ai_think::{ThinkOccurrence, profile_schedule::decision_occurrence};
use oteryn_simulation_determinism::deterministic_decision_u64;

impl CreatureMotion {
    pub(super) fn choose_step(
        &mut self,
        actor: ExactActorRef,
        at: MovementLocalPosition,
        static_chance: u32,
        sight_from: impl Fn(MovementLocalPosition) -> bool,
        root: &GameplayDecisionRoot,
        admits: impl Fn(MovementLocalPosition) -> bool,
    ) -> Option<crate::movement::CardinalStep> {
        let sight_clear = sight_from(at);
        let dance = self.goal.dance();
        let at_distance = matches!(dance, Some(MovementGoal::KeepDistance { at: target, distance, .. })
            if crate::movement::path_search::chebyshev(at, target) == i64::from(distance));
        let purpose = match self.goal {
            MovementGoal::Wander { .. } => Some("AI_WANDER"),
            MovementGoal::Chase { at: target, .. }
                if crate::movement::path_search::chebyshev(at, target) == 1 =>
            {
                Some("AI_DANCE")
            }
            _ if at_distance => Some("AI_DANCE"),
            MovementGoal::KeepDistance {
                at: target,
                distance,
                ..
            } if crate::movement::path_search::chebyshev(at, target) < i64::from(distance) => {
                Some("AI_DISTANCE")
            }
            _ => None,
        };
        let draw = match purpose {
            Some(purpose) => deterministic_decision_u64(
                root,
                decision_occurrence(ThinkOccurrence {
                    actor,
                    sequence: self.seen_think,
                }),
                purpose,
                self.step_sequence,
            )
            .ok()?,
            None => 0,
        };
        // A follower that is at its distance dances with or without sight; a wild creature
        // without sight searches a way to it first.
        if let Some(dance) = dance
            && at_distance
            && (sight_clear || matches!(self.goal, MovementGoal::Follow { .. }))
        {
            self.route = None;
            return dance.dance_step(at, static_chance, draw, sight_from, admits);
        }
        if (!matches!(self.goal, MovementGoal::KeepDistance { .. }) || sight_clear)
            && let Some(step) = self.goal.local_step(at, static_chance, draw, &admits)
        {
            self.route = None;
            return Some(step);
        }
        // Crystal201189f `Creature::goToFollowCreature`: with sight the way never leads nearer.
        if self.follows_closely(at)
            || matches!(self.goal, MovementGoal::KeepDistance { at: target, distance, .. }
                if sight_clear
                    && crate::movement::path_search::chebyshev(at, target) < i64::from(distance))
            || matches!(self.goal, MovementGoal::Chase { at: target, .. } if crate::movement::path_search::chebyshev(at, target) <= 1)
            || !matches!(
                self.goal,
                MovementGoal::Chase { .. }
                    | MovementGoal::KeepDistance { .. }
                    | MovementGoal::Follow { .. }
                    | MovementGoal::WalkBack { .. }
            )
        {
            return None;
        }
        if self.expected.map(|snapshot| snapshot.position()) != Some(at) {
            self.route = None;
        }
        let node = self.route.as_ref()?.steps().get(self.cursor)?.node();
        crate::ai_think::movement_goal::route_step(node)
    }
}
