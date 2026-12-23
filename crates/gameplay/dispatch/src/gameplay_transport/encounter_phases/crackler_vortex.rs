//! Heart of Destruction crackler room (Crystal heart_of_destruction cracklers scripts):
//! the active pad set rotates, a fully occupied set polarizes the cracklers, and the
//! source death rule of the polarized creature credits the room once.
use super::stage::{Cue, Stage, YELL};
use super::*;
use oteryn_gameplay_entities::carrier::encounter_damage::EncounterDamageRule;
use oteryn_gameplay_quests::quest::world_callbacks::{CracklerVortex, Position};

const POLARIZING: &str = "Your presence begins to polarize the area!";
const CHARGED: &str = "You have reached enough charges to pass further into the destruction!";
const POLARIZE_EFFECT: u16 = 48;

#[derive(Debug)]
pub(super) struct CracklerRoom {
    plan: CracklerVortex,
    scope: (
        crate::foundation::RuntimeScopeRefV1,
        crate::foundation::ScopeOwnershipGeneration,
    ),
    base: String,
    actors: Vec<ExactActorRef>,
    started: u64,
    deadline: u64,
    deaths: Vec<ExactActorRef>,
    /// The pad set now showing the active item.
    lit: Option<usize>,
    /// Who stood on which active pad at the last tick.
    standing: Vec<(ExactActorRef, MovementLocalPosition)>,
    polarized: bool,
    charged: bool,
    pub(super) cues: Vec<Cue>,
}

impl CracklerRoom {
    pub(super) fn bind(
        runtime: &mut ChannelRuntimeV1,
        actors: &[ExactActorRef],
        players: &[(ExactActorRef, GameSessionId)],
        plan: &CracklerVortex,
        now_us: u64,
    ) -> Result<Self, CarrierError> {
        let first = *actors.first().ok_or(CarrierError::PlanConflict)?;
        if players.len() < usize::from(plan.minimum_players) {
            return Err(CarrierError::PlanConflict);
        }
        let base = runtime
            .companion_snapshot(first)?
            .state
            .policy
            .definition_key
            .to_string();
        runtime.companion_policy(&plan.polarized_creature)?;
        // The cracklers cannot be hurt until a pad set polarizes them.
        for &actor in actors {
            runtime.set_encounter_damage_rule(actor, EncounterDamageRule::Immune)?;
        }
        Ok(Self {
            plan: plan.clone(),
            scope: runtime.encounter_owner_scope(),
            base,
            actors: actors.to_vec(),
            started: now_us,
            deadline: now_us.saturating_add(u64::from(plan.limit_ms) * 1_000),
            deaths: Vec::new(),
            lit: None,
            standing: Vec::new(),
            polarized: false,
            charged: false,
            cues: Vec::new(),
        })
    }

    pub(super) fn is_current(&self, runtime: &ChannelRuntimeV1) -> bool {
        runtime.encounter_owner_scope() == self.scope
    }

    pub(super) fn contains(&self, actor: ExactActorRef) -> bool {
        self.actors.contains(&actor)
    }

    /// The death transition this kill must not credit, if any.
    pub(super) fn withheld_transition(
        &mut self,
        actor: ExactActorRef,
        creature: &str,
    ) -> Option<&str> {
        if creature == self.plan.polarized_creature
            && death_number(&mut self.deaths, actor) == usize::from(self.plan.kills)
        {
            self.charged = true;
            return None;
        }
        Some(&self.plan.transition)
    }

