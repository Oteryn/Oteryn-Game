//! SKILL-TRAIN-1 (SKILLS-0 §2, §3.4): a player's melee swing at a creature trains the swing's
//! skill (`WeaponMelee::getSkillType`, `Weapon::useFist`) and a creature hit the player blocks
//! trains shielding (`Player::onBlockHit`), by the `hit_training` rules. Tries that reach a level
//! are saved in the same owner pass once its locks are released, never left to the cadence.

use super::*;
use crate::gameplay_transport::actor_spell::ChannelSpellStates;
use crate::spell::mana_training::CompiledTrainingFormula;
use oteryn_gameplay_combat_rules::resolution::{MeleeSkill, SwingWeapon};
use oteryn_gameplay_foundation::scheduled_events::{NEUTRAL_RATE, current_rates, scale_gain};
use oteryn_gameplay_progression::hit_training::{HitBlock, HitTrainingCounters, SkillFamily};

/// The players whose banked tries reach a level in this owner pass.
pub(in crate::gameplay_transport) type TrainingDue = Vec<(ExactActorRef, GameSessionId)>;

/// The owned skill a swing with `weapon` trains: fists train fist fighting.
pub(in crate::gameplay_transport) const fn swing_family(weapon: SwingWeapon) -> SkillFamily {
    match weapon {
        SwingWeapon::Fists
        | SwingWeapon::Melee {
            skill: MeleeSkill::Fist,
            ..
        } => SkillFamily::Fist,
        SwingWeapon::Melee {
            skill: MeleeSkill::Club,
            ..
        } => SkillFamily::Club,
        SwingWeapon::Melee {
            skill: MeleeSkill::Sword,
            ..
        } => SkillFamily::Sword,
        SwingWeapon::Melee {
            skill: MeleeSkill::Axe,
            ..
        } => SkillFamily::Axe,
    }
}

/// How the creature's defence and armor met a swing (`Creature::blockHit`): a hit they leave
/// nothing of is blocked, any damage left is unblocked. Defence and armor blocks train alike.
pub(in crate::gameplay_transport) const fn swing_block(magnitude: i64) -> HitBlock {
    if magnitude <= 0 {
        HitBlock::Armor
    } else {
        HitBlock::Unblocked
    }
}

