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

/// The step of one tile along the signs of `dx` and `dy`, if `admits` takes its tile.
fn open_step(
    at: MovementLocalPosition,
    (dx, dy): (i32, i32),
    admits: impl Fn(MovementLocalPosition) -> bool,
) -> Option<CardinalStep> {
    let wanted = (dx.signum(), dy.signum());
    let step = STEPS.into_iter().find(|step| delta(*step) == wanted)?;
    destination(at, step).is_some_and(admits).then_some(step)
}

/// Uniformly one of the open steps, as the donor's shuffled `getRandomStep` and `getDanceStep`.
fn drawn_step(steps: &[CardinalStep], draw: u64) -> Option<CardinalStep> {
    let index = draw.checked_rem(u64::try_from(steps.len()).ok()?)?;
    steps.get(usize::try_from(index).ok()?).copied()
}

/// Crystal201189f `monster.cpp:1776-2266` `getDistanceStep` without flight: a ranged creature
/// that stands too near steps out, past an obstacle sideways, else diagonally. `draw` picks
/// between two steps that are equally good.
fn retreat_step(
    position: MovementLocalPosition,
    at: MovementLocalPosition,
    draw: u64,
    admits: impl Fn(MovementLocalPosition) -> bool,
) -> Option<CardinalStep> {
    let open = |step| open_step(position, step, &admits);
    let either = |a: Option<CardinalStep>, b: Option<CardinalStep>| match (a, b) {
        (Some(a), Some(b)) => Some(if draw.is_multiple_of(2) { a } else { b }),
        (a, b) => a.or(b),
    };
    let dx = position.x.checked_sub(at.x)?;
    let dy = position.y.checked_sub(at.y)?;
    let (out_x, out_y) = (dx.signum(), dy.signum());
    if dx == 0 && dy == 0 {
        let steps: Vec<_> = CARDINALS
            .into_iter()
            .filter(|step| open(delta(*step)).is_some())
            .collect();
        return drawn_step(&steps, draw);
    }
    if dx.unsigned_abs() == dy.unsigned_abs() {
        return either(open((0, out_y)), open((out_x, 0)))
            .or_else(|| open((out_x, out_y)))
            .or_else(|| {
                // Round an obstacle: back along one axis only where the way out beyond is free.
                let across = || open((-out_x, 0)).filter(|_| open((-out_x, out_y)).is_some());
                let along = || open((0, -out_y)).filter(|_| open((out_x, -out_y)).is_some());
                if out_x < 0 && out_y < 0 {
                    along().or_else(across)
                } else {
                    across().or_else(along)
                }
            });
    }
    let vertical = dy.unsigned_abs() > dx.unsigned_abs();
    let (offset, outward) = if vertical { (dx, out_y) } else { (dy, out_x) };
    let turned = |side: i32, out: i32| if vertical { (side, out) } else { (out, side) };
    if let Some(step) = open(turned(0, outward)) {
        return Some(step);
    }
    let low = open(turned(-1, 0));
    let high = open(turned(1, 0));
    let sideways = if offset == 0 {
        either(low, high)
    } else if offset < 0 {
        low
    } else {
        high
    };
    sideways.or_else(|| {
        let low_out = open(turned(-1, outward));
        let high_out = open(turned(1, outward));
        match (low_out, high_out) {
            (None, None) => None,
            (Some(_), Some(_)) => either(low_out, high_out),
            _ => low.or(low_out).or(high).or(high_out),
        }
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
        drawn_step(&steps, draw / 1_000_000)
    }

    pub(crate) fn local_step(
        self,
        position: MovementLocalPosition,
        static_chance: u32,
        draw: u64,
        admits: impl Fn(MovementLocalPosition) -> bool,
    ) -> Option<CardinalStep> {
        let admits = &admits;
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
                    .map(|(step, _)| step)
                    .collect();
                drawn_step(&steps, draw / 1_000_000)
            }
            Self::KeepDistance { at, distance, .. } => {
                let current = chebyshev(position, at);
                let wanted = i64::from(distance);
                if current == wanted {
                    return None;
                }
                if current < wanted {
                    return retreat_step(position, at, draw, admits);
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
                let step = candidates()
                    .filter(|(_, next)| chebyshev(*next, at) >= current)
                    .max_by_key(|(step, next)| {
                        (
                            chebyshev(*next, at),
                            std::cmp::Reverse(CARDINALS.iter().position(|s| s == step)),
                        )
                    });
                if let Some((step, next)) = step
                    && chebyshev(next, at) > current
                {
                    return Some(step);
                }
                // Crystal201189f `monster.cpp:2723-2751` flees by a path that takes diagonals:
                // away from a diagonal opponent before a step along it, else after one.
                let dx = position.x.checked_sub(at.x)?;
                let dy = position.y.checked_sub(at.y)?;
                let outward = || {
                    STEPS.into_iter().find(|step| {
                        step.is_diagonal()
                            && destination(position, *step)
                                .is_some_and(|next| chebyshev(next, at) > current && admits(next))
                    })
                };
                if dx.unsigned_abs() == dy.unsigned_abs() {
                    open_step(position, (dx, dy), &admits).or(step.map(|(step, _)| step))
                } else {
                    step.map(|(step, _)| step).or_else(outward)
                }
            }
            // Crystal201189f `monster.cpp:1669-1684`: any open direction, not one that may be shut.
            Self::Wander { anchor, radius, .. } => {
                let steps: Vec<_> = candidates()
                    .filter(|(_, next)| {
                        next.floor == anchor.floor && chebyshev(*next, anchor) <= i64::from(radius)
                    })
                    .map(|(step, _)| step)
                    .collect();
                drawn_step(&steps, draw)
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