    pub(super) fn advance(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        stage: &Stage<'_>,
        now_us: u64,
        feedback: &mut Vec<(GameSessionId, &'static str)>,
    ) -> Result<bool, CarrierError> {
        let players = stage.players(runtime)?;
        let sessions: Vec<_> = players.iter().filter_map(|player| player.2).collect();
        if std::mem::take(&mut self.charged) {
            feedback.extend(sessions.iter().map(|&session| (session, CHARGED)));
            if let Some(&speaker) = self
                .actors
                .iter()
                .find(|&&actor| runtime.contains_live_creature(actor))
            {
                self.cues.push(Cue::Say(speaker, YELL, CHARGED));
            }
        }
        if now_us >= self.deadline || players.is_empty() {
            self.light(None);
            if !players.is_empty() {
                (stage.eject)(
                    runtime,
                    players,
                    super::opposed_forces::local(self.plan.exit),
                )?;
            }
            for &actor in &self.actors {
                if runtime.contains_live_creature(actor) {
                    runtime.remove_encounter_actor(actor)?;
                }
            }
            return Ok(false);
        }
        let set = active_set(
            now_us.saturating_sub(self.started),
            self.plan.rotation_ms,
            self.plan.pad_sets.len(),
        );
        let pads: Vec<_> = self
            .plan
            .pad_sets
            .get(set)
            .into_iter()
            .flatten()
            .map(|&pad| super::opposed_forces::local(pad))
            .collect();
        let standing: Vec<_> = players
            .iter()
            .map(|player| (player.0, player.1.position()))
            .filter(|(_, at)| pads.contains(at))
            .collect();
        if self.lit != Some(set) {
            // A new set starts unpolarized; only a step onto it counts.
            self.light(Some(set));
            self.polarized = false;
        } else {
            if self.standing.iter().any(|held| !standing.contains(held)) {
                self.polarized = false;
            }
            let arrived: Vec<_> = standing
                .iter()
                .filter(|held| !self.standing.contains(held))
                .collect();
            if !arrived.is_empty() {
                for &&(actor, at) in &arrived {
                    self.cues.push(Cue::Effect(at, POLARIZE_EFFECT));
                    if let Some(session) = players
                        .iter()
                        .find(|player| player.0 == actor)
                        .and_then(|player| player.2)
                    {
                        feedback.push((session, POLARIZING));
                    }
                }
                self.polarized |= all_covered(&pads, &standing);
            }
        }
        self.standing = standing;
        let (from, to, rule) = if self.polarized {
            (
                &self.base,
                &self.plan.polarized_creature,
                EncounterDamageRule::Reduction { percent: 0 },
            )
        } else {
            (
                &self.plan.polarized_creature,
                &self.base,
                EncounterDamageRule::Immune,
            )
        };
        for &actor in &self.actors {
            if !runtime.contains_live_creature(actor)
                || runtime.assert_actor_spell_unreserved(actor).is_err()
            {
                continue;
            }
            if runtime.matches_live_creature_identity(actor, from.as_bytes()) {
                // Both profiles keep the current health.
                let snapshot = runtime.companion_snapshot(actor)?;
                let change = runtime.prepare_creature_profile_transformation(&snapshot, to)?;
                runtime.commit_creature_profile_transformation(change)?;
            }
            runtime.set_encounter_damage_rule(actor, rule)?;
        }
        Ok(true)
    }

    /// Show `set` as the active pads and give the previous ones their ground back.
    fn light(&mut self, set: Option<usize>) {
        let tiles = |index: Option<usize>| -> Vec<Position> {
            index
                .and_then(|index| self.plan.pad_sets.get(index))
                .cloned()
                .unwrap_or_default()
        };
        let (off, on) = (tiles(self.lit), tiles(set));
        self.cues.extend(off.into_iter().map(|at| Cue::Ground {
            at,
            appearance: self.plan.pad_idle_item,
        }));
        self.cues.extend(on.into_iter().map(|at| Cue::Ground {
            at,
            appearance: self.plan.pad_active_item,
        }));
        self.lit = set;
        self.standing.clear();
    }
}

fn active_set(elapsed_us: u64, rotation_ms: u32, sets: usize) -> usize {
    let turns = elapsed_us / (u64::from(rotation_ms).max(1) * 1_000);
    usize::try_from(turns % (sets.max(1) as u64)).unwrap_or(0)
}

fn all_covered(
    pads: &[MovementLocalPosition],
    standing: &[(ExactActorRef, MovementLocalPosition)],
) -> bool {
    !pads.is_empty()
        && pads
            .iter()
            .all(|pad| standing.iter().any(|(_, at)| at == pad))
}

/// The 1-based number of this death; a repeated capture keeps its number.
fn death_number<T: PartialEq + Copy>(deaths: &mut Vec<T>, actor: T) -> usize {
    if let Some(index) = deaths.iter().position(|dead| *dead == actor) {
        return index + 1;
    }
    deaths.push(actor);
    deaths.len()
}

#[cfg(test)]
mod tests {
    use super::super::stage::fixture::{
        Room, arena, at, damage, health, is, spawn, spot, walk_player,
    };
    use super::*;

    const BASE: &str = "oteryn:creature.crackler";
    const CHARGEDFORM: &str = "oteryn:creature.depolarized_crackler";
    const SECOND: u64 = 1_000_000;

    fn plan() -> Result<CracklerVortex, CarrierError> {
        serde_json::from_value(serde_json::json!({
            "exit": {"x": 90, "y": 90, "floor": -13}, "limit_ms": 900_000,
            "minimum_players": 2, "rotation_ms": 10_000,
            "pad_active_item": 23471, "pad_idle_item": 23051,
            "pad_sets": [
                [{"x": 110, "y": 110, "floor": -13}, {"x": 112, "y": 110, "floor": -13}],
                [{"x": 110, "y": 112, "floor": -13}, {"x": 112, "y": 112, "floor": -13}]],
            "polarized_creature": CHARGEDFORM, "kills": 1,
            "transition": "oteryn:quest-transition/test/charges"
        }))
        .map_err(|_| CarrierError::PlanConflict)
    }

