//! Always-on player health/mana regeneration. Food selects the faster clocks;
//! the effective vocation supplies the percentage credited per completed period.
//! Protection zones hold progress without credits for both hungry and fed actors.
use super::Vocation;
use super::cast::PlayerSpellState;
use oteryn_gameplay_domain::domain::condition::ConflictKey;

pub use oteryn_gameplay_progression::regeneration::{
    FOOD_TICK_MS, RegenerationRate, RegenerationState, effective, rate,
};

impl PlayerSpellState {
    /// Advance the local regeneration clock without processing durable conditions.
    pub fn advance_native_regeneration(&mut self, now: u64, in_protection_zone: bool) -> bool {
        let sampled = now - now % 1_000;
        if self
            .regeneration_next_tick_us
            .is_some_and(|due| due > sampled)
            || !self.conditions.accepts_time(now)
        {
            return false;
        }
        let mut next = self.clone();
        let Ok(premium_expired) = next.expire_owner_premium(now) else {
            return false;
        };
        step_due(&mut next, sampled, in_protection_zone);
        // A Premium expiry is a state change of its own.
        let changed = premium_expired || next.vitals() != self.vitals();
        if changed {
            let Some(revision) = self.revision.checked_add(1) else {
                return false;
            };
            next.revision = revision;
        }
        *self = next;
        changed
    }
}

/// Every condition consumer advances the same clock before consuming due conditions.
pub(super) fn step_due(state: &mut PlayerSpellState, now: u64, in_protection_zone: bool) {
    let tick_us = u64::from(FOOD_TICK_MS) * 1_000;
    let first_due = state.regeneration_next_tick_us.unwrap_or(now);
    if first_due > now || first_due == u64::MAX {
        return;
    }
    let due_ticks = (now - first_due) / tick_us + 1;
    // Start at the first deadline whose preceding instant was fed. The food window
    // bounds the work even when the owner wakes long after expiration.
    let key = ConflictKey::FoodRegeneration;
    let first_fed_tick = state.conditions.get(key).map_or(due_ticks, |food| {
        food.started_at()
            .saturating_sub(first_due.saturating_sub(1))
            .div_ceil(tick_us)
    });
    let mut last_tick_was_fed = false;
    for tick in first_fed_tick..due_ticks {
        let due = first_due + tick * tick_us;
        if state
            .conditions
            .active_at(key, due.saturating_sub(1))
            .is_none()
        {
            break;
        }
        credit_native_second(state, in_protection_zone, true);
        last_tick_was_fed = tick == due_ticks - 1;
    }
    // Hungry and equipment regeneration still take one step on an owner turn.
    if !last_tick_was_fed {
        credit_native_second(state, in_protection_zone, false);
    }
    credit_equipment(state, in_protection_zone);
    let on_phase = now.saturating_add(tick_us - (now - first_due) % tick_us);
    state.regeneration_next_tick_us = Some(on_phase.max(now.saturating_add(tick_us / 2)));
}

fn credit_native_second(state: &mut PlayerSpellState, in_protection_zone: bool, fed: bool) {
    if in_protection_zone && state.resting_streak >= 2 {
        for _ in 0..state.seasonal_regeneration_multiplier {
            credit_resting_second(state, state.resting_streak, fed);
        }
    } else if in_protection_zone {
        hold_fed_second(state, fed);
    } else {
        for _ in 0..state.seasonal_regeneration_multiplier {
            credit_second(state, fed);
        }
    }
}

fn credit_equipment(state: &mut PlayerSpellState, in_protection_zone: bool) {
    let mut regeneration = RegenerationState {
        health: state.health,
        mana: state.mana,
        regen_health_ms: state.regen_health_ms,
        regen_mana_ms: state.regen_mana_ms,
        regen_health_carry: state.regen_health_carry,
        regen_mana_carry: state.regen_mana_carry,
    };
    let streak = if state.premium_current {
        state.resting_streak
    } else {
        state.resting_streak.min(3)
    };
    let mut clocks = std::mem::take(&mut state.equipped_regeneration);
    oteryn_gameplay_progression::regeneration::credit_equipment_second(
        &mut regeneration,
        &mut clocks,
        state.facts.max_health,
        state.facts.max_mana,
        in_protection_zone,
        streak,
    );
    state.equipped_regeneration = clocks;
    state.health = regeneration.health;
    state.mana = regeneration.mana;
}

