//! Hunting XP uses the Character's party/damage share and individual bonuses.
//! During a scheduled XP event, individual bonuses use the event-neutral share and add
//! to the event share. Stamina applies last, with one final truncation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidHuntingExperience;

/// Global low-level bonus in 1/1200 units of the kill XP: 100% up to level 2, then down by
/// 2 1/12 percentage points per level to 0% at level 50 (TibiaWiki Experience Point, rev 1161628).
pub fn low_level_bonus_1200ths(level: u32) -> i128 {
    let steps = level.clamp(2, 50) - 2;
    1200 - 25 * i128::from(steps)
}

pub fn hunting_experience(
    share: i64,
    prey_percent: i16,
    xp_boost_percent: i16,
    stamina_minutes: i32,
    premium: bool,
    level: u32,
) -> Result<i64, InvalidHuntingExperience> {
    hunting_experience_at_rate(
        share,
        prey_percent,
        xp_boost_percent,
        stamina_minutes,
        premium,
        level,
        100,
    )
}

pub fn hunting_experience_at_rate(
    share: i64,
    prey_percent: i16,
    xp_boost_percent: i16,
    stamina_minutes: i32,
    premium: bool,
    level: u32,
    event_xp_rate: u32,
) -> Result<i64, InvalidHuntingExperience> {
    hunting_experience_from_shares(
        share,
        (event_xp_rate != 100).then_some((i128::from(share) * i128::from(event_xp_rate), 0)),
        prey_percent,
        xp_boost_percent,
        stamina_minutes,
        premium,
        level,
    )
}

/// Award from already rounded shares when the event rate was applied before splitting XP.
/// `world_bonus` is the independently rounded world bonus on the neutral share.
pub fn hunting_experience_for_shares(
    event_share: i64,
    (event_neutral_share, world_bonus): (i64, i64),
    prey_percent: i16,
    xp_boost_percent: i16,
    stamina_minutes: i32,
    premium: bool,
    level: u32,
) -> Result<i64, InvalidHuntingExperience> {
    hunting_experience_from_shares(
        event_neutral_share,
        Some((i128::from(event_share) * 100, world_bonus)),
        prey_percent,
        xp_boost_percent,
        stamina_minutes,
        premium,
        level,
    )
}

fn hunting_experience_from_shares(
    share: i64,
    event: Option<(i128, i64)>,
    prey_percent: i16,
    xp_boost_percent: i16,
    stamina_minutes: i32,
    premium: bool,
    level: u32,
) -> Result<i64, InvalidHuntingExperience> {
    // Winter Update 2026: a Daily Reward boost (10/20/25/50) adds to the Store's 50.
    if !matches!(xp_boost_percent, 0 | 10 | 20 | 25 | 50 | 60 | 70 | 75 | 100)
        || share < 0
        || event.is_some_and(|(event_share, world_bonus)| event_share < 0 || world_bonus < 0)
        || !(0..=100).contains(&prey_percent)
        || !(0..=2520).contains(&stamina_minutes)
    {
        return Err(InvalidHuntingExperience);
    }
    // Owner C15 adopts Global single final truncation for all modifiers. Crystal 201189f
    // data/events/scripts/player.lua:523 ceils Prey first; :627 combines the remaining factors.
    let share = i128::from(share);
    let prey = i128::from(prey_percent);
    let boost = i128::from(xp_boost_percent);
    let low_level = low_level_bonus_1200ths(level);
    let ordinary_numerator = share * (100 + prey) * (1200 + 12 * boost + low_level);
    let event_delta = event.map_or(0, |(event_share, world_bonus)| {
        (event_share - share * 100 + i128::from(world_bonus) * 100) * 1200
    });
    let numerator = ordinary_numerator + event_delta;
    let (stamina_numerator, stamina_denominator) = if stamina_minutes == 0 {
        (0, 1)
    } else if stamina_minutes <= 840 {
        (1, 2)
    } else if stamina_minutes > 2340 && premium {
        (3, 2)
    } else {
        (1, 1)
    };
    let award = numerator * stamina_numerator / (100 * 1200 * stamina_denominator);
    i64::try_from(award).map_err(|_| InvalidHuntingExperience)
}

#[cfg(test)]
#[path = "hunting_experience_tests.rs"]
mod tests;
