use super::TestResult;
use crate::domain::condition::ConflictKey;
use crate::spell::Vocation;
use crate::spell::actor_conditions::{eat_food, tick};
use crate::spell::cast::{CharacterCastFacts, PlayerSpellState};
use oteryn_gameplay_foundation::foundation::condition::TickFacts;

fn player(vocation: Vocation) -> TestResult<PlayerSpellState> {
    let mut state = PlayerSpellState::new(
        CharacterCastFacts {
            vocation,
            level: 100,
            magic_level: 10,
            max_health: 1000,
            max_mana: 500,
            max_soul: 100,
        },
        0,
        0,
    )
    .ok_or("player")?;
    state.restore_saved_vitals(100, 100);
    Ok(state)
}

#[test]
fn f_c09_vocation_tiers_credit_exact_fed_and_hungry_pulses() -> TestResult {
    // https://tibia.fandom.com/wiki/Regeneration documents the vocation and promotion
    // floors. Oteryn's percentage credits and 3/5 s fed, 4/6 s hungry periods are
    // REGEN-PCT-4 and FOOD-REGEN-1. These goldens use 1,000 max HP and 500 max MP.
    use Vocation::*;
    for (vocation, active, lapsed) in [
        (None, (1000, 2000), (1000, 2000)),
        (Druid, (800, 2000), (800, 2000)),
        (ElderDruid, (1000, 3000), (800, 2000)),
        (Sorcerer, (800, 2000), (800, 2000)),
        (MasterSorcerer, (1000, 3000), (800, 2000)),
        (Knight, (1000, 1000), (1000, 1000)),
        (EliteKnight, (1500, 1000), (1000, 1000)),
        (Paladin, (800, 1500), (800, 1500)),
        (RoyalPaladin, (1000, 2000), (800, 1500)),
        (Monk, (800, 1500), (800, 1500)),
        (ExaltedMonk, (1000, 2000), (800, 1500)),
    ] {
        for (premium, (hp, mp)) in [(true, active), (false, lapsed)] {
            let mut state = player(vocation)?;
            if premium {
                state
                    .apply_owner_premium_transition(true, Some(u64::MAX))
                    .map_err(super::debug)?;
            }
            eat_food(&mut state, 6, 0).map_err(super::debug)?;
            for (second, (hp_pulses, mp_pulses)) in [
                (0, 0),
                (0, 0),
                (1, 0),
                (1, 0),
                (1, 1),
                (2, 1),
                (2, 1),
                (2, 1),
                (2, 1),
                (3, 1),
                (3, 2),
                (3, 2),
                (3, 2),
                (4, 2),
                (4, 2),
                (4, 2),
                (4, 3),
                (5, 3),
            ]
            .into_iter()
            .enumerate()
            {
                let second = second as u64 + 1;
                tick(&mut state, second * 1000, TickFacts::default()).map_err(super::debug)?;
                let vitals = state.vitals();
                assert_eq!(
                    (vitals.health, vitals.mana),
                    (100 + hp_pulses * hp / 1000, 100 + mp_pulses * mp / 1000),
                    "{vocation:?} premium={premium}, second {second}",
                );
                assert_eq!(
                    state
                        .conditions
                        .active_at(ConflictKey::FoodRegeneration, second * 1_000_000)
                        .is_some(),
                    second < 6,
                    "{vocation:?} food expiry at second {second}",
                );
            }
        }
    }
    Ok(())
}

#[test]
fn f_c09_rest_doubles_rounded_food_credits_and_preserves_expiry() -> TestResult {
    // https://tibia.fandom.com/wiki/Daily_Reward_System#Reward_Streak
    // Tier six doubles both pools. Oteryn applies the multiplier after the ordinary
    // pulse rounds, so Elite Knight's 1.5 HP pays 2 HP then 4 HP.
    let mut state = player(Vocation::EliteKnight)?;
    state
        .apply_owner_premium_transition(true, Some(u64::MAX))
        .map_err(super::debug)?;
    state.set_resting_streak(6);
    eat_food(&mut state, 3, 0).map_err(super::debug)?;
    eat_food(&mut state, 3, 0).map_err(super::debug)?;
    let pz = TickFacts {
        in_protection_zone: true,
        ..TickFacts::default()
    };
    for (second, expected) in [
        (100, 100),
        (100, 100),
        (102, 100),
        (102, 100),
        (102, 102),
        (106, 102),
        (106, 102),
        (106, 102),
        (106, 102),
        (108, 102),
        (108, 104),
    ]
    .into_iter()
    .enumerate()
    {
        let second = second as u64 + 1;
        tick(&mut state, second * 1000, pz).map_err(super::debug)?;
        let vitals = state.vitals();
        assert_eq!((vitals.health, vitals.mana), expected, "second {second}");
        assert_eq!(
            state
                .conditions
                .active_at(ConflictKey::FoodRegeneration, second * 1_000_000)
                .is_some(),
            second < 6
        );
    }
    Ok(())
}

#[test]
fn f_c09_food_extends_to_one_second_below_cap_and_refuses_the_cap() -> TestResult {
    // https://tibia.fandom.com/wiki/Regeneration records the 20-minute stomach limit.
    // FOOD-REGEN-1 refuses a serving that reaches the limit.
    let mut state = player(Vocation::Knight)?;
    eat_food(&mut state, 1198, 0).map_err(super::debug)?;
    eat_food(&mut state, 1, 0).map_err(super::debug)?;
    assert_eq!(state.bed_rest_snapshot(0)[1], 1_199_000);
    let below_cap = state.clone();
    assert!(eat_food(&mut state, 1, 0).is_err());
    assert_eq!(state, below_cap);
    tick(&mut state, 1000, TickFacts::default()).map_err(super::debug)?;
    eat_food(&mut state, 1, 1000).map_err(super::debug)?;
    assert_eq!(state.bed_rest_snapshot(1_000_000)[1], 1_199_000);
    Ok(())
}