/// Credits one fed tick to a living actor. Dead actors neither accumulate nor gain.
pub fn credit_fed_second(state: &mut PlayerSpellState) {
    apply(
        state,
        |regeneration, vocation, rate, max_health, max_mana| {
            oteryn_gameplay_progression::regeneration::credit_fed_second(
                regeneration,
                vocation,
                rate,
                max_health,
                max_mana,
            );
        },
    );
}

/// Credits the always-on native clock, using the saturation state selected by the condition
/// owner for this occurrence.
pub fn credit_second(state: &mut PlayerSpellState, fed: bool) {
    apply(
        state,
        |regeneration, vocation, rate, max_health, max_mana| {
            oteryn_gameplay_progression::regeneration::credit_second(
                regeneration,
                vocation,
                rate,
                max_health,
                max_mana,
                fed,
            );
        },
    );
}

/// Credit the daily-reward resting-area clocks. The streak unlocks health at two,
/// mana at three, and doubles the credited health/mana amounts at five/six.
fn credit_resting_second(state: &mut PlayerSpellState, streak: u32, fed: bool) {
    // Global: Free accounts keep the health/mana unlocks, but tiers 4-7 need Premium.
    let streak = if state.premium_current {
        streak
    } else {
        streak.min(3)
    };
    if streak < 2 || state.health == 0 {
        return;
    }
    let health_before = state.health;
    let mana_before = (state.mana, state.regen_mana_ms, state.regen_mana_carry);
    credit_second(state, fed);
    if streak < 3 {
        (state.mana, state.regen_mana_ms, state.regen_mana_carry) = mana_before;
        let health = (state.health, state.regen_health_ms);
        hold_fed_second(state, fed);
        (state.health, state.regen_health_ms) = health;
    }
    if streak >= 5 {
        state.health = state
            .health
            .saturating_add(state.health - health_before)
            .min(state.facts.max_health);
    }
    if streak >= 6 {
        state.mana = state
            .mana
            .saturating_add(state.mana - mana_before.0)
            .min(state.facts.max_mana);
    }
}

/// Holds one native tick in a protection zone. The historical helper also serves hungry actors.
pub fn hold_fed_second(state: &mut PlayerSpellState, fed: bool) {
    apply(state, |regeneration, _, mut rate, _, _| {
        use oteryn_gameplay_progression::regeneration::{
            FED_HEALTH_PERIOD_MS, FED_MANA_PERIOD_MS, UNFED_HEALTH_PERIOD_MS, UNFED_MANA_PERIOD_MS,
        };
        (rate.health_period_ms, rate.mana_period_ms) = if fed {
            (FED_HEALTH_PERIOD_MS, FED_MANA_PERIOD_MS)
        } else {
            (UNFED_HEALTH_PERIOD_MS, UNFED_MANA_PERIOD_MS)
        };
        oteryn_gameplay_progression::regeneration::hold_fed_second(regeneration, rate);
    });
}

fn apply(
    state: &mut PlayerSpellState,
    step: impl FnOnce(&mut RegenerationState, Vocation, RegenerationRate, u32, u32),
) {
    let mut regeneration = RegenerationState {
        health: state.health,
        mana: state.mana,
        regen_health_ms: state.regen_health_ms,
        regen_mana_ms: state.regen_mana_ms,
        regen_health_carry: state.regen_health_carry,
        regen_mana_carry: state.regen_mana_carry,
    };
    let vocation = effective(state.facts.vocation, state.premium_current);
    step(
        &mut regeneration,
        vocation,
        rate(vocation),
        state.facts.max_health,
        state.facts.max_mana,
    );
    state.health = regeneration.health;
    state.mana = regeneration.mana;
    state.regen_health_ms = regeneration.regen_health_ms;
    state.regen_mana_ms = regeneration.regen_mana_ms;
    state.regen_health_carry = regeneration.regen_health_carry;
    state.regen_mana_carry = regeneration.regen_mana_carry;
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::unwrap_used)]
mod tests {
    use super::super::actor_conditions::{eat_food, tick};
    use super::super::cast::CharacterCastFacts;
    use super::*;
    use oteryn_gameplay_foundation::foundation::condition::TickFacts;
    use oteryn_protocol_oteryn::actor_spell::SpellCastDisposition;

