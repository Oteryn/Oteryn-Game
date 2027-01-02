//! CREATURE-AI-1 §2.1 items 2-4: perception, eligibility and target selection.
//!
//! Perception is VIS-1's interest predicate (`movement/interest.rs` `can_see`) seen from the
//! player: a creature perceives a player whose interest area contains it. There is no second
//! geometry. Candidates are ordered by MOVE-RL-11's canonical key (floor distance, plane
//! Chebyshev distance, identity) and bounded by `AI01-PERCEPTION-CANDIDATES` (64), nearest first
//! beyond it. Selection is a pure function of the candidates and the caller's draws; the think
//! (`ai_think.rs`) owns the draws, the order of selection steps and the target slot.
//!
//! Declared as a child of `ai_think.rs` (see `behaviour_profile.rs`).

use crate::ai::ResourceLimit;
use crate::content::{ProjectV2StrategyWeights, ProjectV2Targeting};
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, MovementLocalPosition};
use crate::movement::interest::{VisibilityPosition, VisibilitySettings};

/// One player the owner offers to a think. `eligible` folds the owner's facts of §2.1 item 3
/// (alive, attackable, not in a protection zone, no re-entry or login protection); `health` and
/// `damage` (the D132 contributor total this player dealt to the creature) feed the strategies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TargetCandidate {
    pub actor: ExactActorRef,
    pub position: MovementLocalPosition,
    pub eligible: bool,
    /// Invisible to a creature that does not sense invisibility.
    pub invisible: bool,
    /// The live World quest disguise suppresses Recifar cult targeting.
    pub recifar_disguise: bool,
    pub health: u64,
    pub damage: u64,
}

/// The four `strategy_weights` strategies, in the order the weight draw walks them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Strategy {
    Nearest,
    LowestHealth,
    MostDamage,
    Random,
}

/// Whether a player at `player` sees a creature at `creature` under the reference view. A
/// source world's native floor sees as the Tibia floor of its negation (`VisibilityPosition`),
/// as in ATTACK-1b's `gameplay_transport::attack::sees`.
#[must_use]
pub fn sees(player: MovementLocalPosition, creature: MovementLocalPosition) -> bool {
    match (
        VisibilityPosition::new(player.x, player.y, player.floor),
        VisibilityPosition::new(creature.x, creature.y, creature.floor),
    ) {
        (Ok(observer), Ok(seen)) => VisibilitySettings::REFERENCE.can_see(observer, seen),
        _ => false,
    }
}

/// Pinned Creature::canSee: a symmetric eleven-tile viewport from the
/// monster, independently of the client's reference viewport.
#[must_use]
pub fn sees_native(creature: MovementLocalPosition, player: MovementLocalPosition) -> bool {
    match (
        VisibilityPosition::new(creature.x, creature.y, creature.floor),
        VisibilityPosition::new(player.x, player.y, player.floor),
        VisibilitySettings::new(23, 23),
    ) {
        (Ok(observer), Ok(target), Ok(view)) => view.can_see(observer, target),
        _ => false,
    }
}
pub(super) fn perceives(
    native: bool,
    creature: MovementLocalPosition,
    player: MovementLocalPosition,
) -> bool {
    if native {
        sees_native(creature, player)
    } else {
        sees(player, creature)
    }
}

/// Plane Chebyshev distance, ignoring floors.
#[must_use]
pub fn plane_distance(from: MovementLocalPosition, to: MovementLocalPosition) -> u64 {
    let dx = (i64::from(to.x) - i64::from(from.x)).unsigned_abs();
    let dy = (i64::from(to.y) - i64::from(from.y)).unsigned_abs();
    dx.max(dy)
}

/// MOVE-RL-11's canonical key from `origin`.
fn canonical_key(
    origin: MovementLocalPosition,
    candidate: &TargetCandidate,
) -> (u16, u64, [u8; 16]) {
    (
        origin.floor.abs_diff(candidate.position.floor),
        plane_distance(origin, candidate.position),
        candidate.actor.placement_identity(),
    )
}

