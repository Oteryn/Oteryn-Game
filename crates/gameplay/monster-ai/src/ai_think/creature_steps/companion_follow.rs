//! The walk of the creatures a player owns: to the creature they attack, else to their master.
use super::*;
use crate::movement::path_search::chebyshev;

/// Crystal monster.cpp:2723-2737 `getPathSearchParams`: a follower stops two tiles from its
/// master, an attacker at its own target distance. A summon never steps back from its target.
const MASTER_WITHIN: u16 = 2;

impl CreatureMotion {
    /// Whether a follower is as near to its lead as it walks.
    pub(super) fn follows_closely(&self, at: MovementLocalPosition) -> bool {
        matches!(self.goal, MovementGoal::Follow { at: lead, within, .. }
            if chebyshev(at, lead) <= i64::from(within))
    }

    /// Looks where the lead of a follower stands before the next step is chosen. A lead that
    /// moved gives the way to a new search; the goal holds. `false` where there is nobody to
    /// follow on this floor. Other goals pass.
    pub(super) fn keep_following(
        &mut self,
        runtime: &ChannelRuntimeV1,
        at: MovementLocalPosition,
        now: u64,
    ) -> bool {
        let MovementGoal::Follow {
            actor,
            at: known,
            within,
            attacks,
        } = self.goal
        else {
            return true;
        };
        let Ok(lead) = runtime.read_actor_position(actor) else {
            return false;
        };
        let lead = lead.position();
        if lead.floor != at.floor {
            return false;
        }
        // A search under way answers for the place it was asked about.
        if self.pending.is_none() && lead != known {
            self.goal = MovementGoal::Follow {
                actor,
                at: lead,
                within,
                attacks,
            };
            if !self.follows_closely(at) {
                self.route = None;
                self.pending = Some(now);
            }
        }
        true
    }
}

impl CreatureAiTable {
    /// The companion was put elsewhere: its way there is void.
    pub fn companion_moved(&mut self, actor: ExactActorRef) {
        if let Some(entry) = self.entry_mut(actor) {
            entry.motion.stop();
        }
    }

    /// Starts and ends the walks of the Channel's companions by their orders. It reads them and
    /// their leads, no other creature.
    pub(super) fn follow_orders(
        &mut self,
        runtime: &ChannelRuntimeV1,
        navigation: [u8; 32],
        now: u64,
    ) {
        let content = runtime.content_pin().server_artifact_digest();
        for actor in self.companions.actors() {
            let Some(entry) = self.entry(actor) else {
                continue;
            };
            let Some(walk) = entry.state.companion else {
                continue;
            };
            let Ok(at) = runtime.read_actor_position(actor) else {
                continue;
            };
            let at = at.position();
            let attack_within = entry.state.profile.targeting().target_distance_tiles.max(1);
            let place = |lead: ExactActorRef, within, attacks| {
                let position = runtime.read_actor_position(lead).ok()?.position();
                (position.floor == at.floor).then_some((lead, position, within, attacks))
            };
            let lead = walk
                .order
                .attack
                .and_then(|target| place(target, attack_within, true))
                .or_else(|| {
                    walk.order
                        .follow
                        .and_then(|master| place(master, MASTER_WITHIN, false))
                })
                .filter(|_| entry.state.profile.behavior().movement.can_walk);
            let motion = &entry.motion;
            let stands = matches!(motion.goal, MovementGoal::Stand);
            let Some((lead, position, within, attacks)) = lead else {
                if !stands && let Some(entry) = self.entry_mut(actor) {
                    entry.motion.stop();
                }
                continue;
            };
            // The step timer keeps a walk to the same lead up to date.
            if matches!(motion.goal, MovementGoal::Follow { actor, within: held, attacks: fights, .. }
                if actor == lead && held == within && fights == attacks)
                && motion.content == content
                && motion.navigation == navigation
            {
                continue;
            }
            let near = chebyshev(at, position) <= i64::from(within);
            // An attacker at its distance may dance once per think.
            let rests = near && !attacks;
            if stands && (rests || walk.tried == Some(position)) {
                continue;
            }
            let Some(entry) = self.entry_mut(actor) else {
                continue;
            };
            entry.motion.stop();
            if rests {
                continue;
            }
            entry.motion.goal = MovementGoal::Follow {
                actor: lead,
                at: position,
                within,
                attacks,
            };
            entry.motion.content = content;
            entry.motion.navigation = navigation;
            entry.motion.pending = (!near).then_some(now);
            if let Some(walk) = &mut entry.state.companion {
                walk.tried = Some(position);
            }
        }
    }
}