    fn actor(vocation: Vocation) -> PlayerSpellState {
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
        .expect("actor");
        state.health = 100;
        state.mana = 100;
        state
    }

    #[test]
    fn reconnect_does_not_credit_regeneration_during_detachment() {
        use oteryn_simulation_determinism::SemanticTimeMicros;

        let mut state = actor(Vocation::Sorcerer);
        state
            .make_playable(SemanticTimeMicros::from_micros(0))
            .expect("playable");
        eat_food(&mut state, 600, 0).expect("fed");
        let before = state.vitals();
        state.detach();
        let reconnect = 120_000_000;
        state
            .reattach(SemanticTimeMicros::from_micros(reconnect))
            .expect("reattach");
        assert!(!state.advance_native_regeneration(reconnect, false));
        assert_eq!(state.vitals(), before);
        assert_eq!(state.regeneration_next_tick_us, Some(reconnect + 1_000_000));
    }

    #[test]
    fn native_regeneration_keeps_phase_without_processing_conditions()
    -> Result<(), SpellCastDisposition> {
        let mut state = actor(Vocation::Sorcerer);
        eat_food(&mut state, 30, 0)?;
        let conditions = state.conditions.clone();
        let initial_mana = state.mana;
        state.advance_native_regeneration(1_000_000, false);
        state.advance_native_regeneration(2_400_000, false);
        assert_eq!(state.regeneration_next_tick_us, Some(3_000_000));
        assert!(!state.advance_native_regeneration(2_900_000, false));
        for second in 3..=6 {
            state.advance_native_regeneration(second * 1_000_000, false);
        }
        assert!(state.mana > initial_mana);
        assert_eq!(state.conditions, conditions);
        Ok(())
    }

    #[test]
    fn seasonal_reward_advances_both_native_clocks_twice() {
        let mut normal = actor(Vocation::Knight);
        let mut boosted = normal.clone();
        let mut protected = normal.clone();
        boosted.set_seasonal_regeneration_multiplier(2);
        protected.set_seasonal_regeneration_multiplier(2);

        for second in 1..=60 {
            step_due(&mut normal, second * 1_000_000, false);
            if second <= 30 {
                step_due(&mut boosted, second * 1_000_000, false);
                step_due(&mut protected, second * 1_000_000, true);
            }
        }

        assert!(normal.health > 100 && normal.mana > 100);
        assert_eq!((boosted.health, boosted.mana), (normal.health, normal.mana));
        assert_eq!((protected.health, protected.mana), (100, 100));
    }

