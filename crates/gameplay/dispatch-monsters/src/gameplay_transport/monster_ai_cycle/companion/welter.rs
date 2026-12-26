//! The eggs of The Welter. Crystal `the_welter_summon2.lua` (it lays them),
//! `the_welter_egg.lua` (each hatches after ten seconds) and `the_welter_heal.lua` (it devours
//! one and heals); the chances are those of `the_welter.lua`.
use super::*;
use crate::content::{ProjectV2SpeechMode, ProjectV2Voice};
use oteryn_gameplay_encounters::bosses::the_welter::native_owner::{
    WelterCarrierExt, WelterConsumeLedger, WelterPrey,
};

use oteryn_gameplay_dispatch_core::gameplay_transport::monster_ai_cycle::companion::welter::WELTER_RULES;
pub use oteryn_gameplay_dispatch_core::gameplay_transport::monster_ai_cycle::companion::welter::WelterBrood;
use oteryn_gameplay_dispatch_core::gameplay_transport::monster_ai_cycle::companion::welter::{
    BROOD_RULES, CUES, PRESENTATION,
};

impl CompanionTurn<'_> {
    /// Runs the brood of each Welter that thought this turn, and hatches the due eggs.
    pub fn welter_brood(
        &self,
        runtime: &mut ChannelRuntimeV1,
        brood: &mut WelterBrood,
        thought: &[ExactActorRef],
    ) {
        let now = self.now.get();
        let due = brood.due(runtime, thought, now);
        for egg in brood.take_hatching(now) {
            if !self.hatch(runtime, egg) {
                brood.hatch_later(egg, now);
            }
        }
        for welter in due {
            if self.rolls(welter, "welter.lay", BROOD_RULES.lay_percent) {
                self.lay(runtime, welter);
            }
            if self.rolls(welter, "welter.devour", WELTER_RULES.chance_ppm / 10_000) {
                self.devour(runtime, &mut brood.devoured, welter);
            }
        }
    }

    fn rolls(&self, welter: ExactActorRef, purpose: &'static str, percent: u64) -> bool {
        oteryn_simulation_determinism::deterministic_decision_u64(
            &GameplayDecisionRoot::from_bytes(self.content.source_digest()),
            DecisionOccurrenceId::from_bytes(welter.placement_identity()),
            purpose,
            self.now.get(),
        )
        .is_ok_and(|draw| draw % 100 < percent)
    }

    fn lay(&self, runtime: &mut ChannelRuntimeV1, welter: ExactActorRef) {
        let Ok(at) = runtime.read_actor_position(welter) else {
            return;
        };
        let at = at.position();
        let Ok(near) = runtime.positioned_actors_near(at, BROOD_RULES.brood_tiles) else {
            return;
        };
        let brood = near
            .iter()
            .filter(|(actor, position, session)| {
                session.is_none()
                    && position.position().floor == at.floor
                    && [WELTER_RULES.egg(), WELTER_RULES.spawn()]
                        .iter()
                        .any(|creature| {
                            runtime.matches_live_creature_identity(*actor, creature.as_bytes())
                        })
            })
            .count();
        if brood >= BROOD_RULES.brood {
            return;
        }
        let cue = self.effect(runtime, welter, welter, CUES.lay);
        self.emit(runtime, cue);
        // Refused only at the Channel's creature limit; the next lay tries again.
        let _ = runtime.admit_native_creature_in_place_of(welter, WELTER_RULES.egg());
    }

    /// `false` where the Channel is at its creature limit; the egg stays.
    fn hatch(&self, runtime: &mut ChannelRuntimeV1, egg: ExactActorRef) -> bool {
        let cue = self.effect(runtime, egg, egg, CUES.hatch);
        if runtime
            .admit_native_creature_in_place_of(egg, WELTER_RULES.spawn())
            .is_err()
        {
            return false;
        }
        // Refused only where the egg is gone already.
        let _ = runtime.issue_owner_work().is_ok_and(|stamp| {
            runtime
                .remove_current_native_encounter_subject(
                    stamp,
                    egg,
                    WELTER_RULES.egg(),
                    self.content.source_digest(),
                )
                .is_ok()
        });
        self.emit(runtime, cue);
        true
    }

    fn devour(
        &self,
        runtime: &mut ChannelRuntimeV1,
        ledger: &mut WelterConsumeLedger,
        welter: ExactActorRef,
    ) {
        let registration = {
            let read = |creature| runtime.companion_policy(creature).ok();
            let (Some(boss), Some(egg), Some(spawn)) = (
                read(WELTER_RULES.welter()),
                read(WELTER_RULES.egg()),
                read(WELTER_RULES.spawn()),
            ) else {
                return;
            };
            let Ok(health) = u64::try_from(boss.maximum_health) else {
                return;
            };
            runtime.bind_welter_pinned_definition(
                WELTER_RULES.welter(),
                &boss.display_name,
                health,
                WELTER_RULES.egg(),
                &egg.display_name,
                WELTER_RULES.spawn(),
                &spawn.display_name,
            )
        };
        let Ok(registration) = registration else {
            return;
        };
        let Ok(result) =
            runtime.commit_welter_consume(ledger, &registration, welter, self.now.get())
        else {
            return;
        };
        let Some(((_, prey), on)) = result.consumed.zip(result.prey_position) else {
            return;
        };
        let effect = match prey {
            WelterPrey::Egg => CUES.egg,
            WelterPrey::Spawn => CUES.spawn,
        };
        let cue = self.effect_at(runtime, welter, on, effect);
        self.emit(runtime, cue);
        let line = ProjectV2Voice {
            text: PRESENTATION.line.clone(),
            mode: ProjectV2SpeechMode::Say,
        };
        self.chat.publish_monster_speech(runtime, welter, &line);
        let cue = self.effect(runtime, welter, welter, CUES.healing);
        self.emit(runtime, cue);
    }

    /// Shows what followed the deaths that were recorded since the last turn.
    pub fn death_followups(
        &self,
        runtime: &mut ChannelRuntimeV1,
        followups: Vec<crate::gameplay_transport::death_followups::DeathFollowup>,
    ) {
        for followup in followups {
            for actor in &followup.born {
                let cue = self.effect(runtime, *actor, *actor, CUES.followup);
                self.emit(runtime, cue);
            }
            self.chat.publish_monster_line(
                runtime,
                (followup.dead, &followup.name, followup.at),
                &followup.line,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]
    use super::*;

    #[test]
    fn an_egg_hatches_after_ten_seconds_and_a_welter_acts_every_two() {
        let (mut runtime, _, _) =
            oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::test_runtime::runtime_with_capacity(0x73, 8);
        let mut creature = |x, key| {
            runtime
                .admit_monster_lab_creature(MovementLocalPosition { x, y: 1, floor: -7 }, key, 800)
                .expect("creature")
        };
        let (welter, egg) = (
            creature(1, WELTER_RULES.welter()),
            creature(2, WELTER_RULES.egg()),
        );
        let thought = [welter, egg, creature(3, "oteryn:creature.rat")];
        let mut brood = WelterBrood::default();
        for second in 0..10 {
            let now = second * 1_000_000;
            let due = brood.due(&runtime, &thought, now);
            assert_eq!(due.contains(&welter), second > 0 && second % 2 == 0);
            assert!(brood.take_hatching(now).is_empty());
        }
        assert_eq!(brood.take_hatching(BROOD_RULES.hatch_us), [egg]);
        assert!(
            brood.take_hatching(BROOD_RULES.hatch_us).is_empty(),
            "it hatches once"
        );
        assert_eq!((brood.welters.len(), brood.eggs.len()), (1, 0));
        brood.hatch_later(egg, BROOD_RULES.hatch_us);
        assert!(brood.take_hatching(BROOD_RULES.hatch_us).is_empty());
        assert_eq!(
            brood.take_hatching(BROOD_RULES.hatch_us + BROOD_RULES.hatch_retry_us),
            [egg],
            "an egg without room for its spawn tries again"
        );
    }
}
