//! SKILL-TRAIN-1 (SKILLS-0 §2, §3.4): a player's melee swing at a creature trains the swing's
//! skill (`WeaponMelee::getSkillType`, `Weapon::useFist`) and a creature hit the player blocks
//! trains shielding (`Player::onBlockHit`), by the `hit_training` rules. Tries that reach a level
//! are saved in the same owner pass once its locks are released, never left to the cadence.

use super::*;
use crate::gameplay_transport::actor_spell::ChannelSpellStates;
#[cfg(test)]
use oteryn_gameplay_progression::hit_training::{HitBlock, SkillFamily};

use crate::spell::cast::PlayerSpellState;
pub use oteryn_gameplay_dispatch_attack::skill_training::{
    TrainingDue, swing_block, swing_family, train_hit,
};
use oteryn_gameplay_dispatch_core::attack_seam::AttackTrainingState;

impl AttackTrainingState<PlayerSpellState> for ChannelSpellStates {
    fn training_state_mut(
        &mut self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<&mut PlayerSpellState> {
        self.get_mut(runtime, actor, session)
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
    use crate::spell::mana_training::CompiledTrainingFormula;
    use oteryn_gameplay_combat_rules::resolution::MeleeSkill;
    use oteryn_gameplay_foundation::scheduled_events::{
        EventRates, Schedule, content_schedule, current_rates, test_clock,
    };

    const fn melee(skill: MeleeSkill) -> SwingWeapon {
        SwingWeapon::Melee {
            attack: 7,
            skill,
            elemental: None,
        }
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
