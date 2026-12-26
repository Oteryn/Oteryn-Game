//! The eggs of The Welter. Crystal `the_welter_summon2.lua` (it lays them),
//! `the_welter_egg.lua` (each hatches after ten seconds) and `the_welter_heal.lua` (it devours
//! one and heals); the chances are those of `the_welter.lua`.
use super::*;
use crate::content::{ProjectV2SpeechMode, ProjectV2Voice};
use oteryn_gameplay_encounters::bosses::the_welter::native_owner::{
    WelterCarrierExt, WelterConsumeLedger, WelterPrey,
};

const WELTER: &str = "oteryn:creature.the_welter";
const EGG: &str = "oteryn:creature.egg";
const SPAWN: &str = "oteryn:creature.spawn_of_the_welter";
/// Its defences are due every two seconds.
const DEFENCE_US: u64 = 2_000_000;
const HATCH_US: u64 = 10_000_000;
/// How long an egg waits that found no room for its spawn.
const HATCH_RETRY_US: u64 = 1_000_000;
const LAY_PERCENT: u64 = 9;
const DEVOUR_PERCENT: u64 = 8;
/// It lays no egg where ten eggs or spawns are this near, on its floor.
const BROOD: usize = 10;
const BROOD_TILES: u16 = 50;
/// Crystal `utils_definitions.hpp`.
const DRAW_BLOOD: u16 = 1;
const GREEN_RINGS: u16 = 9;
const TELEPORT: u16 = 11;
const MAGIC_BLUE: u16 = 13;
const HIT_BY_POISON: u16 = 17;
const POISON_AREA: u16 = 21;

/// When each Welter defends itself next and when each egg hatches. Only these have an entry.
#[derive(Debug, Default)]
pub(in crate::gameplay_transport) struct WelterBrood {
    welters: BTreeMap<u32, (ExactActorRef, u64)>,
    eggs: BTreeMap<u32, (ExactActorRef, u64)>,
    devoured: WelterConsumeLedger,
}

impl WelterBrood {
    /// Notes the thinks of this turn; the Welters whose defences are due.
    fn due(
        &mut self,
        runtime: &ChannelRuntimeV1,
        thought: &[ExactActorRef],
        now: u64,
    ) -> Vec<ExactActorRef> {
        for held in [&mut self.welters, &mut self.eggs] {
            held.retain(|_, (actor, _)| runtime.contains_live_creature(*actor));
        }
        let mut due = Vec::new();
        for actor in thought {
            if runtime.matches_live_creature_identity(*actor, WELTER.as_bytes()) {
                let (_, next) = self
                    .welters
                    .entry(actor.actor_local_id())
                    .or_insert((*actor, now.saturating_add(DEFENCE_US)));
                if now >= *next {
                    *next = now.saturating_add(DEFENCE_US);
                    due.push(*actor);
                }
            } else if runtime.matches_live_creature_identity(*actor, EGG.as_bytes()) {
                self.eggs
                    .entry(actor.actor_local_id())
                    .or_insert((*actor, now.saturating_add(HATCH_US)));
            }
        }
        due
    }

    fn take_hatching(&mut self, now: u64) -> Vec<ExactActorRef> {
        let hatching = self
            .eggs
            .values()
            .filter(|(_, at)| now >= *at)
            .map(|(actor, _)| *actor)
            .collect::<Vec<_>>();
        self.eggs.retain(|_, (_, at)| now < *at);
        hatching
    }

    /// Keeps an egg whose spawn found no room.
    fn hatch_later(&mut self, egg: ExactActorRef, now: u64) {
        self.eggs.insert(
            egg.actor_local_id(),
            (egg, now.saturating_add(HATCH_RETRY_US)),
        );
    }
}