    #[test]
    fn a_stepped_full_set_polarizes_and_the_rotation_reverts_it() -> Result<(), CarrierError> {
        let (mut runtime, party) = arena(
            &[(BASE, 15_000), (CHARGEDFORM, 15_000)],
            &[at(110, 110), at(111, 110)],
        )?;
        let crackler = spawn(&mut runtime, BASE, at(120, 120))?;
        let mut room = CracklerRoom::bind(&mut runtime, &[crackler], &party, &plan()?, 0)?;
        let stage = Room::default();
        let mut feedback = Vec::new();
        damage(&mut runtime, crackler, 15_000, 1)?;
        assert_eq!(
            health(&runtime, crackler),
            15_000,
            "immune while unpolarized"
        );
        assert!(stage.run(|s| room.advance(&mut runtime, s, SECOND, &mut feedback))?);
        assert!(room.cues.contains(&Cue::Ground {
            at: spot(110, 110),
            appearance: 23471
        }));
        assert!(is(&runtime, crackler, BASE), "one pad is free");
        walk_player(&mut runtime, party[1].0, at(112, 110))?;
        assert!(stage.run(|s| room.advance(&mut runtime, s, 2 * SECOND, &mut feedback))?);
        assert!(is(&runtime, crackler, CHARGEDFORM));
        damage(&mut runtime, crackler, 5_000, 2)?;
        assert_eq!(health(&runtime, crackler), 10_000);
        room.cues.clear();
        assert!(stage.run(|s| room.advance(&mut runtime, s, 10 * SECOND, &mut feedback))?);
        assert!(is(&runtime, crackler, BASE));
        assert_eq!(health(&runtime, crackler), 10_000, "health is kept");
        assert!(room.cues.contains(&Cue::Ground {
            at: spot(110, 110),
            appearance: 23051
        }));
        Ok(())
    }

    #[test]
    fn only_the_needed_death_credits_and_a_wipe_restores_the_pads() -> Result<(), CarrierError> {
        let (mut runtime, party) = arena(
            &[(BASE, 15_000), (CHARGEDFORM, 15_000)],
            &[at(105, 105), at(106, 105)],
        )?;
        let crackler = spawn(&mut runtime, BASE, at(120, 120))?;
        let mut room = CracklerRoom::bind(&mut runtime, &[crackler], &party, &plan()?, 0)?;
        assert!(room.withheld_transition(crackler, BASE).is_some());
        assert!(room.withheld_transition(crackler, CHARGEDFORM).is_none());
        let stage = Room::default();
        let mut feedback = Vec::new();
        assert!(stage.run(|s| room.advance(&mut runtime, s, SECOND, &mut feedback))?);
        assert!(feedback.contains(&(party[0].1, CHARGED)));
        stage.dead.borrow_mut().extend(party.iter().map(|p| p.0));
        room.cues.clear();
        assert!(!stage.run(|s| room.advance(&mut runtime, s, 2 * SECOND, &mut feedback))?);
        assert!(!runtime.contains_live_creature(crackler));
        assert_eq!(
            room.cues,
            vec![
                Cue::Ground {
                    at: spot(110, 110),
                    appearance: 23051
                },
                Cue::Ground {
                    at: spot(112, 110),
                    appearance: 23051
                }
            ]
        );
        Ok(())
    }

    #[test]
    fn a_timeout_ejects_the_players_and_too_few_players_never_start() -> Result<(), CarrierError> {
        let (mut runtime, party) = arena(
            &[(BASE, 15_000), (CHARGEDFORM, 15_000)],
            &[at(105, 105), at(106, 105)],
        )?;
        let crackler = spawn(&mut runtime, BASE, at(120, 120))?;
        assert!(CracklerRoom::bind(&mut runtime, &[crackler], &party[..1], &plan()?, 0).is_err());
        let mut room = CracklerRoom::bind(&mut runtime, &[crackler], &party, &plan()?, 0)?;
        let stage = Room::default();
        let mut feedback = Vec::new();
        assert!(!stage.run(|s| room.advance(&mut runtime, s, 900 * SECOND, &mut feedback))?);
        assert_eq!(stage.ejected.borrow().len(), 2);
        Ok(())
    }

    #[test]
    fn a_recaptured_death_keeps_its_number() {
        let mut deaths = Vec::new();
        for actor in 0..10_u8 {
            assert_eq!(death_number(&mut deaths, actor), usize::from(actor) + 1);
        }
        assert_eq!(death_number(&mut deaths, 3), 4);
        assert_eq!(active_set(40_000_000, 10_000, 4), 0);
    }
}