/// §2.1 item 2: the players that perceive `creature`, canonically ordered, at most 64.
#[must_use]
pub fn perceive(
    creature: MovementLocalPosition,
    players: &[TargetCandidate],
) -> Vec<TargetCandidate> {
    perceive_mode(false, creature, players)
}
pub(super) fn perceive_mode(
    native: bool,
    creature: MovementLocalPosition,
    players: &[TargetCandidate],
) -> Vec<TargetCandidate> {
    let mut perceived = players
        .iter()
        .filter(|player| perceives(native, creature, player.position))
        .copied()
        .collect::<Vec<_>>();
    // The identity is a hash: once per candidate, not per comparison.
    perceived.sort_by_cached_key(|candidate| canonical_key(creature, candidate));
    perceived.truncate(ResourceLimit::PerceptionCandidates.maximum());
    perceived
}

/// §2.1 item 3: an invisible player is eligible only to a creature that senses invisibility.
#[must_use]
pub fn is_eligible(
    targeting: &ProjectV2Targeting,
    creature: MovementLocalPosition,
    candidate: &TargetCandidate,
) -> bool {
    targeting.hostile && is_followable(targeting, creature, candidate)
}

/// Crystal 201189f8 `monster.cpp:1010-1030`: a passive creature follows, or flees from, whom a
/// hostile one would attack.
pub(super) fn is_followable(
    targeting: &ProjectV2Targeting,
    creature: MovementLocalPosition,
    candidate: &TargetCandidate,
) -> bool {
    targeting.can_target
        && candidate.eligible
        && (!candidate.invisible || targeting.sense_invisible)
        && candidate.position.floor == creature.floor
}

/// The strategy a `draw` selects by weight, walking nearest, lowest health, most damage, random.
/// No weights, or all zero, is nearest.
#[must_use]
pub fn pick_strategy(weights: Option<ProjectV2StrategyWeights>, draw: u64) -> Strategy {
    let Some(weights) = weights else {
        return Strategy::Nearest;
    };
    let ordered = [
        (Strategy::Nearest, weights.nearest),
        (Strategy::LowestHealth, weights.health),
        (Strategy::MostDamage, weights.damage),
        (Strategy::Random, weights.random),
    ];
    let total = ordered
        .iter()
        .map(|(_, weight)| u64::from(*weight))
        .sum::<u64>();
    if total == 0 {
        return Strategy::Nearest;
    }
    let mut point = draw % total;
    for (strategy, weight) in ordered {
        let weight = u64::from(weight);
        if point < weight {
            return strategy;
        }
        point -= weight;
    }
    Strategy::Nearest
}

/// Selects one of `eligible` (canonically ordered) by `strategy`. Ties break by Chebyshev
/// distance, then the canonical order; `random_draw` indexes the canonical order.
#[must_use]
pub fn select(
    strategy: Strategy,
    creature: MovementLocalPosition,
    eligible: &[TargetCandidate],
    random_draw: u64,
) -> Option<ExactActorRef> {
    let ranked = eligible.iter().enumerate().map(|(order, candidate)| {
        (
            order,
            plane_distance(creature, candidate.position),
            candidate,
        )
    });
    let chosen = match strategy {
        Strategy::Nearest => ranked.min_by_key(|(order, distance, _)| (*distance, *order)),
        Strategy::LowestHealth => {
            ranked.min_by_key(|(order, distance, candidate)| (candidate.health, *distance, *order))
        }
        Strategy::MostDamage => ranked.min_by_key(|(order, distance, candidate)| {
            (std::cmp::Reverse(candidate.damage), *distance, *order)
        }),
        Strategy::Random => {
            let count = u64::try_from(eligible.len()).ok()?;
            if count == 0 {
                return None;
            }
            let index = usize::try_from(random_draw % count).ok()?;
            return eligible.get(index).map(|candidate| candidate.actor);
        }
    };
    chosen.map(|(_, _, candidate)| candidate.actor)
}