impl CompanionTurn<'_> {
    /// Runs the brood of each Welter that thought this turn, and hatches the due eggs.
    pub(in super::super) fn welter_brood(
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
            if self.rolls(welter, "welter.lay", LAY_PERCENT) {
                self.lay(runtime, welter);
            }
            if self.rolls(welter, "welter.devour", DEVOUR_PERCENT) {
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
        let Ok(near) = runtime.positioned_actors_near(at, BROOD_TILES) else {
            return;
        };
        let brood = near
            .iter()
            .filter(|(actor, position, session)| {
                session.is_none()
                    && position.position().floor == at.floor
                    && [EGG, SPAWN].iter().any(|creature| {
                        runtime.matches_live_creature_identity(*actor, creature.as_bytes())
                    })
            })
            .count();
        if brood >= BROOD {
            return;
        }
        let cue = self.effect(runtime, welter, welter, GREEN_RINGS);
        self.emit(runtime, cue);
        // Refused only at the Channel's creature limit; the next lay tries again.
        let _ = runtime.admit_native_creature_in_place_of(welter, EGG);
    }

    /// `false` where the Channel is at its creature limit; the egg stays.
    fn hatch(&self, runtime: &mut ChannelRuntimeV1, egg: ExactActorRef) -> bool {
        let cue = self.effect(runtime, egg, egg, POISON_AREA);
        if runtime
            .admit_native_creature_in_place_of(egg, SPAWN)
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
                    EGG,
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
            let (Some(boss), Some(egg), Some(spawn)) = (read(WELTER), read(EGG), read(SPAWN))
            else {
                return;
            };
            let Ok(health) = u64::try_from(boss.maximum_health) else {
                return;
            };
            runtime.bind_welter_pinned_definition(
                WELTER,
                &boss.display_name,
                health,
                EGG,
                &egg.display_name,
                SPAWN,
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
            WelterPrey::Egg => HIT_BY_POISON,
            WelterPrey::Spawn => DRAW_BLOOD,
        };
        let cue = self.effect_at(runtime, welter, on, effect);
        self.emit(runtime, cue);
        let line = ProjectV2Voice {
            text: "<the welter devours his spawn and heals himself>".to_owned(),
            mode: ProjectV2SpeechMode::Say,
        };
        self.chat.publish_monster_speech(runtime, welter, &line);
        let cue = self.effect(runtime, welter, welter, MAGIC_BLUE);
        self.emit(runtime, cue);
    }

    /// Shows what followed the deaths that were recorded since the last turn.
    pub(in super::super) fn death_followups(
        &self,
        runtime: &mut ChannelRuntimeV1,
        followups: Vec<crate::gameplay_transport::death_followups::DeathFollowup>,
    ) {
        for followup in followups {
            for actor in &followup.born {
                let cue = self.effect(runtime, *actor, *actor, TELEPORT);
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
            crate::gameplay_transport::actor_spell::tests::runtime_with_capacity(0x73, 8);
        let mut creature = |x, key| {
            runtime
                .admit_monster_lab_creature(MovementLocalPosition { x, y: 1, floor: -7 }, key, 800)
                .expect("creature")
        };
        let (welter, egg) = (creature(1, WELTER), creature(2, EGG));
        let thought = [welter, egg, creature(3, "oteryn:creature.rat")];
        let mut brood = WelterBrood::default();
        for second in 0..10 {
            let now = second * 1_000_000;
            let due = brood.due(&runtime, &thought, now);
            assert_eq!(due.contains(&welter), second > 0 && second % 2 == 0);
            assert!(brood.take_hatching(now).is_empty());
        }
        assert_eq!(brood.take_hatching(HATCH_US), [egg]);
        assert!(brood.take_hatching(HATCH_US).is_empty(), "it hatches once");
        assert_eq!((brood.welters.len(), brood.eggs.len()), (1, 0));
        brood.hatch_later(egg, HATCH_US);
        assert!(brood.take_hatching(HATCH_US).is_empty());
        assert_eq!(
            brood.take_hatching(HATCH_US + HATCH_RETRY_US),
            [egg],
            "an egg without room for its spawn tries again"
        );
    }
}