/// Train `family` of `actor` by `rule` at `now` (micros). A player without owned training, a
/// missing formula or a stale clock trains nothing; tries that reach a level push the player to
/// `due`.
#[allow(clippy::too_many_arguments)]
pub(in crate::gameplay_transport) fn train_hit(
    states: &mut ChannelSpellStates,
    runtime: &ChannelRuntimeV1,
    formula: Option<&CompiledTrainingFormula>,
    actor: ExactActorRef,
    session: GameSessionId,
    family: SkillFamily,
    now: u64,
    rule: impl FnOnce(&mut HitTrainingCounters) -> u64,
    due: &mut TrainingDue,
) {
    if runtime.is_tibiadrome(actor) {
        return;
    }
    let Some(formula) = formula else {
        return;
    };
    let Some(state) = states.get_mut(runtime, actor, session) else {
        return;
    };
    let rate = if family == SkillFamily::Fishing {
        NEUTRAL_RATE
    } else {
        current_rates().skill
    };
    let Ok(trained) = state.train_skill(family, now, formula, |hits| scale_gain(rule(hits), rate))
    else {
        return;
    };
    if trained.checkpoint_due && !due.contains(&(actor, session)) {
        due.push((actor, session));
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    /// Save the training of every player in `due` (SKILLS-0 §3.4: a reached level commits at
    /// once). Runs after the owner pass released its locks; the save takes its own.
    pub(in crate::gameplay_transport) async fn save_trained_levels(&self, due: TrainingDue) {
        for (actor, session) in due {
            let _ = self.save_spell_training(actor, session, false).await;
        }
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use oteryn_gameplay_foundation::scheduled_events::{
        EventRates, Schedule, content_schedule, test_clock,
    };

    const fn melee(skill: MeleeSkill) -> SwingWeapon {
        SwingWeapon::Melee {
            attack: 7,
            skill,
            elemental: None,
        }
    }

    #[test]
    fn a_swing_trains_its_weapon_skill_and_fists_train_fist_fighting() {
        assert_eq!(swing_family(SwingWeapon::Fists), SkillFamily::Fist);
        assert_eq!(swing_family(melee(MeleeSkill::Fist)), SkillFamily::Fist);
        assert_eq!(swing_family(melee(MeleeSkill::Club)), SkillFamily::Club);
        assert_eq!(swing_family(melee(MeleeSkill::Sword)), SkillFamily::Sword);
        assert_eq!(swing_family(melee(MeleeSkill::Axe)), SkillFamily::Axe);
    }

    #[test]
    fn a_hit_the_creature_mitigates_to_nothing_is_blocked() {
        assert_eq!(swing_block(0), HitBlock::Armor);
        assert_eq!(swing_block(-3), HitBlock::Armor);
        assert_eq!(swing_block(1), HitBlock::Unblocked);
    }

    #[test]
    fn a_blocked_swing_trains_only_within_the_streak_an_unblocked_hit_opens() {
        let mut hits = HitTrainingCounters::default();
        assert_eq!(hits.melee_hit(swing_block(0)), 0, "no streak, no tries");
        assert_eq!(hits.melee_hit(swing_block(5)), 1, "an unblocked hit trains");
        assert_eq!(
            hits.melee_hit(swing_block(0)),
            1,
            "the streak trains a blocked hit"
        );
    }

    #[test]
    fn a_block_trains_shielding_only_with_a_shield_in_the_open_streak() {
        let mut hits = HitTrainingCounters::default();
        assert_eq!(hits.block_hit(true), 0, "no streak, no tries");
        hits.melee_hit(swing_block(5));
        assert_eq!(hits.block_hit(false), 0, "a weapon block trains nothing");
        assert_eq!(hits.block_hit(true), 1);
    }

    fn double_skill_schedule() -> Schedule {
        Schedule::parse(
            r#"{"events":[{"name":"w05d","startdate":"01/01/2030","enddate":"01/02/2030",
                "ingame":{"skillrate":200}}]}"#,
        )
        .expect("schedule")
    }

    fn player_with_training() -> (
        ChannelRuntimeV1,
        ExactActorRef,
        GameSessionId,
        ChannelSpellStates,
        CompiledTrainingFormula,
    ) {
        let formula = CompiledTrainingFormula::from_profile(
            include_bytes!(
                "../../../../../../tools/content-schema/native-gameplay/build-training.json"
            ),
            "w05d",
        )
        .expect("formula");
        let (runtime, actor, session) =
            crate::gameplay_transport::actor_spell::tests::runtime_with_player(0x57);
        let mut states = ChannelSpellStates::default();
        let facts = crate::spell::cast::CharacterCastFacts {
            vocation: crate::spell::Vocation::None,
            level: 1,
            magic_level: 0,
            max_health: 150,
            max_mana: 55,
            max_soul: 100,
        };
        let at = oteryn_simulation_determinism::SemanticTimeMicros::from_micros(1);
        states
            .initialize(&runtime, actor, session, facts, (0, 0), at)
            .expect("owned player");
        let build = crate::durability::character_build::DurableBuildState::default();
        assert!(states.load_owned_build(&runtime, actor, session, &build));
        states
            .get_mut(&runtime, actor, session)
            .expect("live player")
            .enable_owned_training(&build, &formula)
            .expect("owned training");
        (runtime, actor, session, states, formula)
    }

    /// Whether one real `train_hit` reaches the next sword level of a fresh player.
    fn tries_reach_a_level(tries: u64) -> bool {
        let (runtime, actor, session, mut states, formula) = player_with_training();
        let mut due = TrainingDue::new();
        train_hit(
            &mut states,
            &runtime,
            Some(&formula),
            actor,
            session,
            SkillFamily::Sword,
            2,
            |_| tries,
            &mut due,
        );
        !due.is_empty()
    }

    #[test]
    fn w05d_an_event_skill_rate_scales_real_training_only_inside_its_window() {
        // 2030-01-01T00:00:00Z and 2030-01-02T23:59:59Z.
        const START: i64 = 1_893_456_000;
        const END: i64 = 1_893_628_799;
        let baseline = START - 1;
        let schedule = double_skill_schedule();
        let _neutral = test_clock::set(schedule.clone(), baseline);
        let needed = (1..=10_000)
            .find(|&tries| tries_reach_a_level(tries))
            .expect("a reachable sword level");
        assert!(needed >= 2, "one try below the level is a positive count");
        let short = needed - 1;
        assert!(!tries_reach_a_level(short), "no event: no level");
        for now in [START - 1, END + 1] {
            let _clock = test_clock::set(schedule.clone(), now);
            assert!(!tries_reach_a_level(short), "outside the window");
        }
        for now in [START, END] {
            let _clock = test_clock::set(schedule.clone(), now);
            assert!(tries_reach_a_level(short), "doubled at an edge");
        }
    }

    #[test]
    fn scheduled_skill_rate_excludes_fishing() {
        use crate::durability::character_build::BuildOccurrence;
        use oteryn_gameplay_progression::hit_training::FISHING_TRIES_PER_USE;

        let _clock = test_clock::set(double_skill_schedule(), 1_893_456_000);
        let (runtime, actor, session, mut states, formula) = player_with_training();
        let mut due = TrainingDue::new();
        train_hit(
            &mut states,
            &runtime,
            Some(&formula),
            actor,
            session,
            swing_family(melee(MeleeSkill::Sword)),
            2,
            |hits| hits.melee_hit(HitBlock::Unblocked),
            &mut due,
        );
        train_hit(
            &mut states,
            &runtime,
            Some(&formula),
            actor,
            session,
            SkillFamily::Fishing,
            2,
            |_| FISHING_TRIES_PER_USE,
            &mut due,
        );
        let occurrence =
            BuildOccurrence::from_bytes([0, 0, 0, 0, 0, 0, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 1])
                .expect("training occurrence");
        let checkpoint = states
            .get_mut(&runtime, actor, session)
            .expect("live player")
            .prepare_training_checkpoint(2, &formula, occurrence, true)
            .expect("valid checkpoint")
            .expect("banked training");
        let skills = checkpoint.request.after.skills();
        assert_eq!(skills[SkillFamily::Sword.index()].1, 2);
        assert_eq!(
            skills[SkillFamily::Fishing.index()].1,
            FISHING_TRIES_PER_USE
        );
    }

    #[test]
    fn event_schedule_announced_rows_load() -> Result<(), &'static str> {
        let doubled = EventRates {
            experience: 200,
            skill: 200,
            ..EventRates::default()
        };
        let schedule = content_schedule();
        let _neutral = test_clock::set(schedule.clone(), 0);
        let needed = (1..=10_000)
            .find(|&tries| tries_reach_a_level(tries))
            .ok_or("a reachable sword level")?;
        // Both notices use the opening and closing server saves. Oteryn saves at
        // 06:00 Europe/Berlin (migration 0562), 04:00 UTC in CEST and 05:00 UTC in CET.
        for (start, end_exclusive) in [
            (1_788_494_400, 1_788_753_600), // CipSoft news 8924: September 4–7.
            (1_795_150_800, 1_795_410_000), // CipSoft news 9050: November 20–23.
        ] {
            for (now, rates) in [
                (start - 1, EventRates::default()),
                (start, doubled),
                (end_exclusive - 1, doubled),
                (end_exclusive, EventRates::default()),
            ] {
                let _clock = test_clock::set(schedule.clone(), now);
                assert_eq!(current_rates(), rates, "UTC {now}");
                assert_eq!(
                    tries_reach_a_level(needed - 1),
                    rates == doubled,
                    "UTC {now}"
                );
            }
        }
        Ok(())
    }
}
