//! Fandom Rotten Blood Quest/Spoiler, Gloom Pillars. Select the chain only
//! from live players in this reserved think cohort, using the initial vocation.
use super::{
    AgonyDamage, GLOOM_BASE_DAMAGE, GLOOM_INITIAL_RANGE_TILES, GLOOM_JUMP_DENOMINATOR,
    GLOOM_JUMP_NUMERATOR, GLOOM_JUMP_RANGE_TILES, RoomTarget, RottenBloodEncounterOwner,
    RottenBloodEvent, RottenBloodRefusal,
    area_icons::{RottenAreaEffect, RottenAreaPlayer, RottenAreaRefusal},
};
use oteryn_gameplay_content::content::spell_data::Vocation;
use oteryn_gameplay_quests::quest::rotten_blood::{
    GLOOM_CASTER_DAMAGE, GLOOM_CASTER_NUMERATOR, GLOOM_MAX_TARGETS,
};

pub(super) fn profile(vocation: Vocation) -> Option<(u32, u32)> {
    use Vocation::{
        Druid, ElderDruid, EliteKnight, ExaltedMonk, Knight, MasterSorcerer, Monk, Paladin,
        RoyalPaladin, Sorcerer,
    };
    match vocation {
        Knight | EliteKnight | Paladin | RoyalPaladin => {
            Some((GLOOM_BASE_DAMAGE, GLOOM_JUMP_NUMERATOR))
        }
        Sorcerer | MasterSorcerer | Druid | ElderDruid => {
            Some((GLOOM_CASTER_DAMAGE, GLOOM_CASTER_NUMERATOR))
        }
        Vocation::None | Monk | ExaltedMonk => Option::None,
    }
}

pub(super) fn damage(
    targets: &[RoomTarget],
    vocation: Vocation,
) -> Result<Vec<AgonyDamage>, RottenBloodRefusal> {
    if targets.len() > usize::from(GLOOM_MAX_TARGETS) {
        return Err(RottenBloodRefusal::TooManyTargets);
    }
    let (mut amount, numerator) = profile(vocation).ok_or(RottenBloodRefusal::MissingVocation)?;
    let mut result = Vec::with_capacity(targets.len());
    for (index, target) in targets.iter().enumerate() {
        if index > 0 {
            if targets[..index].iter().any(|hit| hit.actor == target.actor) {
                return Err(RottenBloodRefusal::DuplicateTarget);
            }
            if !targets[index - 1]
                .position
                .in_range(target.position, GLOOM_JUMP_RANGE_TILES)
            {
                return Err(RottenBloodRefusal::OutsideChainRange);
            }
            amount = amount
                .checked_mul(numerator)
                .and_then(|n| n.checked_div(GLOOM_JUMP_DENOMINATOR))
                .ok_or(RottenBloodRefusal::DamageOverflow)?;
        }
        result.push(AgonyDamage {
            actor: target.actor,
            amount,
        });
    }
    Ok(result)
}

pub(super) fn chain(
    first: &RottenAreaPlayer<'_>,
    players: &[RottenAreaPlayer<'_>],
    effects: &mut Vec<RottenAreaEffect>,
) -> Result<(), RottenAreaRefusal> {
    let mut previous = first.position;
    let mut targets = vec![RoomTarget {
        actor: first.actor,
        position: previous,
    }];
    let mut radius = GLOOM_INITIAL_RANGE_TILES;
    while targets.len() < usize::from(GLOOM_MAX_TARGETS) {
        let Some(next) = players
            .iter()
            .filter(|p| {
                p.alive
                    && previous.in_range(p.position, radius)
                    && !targets.iter().any(|t| t.actor == p.actor)
            })
            .min_by_key(|p| {
                (
                    p.position
                        .x
                        .abs_diff(previous.x)
                        .max(p.position.y.abs_diff(previous.y)),
                    p.actor,
                )
            })
        else {
            break;
        };
        previous = next.position;
        targets.push(RoomTarget {
            actor: next.actor,
            position: previous,
        });
        radius = GLOOM_JUMP_RANGE_TILES;
    }
    let hits = RottenBloodEncounterOwner
        .dispatch(RottenBloodEvent::GloomChain {
            origin: first.position,
            targets: &targets,
            vocation: first.vocation,
        })
        .map_err(|_| RottenAreaRefusal::InvalidCurrentFacts)?;
    effects.extend(hits.into_iter().map(|hit| RottenAreaEffect::EnergyDamage {
        actor: hit.actor,
        amount: hit.amount,
    }));
    Ok(())
}