    #[test]
    fn equipped_regeneration_runs_on_the_native_tick_and_survives_reinstall() {
        use oteryn_gameplay_progression::regeneration::{EquipmentRegeneration, WornRegeneration};

        let ring = EquipmentRegeneration {
            health_gain: 6,
            health_ticks_ms: 6_000,
            mana_gain: 24,
            mana_ticks_ms: 6_000,
        };
        let worn = WornRegeneration {
            slot: 8,
            item: [1; 16],
            timed: false,
            regeneration: ring,
        };
        let mut with_ring = actor(Vocation::Knight);
        let mut without_ring = actor(Vocation::Knight);
        with_ring.install_equipped_regeneration(vec![worn]);
        for second in 1..=6 {
            step_due(&mut with_ring, second * 1_000_000, false);
            step_due(&mut without_ring, second * 1_000_000, false);
            assert_eq!(
                (with_ring.regen_health_carry, with_ring.regen_mana_carry),
                (
                    without_ring.regen_health_carry,
                    without_ring.regen_mana_carry
                ),
                "equipment preserves the native percentage carries"
            );
        }
        assert_eq!(with_ring.health - without_ring.health, 6);
        assert_eq!(with_ring.mana - without_ring.mana, 24);

        let mut reinstalled = actor(Vocation::Knight);
        reinstalled.install_equipped_regeneration(vec![worn]);
        for second in 1..=3 {
            step_due(&mut reinstalled, second * 1_000_000, false);
        }
        reinstalled.install_equipped_regeneration(vec![worn]);
        assert_eq!(reinstalled.equipped_regeneration()[0].health_ms, 3_000);
        reinstalled.install_equipped_regeneration(vec![WornRegeneration {
            regeneration: EquipmentRegeneration {
                health_gain: 2,
                ..ring
            },
            ..worn
        }]);
        assert_eq!(reinstalled.equipped_regeneration()[0].health_ms, 0);
        reinstalled.install_equipped_regeneration(vec![]);
        assert!(reinstalled.equipped_regeneration().is_empty());
    }

    #[test]
    fn daily_resting_health_and_mana_below_at_and_above_every_threshold() {
        for streak in 0..=8 {
            for premium in [false, true] {
                let mut state = actor(Vocation::Druid);
                state.premium_current = premium;
                state.set_resting_streak(streak);
                for second in 1..=120 {
                    step_due(&mut state, second * 1_000_000, true);
                    let before = state.clone();
                    step_due(&mut state, second * 1_000_000, true);
                    assert_eq!(
                        state, before,
                        "a repeated owner observation cannot credit again"
                    );
                }
                let health = if streak < 2 {
                    0
                } else if premium && streak >= 5 {
                    48
                } else {
                    24
                };
                let mana = if streak < 3 {
                    0
                } else if premium && streak >= 6 {
                    80
                } else {
                    40
                };
                assert_eq!(
                    (state.health, state.mana),
                    (100 + health, 100 + mana),
                    "streak={streak}, premium={premium}"
                );
            }
        }
    }

    #[test]
    fn daily_resting_double_tiers_multiply_amounts_without_accelerating_the_clocks() {
        for (streak, expected_at_six) in [
            (4, (100, 102)),
            (5, (100, 102)),
            (6, (100, 104)),
            (7, (100, 104)),
        ] {
            let mut state = actor(Vocation::Druid);
            state.premium_current = true;
            state.set_resting_streak(streak);
            for second in 1..=3 {
                step_due(&mut state, second * 1_000_000, true);
                assert_eq!((state.health, state.mana), (100, 100));
            }
            step_due(&mut state, 4_000_000, true);
            assert_eq!((state.health, state.mana), (100, 100));
            step_due(&mut state, 5_000_000, true);
            assert_eq!((state.health, state.mana), (100, 100));
            step_due(&mut state, 6_000_000, true);
            assert_eq!((state.health, state.mana), expected_at_six);
        }
    }

    #[test]
    fn daily_resting_streak_does_not_accelerate_regeneration_outside_the_area() {
        for streak in 0..=8 {
            let mut state = actor(Vocation::Druid);
            state.premium_current = true;
            state.set_resting_streak(streak);
            for second in 1..=120 {
                step_due(&mut state, second * 1_000_000, false);
            }
            assert_eq!((state.health, state.mana), (124, 140));
        }
    }

    #[test]
    fn resting_streak_tiers_unlock_and_double_only_the_named_pool() {
        let mut tier_one = actor(Vocation::Druid);
        let before = tier_one.clone();
        credit_resting_second(&mut tier_one, 1, false);
        assert_eq!(tier_one, before);

        let mut tier_two = actor(Vocation::Druid);
        tier_two.premium_current = true;
        let mut tier_three = tier_two.clone();
        let mut tier_five = tier_two.clone();
        let mut tier_six = tier_two.clone();
        for _ in 0..12 {
            credit_resting_second(&mut tier_two, 2, false);
            credit_resting_second(&mut tier_three, 3, false);
            credit_resting_second(&mut tier_five, 5, false);
            credit_resting_second(&mut tier_six, 6, false);
        }
        assert_eq!(tier_two.mana, 100, "tier 2 has no mana bonus");
        assert!(tier_three.mana > tier_two.mana);
        assert!(tier_five.health > tier_three.health);
        assert!(tier_six.mana > tier_five.mana);
    }

