//! CREATURE-MOVE-1 §1.5. Thinks select goals; only the step deadline evaluates a move.
use crate::foundation::{ExactActorRef, MovementLocalPosition};
use crate::movement::{
    CardinalStep,
    path_search::{chebyshev, delta},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MovementGoal {
    Stand,
    Chase {
        actor: ExactActorRef,
        at: MovementLocalPosition,
    },
    KeepDistance {
        actor: ExactActorRef,
        at: MovementLocalPosition,
        distance: u16,
    },
    Flee {
        actor: ExactActorRef,
        at: MovementLocalPosition,
    },
    /// Walk to within `within` tiles of `actor`, which stood at `at`. Unlike a chase, a step
    /// of the actor changes the way and not the goal. One that `attacks` the actor dances there.
    Follow {
        actor: ExactActorRef,
        at: MovementLocalPosition,
        within: u16,
        attacks: bool,
    },
    Wander {
        anchor: MovementLocalPosition,
        radius: u16,
        interval_ms: u64,
    },
    WalkBack {
        spawn: MovementLocalPosition,
    },
}

/// Crystal201189f `configmanager.cpp:294` `deSpawnRadius`.
const DESPAWN_RADIUS: u16 = 50;
/// Crystal201189f `monster.cpp:1588` `doRandomStep`.
const RANDOM_STEP_MILLIS: u64 = 1_000;

pub(crate) const CARDINALS: [CardinalStep; 4] = [
    CardinalStep::North,
    CardinalStep::East,
    CardinalStep::South,
    CardinalStep::West,
];

/// A retained route node is the index of its step here: cardinals, then diagonals.
pub(crate) const STEPS: [CardinalStep; 8] = [
    CardinalStep::North,
    CardinalStep::East,
    CardinalStep::South,
    CardinalStep::West,
    CardinalStep::NorthEast,
    CardinalStep::SouthEast,
    CardinalStep::SouthWest,
    CardinalStep::NorthWest,
];

pub(crate) fn route_node(step: CardinalStep) -> Option<u64> {
    (0..)
        .zip(STEPS)
        .find(|(_, s)| *s == step)
        .map(|(node, _)| node)
}

pub(crate) fn route_step(node: u64) -> Option<CardinalStep> {
    STEPS.get(usize::try_from(node).ok()?).copied()
}

pub(crate) fn destination(
    at: MovementLocalPosition,
    step: CardinalStep,
) -> Option<MovementLocalPosition> {
    let (dx, dy) = delta(step);
    Some(MovementLocalPosition {
        x: at.x.checked_add(dx)?,
        y: at.y.checked_add(dy)?,
        floor: at.floor,
    })
}

impl MovementGoal {
    pub(crate) fn target(self) -> Option<(ExactActorRef, MovementLocalPosition)> {
        match self {
            Self::Chase { actor, at }
            | Self::KeepDistance { actor, at, .. }
            | Self::Flee { actor, at } => Some((actor, at)),
            _ => None,
        }
    }

    /// The dance of a creature that keeps `distance` tiles from what it attacks, if this is one.
    pub(crate) fn dance(self) -> Option<Self> {
        match self {
            Self::Follow {
                actor,
                at,
                within,
                attacks: true,
            } => Some(Self::KeepDistance {
                actor,
                at,
                distance: within,
            }),
            Self::KeepDistance { .. } => Some(self),
            _ => None,
        }
    }

    /// Crystal201189f `monster.cpp:1646-1649,1686-1774` `getDanceStep`: a ranged creature at
    /// its distance steps sideways unless it holds still on its static-attack draw. A step
    /// keeps the distance, never crosses to the other side of the target, and keeps sight for
    /// an attack that has it now.
    pub(crate) fn dance_step(
        self,
        position: MovementLocalPosition,
        static_chance: u32,
        draw: u64,
        attacks_from: impl Fn(MovementLocalPosition) -> bool,
        admits: impl Fn(MovementLocalPosition) -> bool,
    ) -> Option<CardinalStep> {
        let Self::KeepDistance { at, distance, .. } = self else {
            return None;
        };
        let wanted = i64::from(distance);
        if chebyshev(position, at) != wanted || draw % 1_000_000 < u64::from(static_chance) {
            return None;
        }
        let attacks_now = attacks_from(position);
        let dx = i64::from(position.x) - i64::from(at.x);
        let dy = i64::from(position.y) - i64::from(at.y);
        let steps: Vec<_> = CARDINALS
            .into_iter()
            .filter(|step| {
                let same_side = match step {
                    CardinalStep::North => dy >= 0,
                    CardinalStep::South => dy <= 0,
                    CardinalStep::East => dx <= 0,
                    CardinalStep::West => dx >= 0,
                    _ => false,
                };
                same_side
                    && destination(position, *step).is_some_and(|next| {
                        chebyshev(next, at) == wanted
                            && admits(next)
                            && (!attacks_now || attacks_from(next))
                    })
            })
            .collect();
        let index = (draw / 1_000_000).checked_rem(u64::try_from(steps.len()).ok()?)?;
        steps.get(usize::try_from(index).ok()?).copied()
    }

    pub(crate) fn local_step(
        self,
        position: MovementLocalPosition,
        static_chance: u32,
        draw: u64,
        admits: impl Fn(MovementLocalPosition) -> bool,
    ) -> Option<CardinalStep> {
        let candidates = || {
            CARDINALS.into_iter().filter_map(|step| {
                let next = destination(position, step)?;
                admits(next).then_some((step, next))
            })
        };
        match self {
            Self::Chase { at, .. } if chebyshev(position, at) == 1 => {
                if draw % 1_000_000 < u64::from(static_chance) {
                    return None;
                }
                let steps: Vec<_> = candidates()
                    .filter(|(_, next)| chebyshev(*next, at) == 1)
                    .collect();
                let index = usize::try_from(draw / 1_000_000 % 4).ok()?;
                (0..4)
                    .map(|offset| CARDINALS[(index + offset) % 4])
                    .find(|step| steps.iter().any(|(candidate, _)| candidate == step))
            }
            Self::KeepDistance { at, distance, .. } => {
                let current = chebyshev(position, at);
                let wanted = i64::from(distance);
                if current == wanted {
                    return None;
                }
                candidates()
                    .filter(|(_, next)| {
                        (chebyshev(*next, at) - wanted).abs() < (current - wanted).abs()
                    })
                    .min_by_key(|(_, next)| (chebyshev(*next, at) - wanted).abs())
                    .map(|(step, _)| step)
            }
            Self::Flee { at, .. } => {
                let current = chebyshev(position, at);
                if current >= 11 {
                    return None;
                }
                candidates()
                    .filter(|(_, next)| chebyshev(*next, at) >= current)
                    .max_by_key(|(step, next)| {
                        (
                            chebyshev(*next, at),
                            std::cmp::Reverse(CARDINALS.iter().position(|s| s == step)),
                        )
                    })
                    .map(|(step, _)| step)
            }
            Self::Wander { anchor, radius, .. } => {
                let step = CARDINALS[usize::try_from(draw % 4).ok()?];
                let next = destination(position, step)?;
                (next.floor == anchor.floor
                    && chebyshev(next, anchor) <= i64::from(radius)
                    && admits(next))
                .then_some(step)
            }
            _ => None,
        }
    }
}

#[derive(Debug, Default)]
pub(crate) struct NearCounter(u8);
impl NearCounter {
    pub(crate) fn evaluate(&mut self, position: MovementLocalPosition, goal: MovementGoal) -> bool {
        match goal {
            MovementGoal::Chase { at, .. } | MovementGoal::KeepDistance { at, .. } => {
                if position.floor == at.floor && chebyshev(position, at) <= 1 {
                    self.0 = self.0.saturating_add(1).min(2);
                } else {
                    self.0 = self.0.saturating_sub(1);
                }
                self.0 > 0
            }
            _ => false,
        }
    }
}

impl super::CreatureAiState {
    pub(super) fn choose_goal(
        &self,
        position: MovementLocalPosition,
        target: Option<(ExactActorRef, MovementLocalPosition)>,
        fleeing: bool,
        attack_distance: u64,
        perceived: bool,
    ) -> MovementGoal {
        if !self.profile.behavior().movement.can_walk {
            MovementGoal::Stand
        } else {
            match target {
                Some((actor, at)) if fleeing => MovementGoal::Flee { actor, at },
                Some((actor, at)) if attack_distance > 1 => MovementGoal::KeepDistance {
                    actor,
                    at,
                    distance: u16::try_from(attack_distance).unwrap_or(u16::MAX),
                },
                Some((actor, at)) => MovementGoal::Chase { actor, at },
                None if !perceived => self
                    .spawn
                    .filter(|spawn| *spawn != position)
                    .map_or(MovementGoal::Stand, |spawn| MovementGoal::WalkBack {
                        spawn,
                    }),
                None => match self.profile.wander() {
                    Some(wander) if wander.interval_ms > 0 => MovementGoal::Wander {
                        anchor: self.anchor,
                        radius: wander.radius_tiles,
                        interval_ms: wander.interval_ms,
                    },
                    // Crystal 201189f8 `monster.cpp:1049-1071,1558-1592`: an awake monster,
                    // hostile or not, that has nobody to follow (a player in a protection
                    // zone, or one it may not attack yet) steps at random, a second or
                    // more apart, inside its despawn radius.
                    _ if !self.is_summon => MovementGoal::Wander {
                        anchor: self.spawn.unwrap_or(self.anchor),
                        radius: DESPAWN_RADIUS,
                        interval_ms: RANDOM_STEP_MILLIS,
                    },
                    _ => MovementGoal::Stand,
                },
            }
        }
    }
}

#[cfg(test)]
mod movement_goal_tests;