/// Crystal monster.cpp:771-789 uses a fixed percentile draw; any remainder is random.
/// Unlike normalized legacy weights, an explicit all-zero native block therefore is random.
#[must_use]
pub fn pick_native_strategy(weights: Option<ProjectV2StrategyWeights>, draw: u64) -> Strategy {
    let Some(weights) = weights else {
        return Strategy::Nearest;
    };
    let point = draw % 100;
    let nearest = u64::from(weights.nearest);
    let health = nearest + u64::from(weights.health);
    let damage = health + u64::from(weights.damage);
    if point < nearest {
        Strategy::Nearest
    } else if point < health {
        Strategy::LowestHealth
    } else if point < damage {
        Strategy::MostDamage
    } else {
        Strategy::Random
    }
}

/// Crystal monster.cpp:876-895 starts the damage comparison at the second candidate.
/// Preserve that source behavior: the first remains the fallback, but its damage is not
/// considered when a later candidate has a positive contribution.
#[must_use]
pub fn select_native(
    strategy: Strategy,
    creature: MovementLocalPosition,
    eligible: &[TargetCandidate],
    random_draw: u64,
) -> Option<ExactActorRef> {
    if strategy != Strategy::MostDamage {
        return select(strategy, creature, eligible, random_draw);
    }
    let mut chosen = eligible.first()?;
    let mut most_damage = 0;
    for candidate in eligible.iter().skip(1) {
        if candidate.damage > most_damage {
            chosen = candidate;
            most_damage = candidate.damage;
        }
    }
    Some(chosen.actor)
}

/// Cult members that patrol the native Recifar ruins.
pub fn recifar_cult_member(creature: &str) -> bool {
    RECIFAR_CULT
        .as_ref()
        .is_ok_and(|data| data.keys.iter().any(|key| key == creature))
}

/// Native damage strategy reads the existing exact-creature contribution owner. A session
/// or character lease that no longer binds the perceived actor never transfers its damage.
pub(super) fn with_current_damage(
    runtime: &mut ChannelRuntimeV1,
    creature: ExactActorRef,
    position: MovementLocalPosition,
    players: &[TargetCandidate],
    native: bool,
) -> Option<Vec<TargetCandidate>> {
    let shares = runtime
        .borrow_combat_death()
        .current_session_damage_shares(creature)
        .ok()?;
    let members_neutral = players.iter().any(|player| player.recifar_disguise)
        && runtime
            .companion_snapshot(creature)
            .is_ok_and(|current| recifar_cult_member(&current.state.policy.definition_key));
    // A neutral player must not take a slot in the bounded perception list.
    let present;
    let players = if members_neutral {
        present = players
            .iter()
            .copied()
            .filter(|player| !player.recifar_disguise)
            .collect::<Vec<_>>();
        &present
    } else {
        players
    };
    let mut perceived = perceive_mode(native, position, players);
    for candidate in &mut perceived {
        candidate.damage = shares
            .iter()
            .find_map(|share| {
                let session = share.session?;
                let lease = runtime
                    .bound_attacker_lease(candidate.actor, session)
                    .ok()?;
                (lease.character_id() == share.character
                    && Some(lease.generation()) == share.lease_generation)
                    .then_some(share.total)
            })
            .unwrap_or(0);
    }
    Some(perceived)
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct RecifarCult {
    keys: Vec<String>,
}

static RECIFAR_CULT: std::sync::LazyLock<Result<RecifarCult, serde_json::Error>> =
    std::sync::LazyLock::new(|| {
        serde_json::from_str(include_str!(
            "../../../../../content/creatures/recifar-cult.json"
        ))
    });

#[test]
fn recifar_cult_loads() -> Result<(), &'static serde_json::Error> {
    let data = RECIFAR_CULT.as_ref()?;
    assert!(!data.keys.is_empty());
    assert!(data.keys.iter().all(|key| !key.is_empty()));
    Ok(())
}