    /// Ticks seconds `from + 1 ..= to` (time stays monotonic across calls).
    fn run(state: &mut PlayerSpellState, from: u64, to: u64, facts: TickFacts) {
        for second in from + 1..=to {
            tick(state, second * 1_000, facts).expect("tick");
        }
    }

    #[test]
    fn fed_then_unfed_knight_uses_the_respective_native_periods() {
        let mut state = actor(Vocation::Knight);
        eat_food(&mut state, 10, 0).expect("eat");
        run(&mut state, 0, 5, TickFacts::default());
        assert_eq!((state.health, state.mana), (101, 101));
        run(&mut state, 5, 15, TickFacts::default());
        // Ten fed seconds followed by five unfed seconds retain one credit per due clock.
        assert_eq!((state.health, state.mana), (104, 102));
        assert!(state.conditions.instances().is_empty());
        run(&mut state, 15, 18, TickFacts::default());
        assert_eq!((state.health, state.mana), (105, 103));
    }

    #[test]
    fn native_regeneration_reports_premium_expiry_without_vital_changes()
    -> Result<(), SpellCastDisposition> {
        let mut state = actor(Vocation::Sorcerer);
        state.apply_owner_premium_transition(true, Some(1_000_000))?;
        let revision = state.revision;
        let vitals = state.vitals();

        assert!(state.advance_native_regeneration(1_000_000, true));
        assert!(!state.premium_current);
        assert_eq!(state.revision, revision + 1);
        assert_eq!(state.vitals(), vitals);
        Ok(())
    }

    #[test]
    fn expired_premium_regenerates_at_the_base_vocation_rate() {
        for (promoted, base) in [
            (Vocation::ElderDruid, Vocation::Druid),
            (Vocation::MasterSorcerer, Vocation::Sorcerer),
            (Vocation::EliteKnight, Vocation::Knight),
            (Vocation::RoyalPaladin, Vocation::Paladin),
            (Vocation::ExaltedMonk, Vocation::Monk),
        ] {
            assert_eq!(effective(promoted, false), base);
            assert_eq!(effective(promoted, true), promoted);
            assert_eq!(effective(base, false), base);
        }
        let mut lapsed = actor(Vocation::EliteKnight);
        lapsed.premium_current = false;
        eat_food(&mut lapsed, 6, 0).expect("eat");
        run(&mut lapsed, 0, 6, TickFacts::default());
        assert_eq!(lapsed.health, 102);
        assert_eq!(lapsed.regen_health_ms, 0);
        let mut current = actor(Vocation::EliteKnight);
        current.premium_current = true;
        eat_food(&mut current, 4, 0).expect("eat");
        run(&mut current, 0, 4, TickFacts::default());
        assert_eq!(current.health, 101);
    }

    #[test]
    fn lifecycle_clearing_drops_regeneration_progress() {
        let mut state = actor(Vocation::Knight);
        eat_food(&mut state, 10, 0).expect("eat");
        run(&mut state, 0, 5, TickFacts::default());
        assert_eq!(state.regen_health_ms, 2_000);
        super::super::actor_conditions::clear_on_lifecycle(&mut state);
        assert_eq!((state.regen_health_ms, state.regen_mana_ms), (0, 0));
        assert_eq!(state.regeneration_next_tick_us, None);
    }

