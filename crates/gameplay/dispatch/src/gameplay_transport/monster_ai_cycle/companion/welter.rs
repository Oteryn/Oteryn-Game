//! The eggs of The Welter. Crystal `the_welter_summon2.lua` (it lays them),
//! `the_welter_egg.lua` (each hatches after ten seconds) and `the_welter_heal.lua` (it devours
//! one and heals); the chances are those of `the_welter.lua`.
use super::*;
use crate::content::{ProjectV2SpeechMode, ProjectV2Voice};
use oteryn_gameplay_encounters::bosses::the_welter::native_owner::{
    WelterCarrierExt, WelterConsumeLedger, WelterPrey,
};

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct WelterRules {
    interval_micros: u64,
    chance_ppm: u64,
    participants: [(String, String, String); 3],
    #[serde(rename = "health")]
    _health: serde::de::IgnoredAny,
    #[serde(rename = "range")]
    _range: serde::de::IgnoredAny,
}

impl WelterRules {
    fn welter(&self) -> &str {
        &self.participants[0].0
    }
    fn egg(&self) -> &str {
        &self.participants[1].0
    }
    fn spawn(&self) -> &str {
        &self.participants[2].0
    }
}

// A malformed embedded record is a build defect.
#[allow(clippy::expect_used)]
static WELTER_RULES: std::sync::LazyLock<WelterRules> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../../content/encounters/bosses/welter.json"
    ))
    .expect("invalid embedded encounters/bosses/welter.json")
});

#[cfg(test)]
#[test]
fn loads_welter_rules() {
    assert!(
        WELTER_RULES.interval_micros > 0
            && WELTER_RULES.chance_ppm <= 1_000_000
            && WELTER_RULES.chance_ppm.is_multiple_of(10_000)
    );
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct WelterPresentation {
    line: String,
    #[serde(rename = "speaker")]
    _speaker: serde::de::IgnoredAny,
    egg: String,
    spawn: String,
    healing: String,
}

// A malformed embedded record is a build defect.
#[allow(clippy::expect_used)]
static PRESENTATION: std::sync::LazyLock<WelterPresentation> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../../content/encounters/bosses/welter-presentation.json"
    ))
    .expect("invalid embedded encounters/bosses/welter-presentation.json")
});

#[cfg(test)]
#[test]
fn loads_presentation() {
    assert!(!PRESENTATION.line.is_empty() && CUES.healing > 0);
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct BroodRules {
    hatch_us: u64,
    hatch_retry_us: u64,
    lay_percent: u64,
    brood: usize,
    brood_tiles: u16,
    lay: String,
    hatch: String,
    followup: String,
}

// A malformed embedded record is a build defect.
#[allow(clippy::expect_used)]
static BROOD_RULES: std::sync::LazyLock<BroodRules> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../../content/encounters/bosses/welter-brood.json"
    ))
    .expect("invalid embedded encounters/bosses/welter-brood.json")
});

#[cfg(test)]
#[test]
fn loads_brood_rules() {
    assert!(
        BROOD_RULES.lay_percent <= 100
            && BROOD_RULES.hatch_us > 0
            && BROOD_RULES.hatch_retry_us > 0
    );
}
struct BroodEffects {
    spawn: u16,
    lay: u16,
    followup: u16,
    healing: u16,
    egg: u16,
    hatch: u16,
}
/// Parses the large embedded content of this module before the node serves.
pub(in crate::gameplay_transport) fn preload_content() {
    std::sync::LazyLock::force(&CUES);
}
// Resolve the same client bindings once, outside the per-creature loop.
#[allow(clippy::expect_used)]
static CUES: std::sync::LazyLock<BroodEffects> = std::sync::LazyLock::new(|| {
    let bindings: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../../content/presentations/bindings/client-ids.json"
    ))
    .expect("client bindings");
    let records = bindings["records"]
        .as_array()
        .expect("presentation records");
    let effect = |alias: &str| {
        records
            .iter()
            .find(|row| row["kind"] == "effect" && row["key"] == alias)
            .and_then(|row| row["client_id"].as_u64())
            .and_then(|id| u16::try_from(id).ok())
            .expect("Welter effect")
    };
    BroodEffects {
        spawn: effect(&PRESENTATION.spawn),
        lay: effect(&BROOD_RULES.lay),
        followup: effect(&BROOD_RULES.followup),
        healing: effect(&PRESENTATION.healing),
        egg: effect(&PRESENTATION.egg),
        hatch: effect(&BROOD_RULES.hatch),
    }
});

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
            if runtime.matches_live_creature_identity(*actor, WELTER_RULES.welter().as_bytes()) {
                let (_, next) = self
                    .welters
                    .entry(actor.actor_local_id())
                    .or_insert((*actor, now.saturating_add(WELTER_RULES.interval_micros)));
                if now >= *next {
                    *next = now.saturating_add(WELTER_RULES.interval_micros);
                    due.push(*actor);
                }
            } else if runtime.matches_live_creature_identity(*actor, WELTER_RULES.egg().as_bytes())
            {
                self.eggs
                    .entry(actor.actor_local_id())
                    .or_insert((*actor, now.saturating_add(BROOD_RULES.hatch_us)));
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
            (egg, now.saturating_add(BROOD_RULES.hatch_retry_us)),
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
    pub(in super::super) fn death_followups(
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
            crate::gameplay_transport::actor_spell::tests::runtime_with_capacity(0x73, 8);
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