    #[test]
    fn fed_and_unfed_actors_regenerate_on_their_native_clocks() {
        let mut druid = actor(Vocation::Druid);
        let mut unfed = actor(Vocation::Druid);
        eat_food(&mut druid, 12, 0).expect("eat");
        run(&mut druid, 0, 12, TickFacts::default());
        run(&mut unfed, 0, 12, TickFacts::default());
        assert_eq!((druid.health, druid.mana), (104, 104));
        assert_eq!((unfed.health, unfed.mana), (102, 104));
    }

    #[test]
    fn real_periodic_dispatch_path_ticks_fed_and_unfed_actors() {
        fn dispatch(state: &mut PlayerSpellState, expected: [(u32, u32); 6]) {
            for (second, vitals) in (1..).zip(expected) {
                let cycle = super::super::actor_conditions::stage_source_owner_cycle(
                    state,
                    oteryn_simulation_determinism::SemanticTimeMicros::from_micros(
                        second * 1_000_000,
                    ),
                    Some(TickFacts::default()),
                    None,
                )
                .expect("periodic dispatch")
                .expect("clock successor");
                assert!(cycle.combat_ticks.is_empty());
                *state = cycle.next;
                assert_eq!((state.health, state.mana), vitals, "second {second}");
            }
        }

        let mut fed = actor(Vocation::Knight);
        let mut unfed = actor(Vocation::Knight);
        eat_food(&mut fed, 6, 0).expect("eat");
        dispatch(
            &mut fed,
            [
                (100, 100),
                (100, 100),
                (101, 100),
                (101, 100),
                (101, 101),
                (102, 101),
            ],
        );
        dispatch(
            &mut unfed,
            [
                (100, 100),
                (100, 100),
                (100, 100),
                (101, 100),
                (101, 100),
                (101, 101),
            ],
        );
    }

    #[test]
    fn protection_zone_suppresses_regeneration_but_food_is_consumed() {
        let mut state = actor(Vocation::EliteKnight);
        state.premium_current = true;
        eat_food(&mut state, 6, 0).expect("eat");
        let pz = TickFacts {
            in_protection_zone: true,
            standing_on_field: None,
        };
        run(&mut state, 0, 6, pz);
        assert_eq!((state.health, state.mana), (100, 100));
        assert!(state.conditions.instances().is_empty());
    }

    #[test]
    fn a_protection_zone_holds_the_due_period_until_the_first_tick_outside() {
        let mut state = actor(Vocation::Knight);
        eat_food(&mut state, 30, 0).expect("eat");
        let pz = TickFacts {
            in_protection_zone: true,
            standing_on_field: None,
        };
        // Fed clocks hold one second short of their respective periods.
        run(&mut state, 0, 10, pz);
        assert_eq!((state.health, state.mana), (100, 100));
        assert_eq!((state.regen_health_ms, state.regen_mana_ms), (2_000, 4_000));
        // The first tick outside credits once and starts the next period from zero.
        run(&mut state, 10, 11, TickFacts::default());
        assert_eq!((state.health, state.mana), (101, 101));
        assert_eq!((state.regen_health_ms, state.regen_mana_ms), (0, 0));
        run(&mut state, 11, 16, TickFacts::default());
        assert_eq!((state.health, state.mana), (102, 102));
        run(&mut state, 16, 17, TickFacts::default());
        assert_eq!((state.health, state.mana), (103, 102));
    }

    #[test]
    fn a_short_protection_zone_stay_keeps_the_fed_time() {
        let mut state = actor(Vocation::Knight);
        eat_food(&mut state, 30, 0).expect("eat");
        let pz = TickFacts {
            in_protection_zone: true,
            standing_on_field: None,
        };
        run(&mut state, 0, 2, TickFacts::default());
        run(&mut state, 2, 4, pz);
        assert_eq!(state.regen_health_ms, 2_000);
        run(&mut state, 4, 5, TickFacts::default());
        assert_eq!(state.health, 101);
        run(&mut state, 5, 6, TickFacts::default());
        assert_eq!(state.health, 101);
    }

    #[test]
    fn credits_clamp_at_the_maxima_and_dead_actors_gain_nothing() {
        let mut full = actor(Vocation::Sorcerer);
        full.health = full.facts.max_health;
        full.mana = full.facts.max_mana;
        eat_food(&mut full, 30, 0).expect("eat");
        run(&mut full, 0, 30, TickFacts::default());
        assert_eq!((full.health, full.mana), (1000, 500));
        let mut dead = actor(Vocation::Sorcerer);
        dead.health = 0;
        credit_fed_second(&mut dead);
        hold_fed_second(&mut dead, true);
        assert_eq!((dead.health, dead.regen_health_ms), (0, 0));
    }

    #[test]
    fn hungry_protection_zone_ticks_hold_progress_without_credits() {
        let mut state = actor(Vocation::Knight);
        let pz = TickFacts {
            in_protection_zone: true,
            standing_on_field: None,
        };
        run(&mut state, 0, 10, pz);
        assert_eq!((state.health, state.mana), (100, 100));
        assert_eq!((state.regen_health_ms, state.regen_mana_ms), (3_000, 5_000));
        run(&mut state, 10, 11, TickFacts::default());
        assert_eq!((state.health, state.mana), (101, 101));
        assert_eq!((state.regen_health_ms, state.regen_mana_ms), (0, 0));
    }

    #[test]
    fn periodic_owner_credits_regeneration_when_the_submillisecond_phase_moves_earlier()
    -> Result<(), SpellCastDisposition> {
        use super::super::actor_conditions::stage_source_owner_cycle;
        use oteryn_gameplay_progression::regeneration::EquipmentRegeneration;
        use oteryn_simulation_determinism::SemanticTimeMicros;

        for in_protection_zone in [false, true] {
            let mut state = actor(Vocation::Knight);
            state.set_resting_streak(3);
            eat_food(&mut state, 30, 0)?;
            state.install_equipped_regeneration(vec![
                oteryn_gameplay_progression::regeneration::WornRegeneration {
                    slot: 8,
                    item: [1; 16],
                    timed: false,
                    regeneration: EquipmentRegeneration {
                        health_gain: 6,
                        health_ticks_ms: 2_000,
                        mana_gain: 24,
                        mana_ticks_ms: 2_000,
                    },
                },
            ]);
            let facts = Some(TickFacts {
                in_protection_zone,
                standing_on_field: None,
            });
            for now in [1_000_800, 2_000_200] {
                state = stage_source_owner_cycle(
                    &state,
                    SemanticTimeMicros::from_micros(now),
                    facts,
                    None,
                )?
                .ok_or(SpellCastDisposition::Rejected)?
                .next;
            }

            assert_eq!((state.regen_health_ms, state.regen_mana_ms), (2_000, 2_000));
            assert_eq!((state.health, state.mana), (106, 124));
        }
        Ok(())
    }

    #[test]
    fn source_condition_clock_is_idempotent_at_the_same_now() {
        use oteryn_simulation_determinism::SemanticTimeMicros;

        for fed in [false, true] {
            for in_protection_zone in [false, true] {
                let mut state = actor(Vocation::Knight);
                state
                    .make_playable(SemanticTimeMicros::from_micros(0))
                    .expect("playable actor");
                if fed {
                    eat_food(&mut state, 120, 0).expect("eat");
                }
                let facts = TickFacts {
                    in_protection_zone,
                    standing_on_field: None,
                };
                for now in [1_000_000, 60_000_000] {
                    let _ = state.source_take_due(now, facts);
                    assert_eq!(state.regeneration_next_tick_us, Some(now + 1_000_000));
                    let (health_ms, mana_ms, health, mana) = match (now, fed, in_protection_zone) {
                        (1_000_000, _, _) => (1_000, 1_000, 100, 100),
                        (_, true, false) => (0, 0, 120, 112),
                        (_, true, true) => (2_000, 4_000, 100, 100),
                        _ => (2_000, 2_000, 100, 100),
                    };
                    assert_eq!(
                        (state.regen_health_ms, state.regen_mana_ms),
                        (health_ms, mana_ms)
                    );
                    assert_eq!((state.health, state.mana), (health, mana));
                    let before = state.clone();
                    assert!(state.source_take_due(now, facts).is_empty());
                    assert_eq!(state, before);
                    assert!(
                        super::super::actor_conditions::stage_source_owner_cycle(
                            &state,
                            SemanticTimeMicros::from_micros(now),
                            Some(facts),
                            None,
                        )
                        .expect("same-time environment cycle")
                        .is_none()
                    );
                    assert_eq!(state, before);
                }
            }
        }
    }

    #[test]
    fn delayed_pass_credits_the_fed_deadlines_through_expiry() -> Result<(), SpellCastDisposition> {
        let mut state = actor(Vocation::Knight);
        eat_food(&mut state, 6, 0)?;
        tick(&mut state, 1_000, TickFacts::default())?;
        tick(&mut state, 10_000, TickFacts::default())?;
        assert_eq!((state.health, state.mana), (102, 101));
        assert!(
            state
                .conditions
                .active_at(
                    oteryn_gameplay_domain::domain::condition::ConflictKey::FoodRegeneration,
                    10_000_000,
                )
                .is_none()
        );
        tick(&mut state, 10_001, TickFacts::default())?;
        assert_eq!((state.health, state.mana), (102, 101));
        Ok(())
    }

    #[test]
    fn extending_food_preserves_unprocessed_fed_deadlines() {
        let mut state = actor(Vocation::Knight);
        eat_food(&mut state, 6, 0).expect("eat");
        run(&mut state, 0, 3, TickFacts::default());
        assert_eq!(state.health, 101);
        eat_food(&mut state, 6, 5_000).expect("extend food");
        tick(&mut state, 6_000, TickFacts::default()).expect("delayed pass");
        assert_eq!(state.health, 102);
        assert_eq!(state.bed_rest_snapshot(6_000_000)[1], 6_000);
    }

    #[test]
    fn reconnect_does_not_credit_disconnected_fed_time() {
        use oteryn_simulation_determinism::SemanticTimeMicros;

        let mut state = actor(Vocation::Knight);
        eat_food(&mut state, 120, 0).expect("eat");
        run(&mut state, 0, 3, TickFacts::default());
        assert_eq!(state.health, 101);
        state.detach();
        state
            .reattach(SemanticTimeMicros::from_micros(60_000_000))
            .expect("reconnect");
        run(&mut state, 60, 62, TickFacts::default());
        assert_eq!(state.health, 101);
        run(&mut state, 62, 63, TickFacts::default());
        assert_eq!(state.health, 102);
    }

    #[test]
    fn delayed_clock_pass_cannot_be_replayed_to_credit_extra_seconds() {
        let mut state = actor(Vocation::Knight);
        run(&mut state, 0, 1, TickFacts::default());
        tick(&mut state, 60_000, TickFacts::default()).expect("delayed pass");
        let before = state.clone();
        for now_ms in [
            60_000, 60_000, 60_000, 60_100, 60_200, 60_300, 60_400, 60_500,
        ] {
            tick(&mut state, now_ms, TickFacts::default()).expect("repeated or subsecond pass");
            assert_eq!((state.health, state.mana), (before.health, before.mana));
            assert_eq!(state.regen_health_ms, before.regen_health_ms);
            assert_eq!(state.regen_mana_ms, before.regen_mana_ms);
        }
    }

    #[test]
    fn food_fullness_threshold_applies_after_the_first_meal() {
        let mut state = actor(Vocation::Knight);
        assert!(eat_food(&mut state, 1_000, 0).is_ok());
        let before = state.clone();
        assert!(eat_food(&mut state, 200, 0).is_err());
        assert_eq!(state, before);
        assert!(eat_food(&mut state, 0, 0).is_ok());
        assert_eq!(state, before);

        let mut state = actor(Vocation::Knight);
        assert!(eat_food(&mut state, 1_201, 0).is_ok());
        let before = state.clone();
        assert!(eat_food(&mut state, 0, 0).is_err());
        assert!(eat_food(&mut state, 1, 0).is_err());
        assert_eq!(state, before);
    }
}
