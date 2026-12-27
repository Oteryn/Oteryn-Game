//! Core part of `gameplay_transport::encounter_phases::crackler_vortex`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::BundleCollisionIndexExt;
use super::stage::Cue;
use super::stage::Stage;
use super::stage::YELL;
use super::*;
use oteryn_gameplay_entities::carrier::encounter_damage::EncounterDamageRule;
use oteryn_gameplay_quests::quest::world_callbacks::CracklerVortex;
use oteryn_gameplay_quests::quest::world_callbacks::Position;

const POLARIZING: &str = "Your presence begins to polarize the area!";

pub const CHARGED: &str = "You have reached enough charges to pass further into the destruction!";

const POLARIZE_EFFECT: u16 = 48;

#[derive(Debug)]
pub struct CracklerRoom {
    pub plan: CracklerVortex,
    scope: (
        crate::foundation::RuntimeScopeRefV1,
        crate::foundation::ScopeOwnershipGeneration,
    ),
    base: String,
    actors: Vec<ExactActorRef>,
    started: u64,
    deadline: u64,
    pub deaths: Vec<ExactActorRef>,
    /// The pad set now showing the active item.
    lit: Option<usize>,
    /// Who stood on which active pad at the last tick.
    standing: Vec<(ExactActorRef, MovementLocalPosition)>,
    polarized: bool,
    charged: bool,
    pub cues: Vec<Cue>,
}

impl CracklerRoom {
    pub fn bind(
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

    pub fn is_current(&self, runtime: &ChannelRuntimeV1) -> bool {
        runtime.encounter_owner_scope() == self.scope
    }

    pub fn contains(&self, actor: ExactActorRef) -> bool {
        self.actors.contains(&actor)
    }

    /// The death transition this kill must not credit, if any.
    pub fn withheld_transition(&mut self, actor: ExactActorRef, creature: &str) -> Option<&str> {
        if creature == self.plan.polarized_creature
            && death_number(&mut self.deaths, actor) == usize::from(self.plan.kills)
        {
            self.charged = true;
            return None;
        }
        Some(&self.plan.transition)
    }

    pub fn advance(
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

pub fn active_set(elapsed_us: u64, rotation_ms: u32, sets: usize) -> usize {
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
pub fn death_number<T: PartialEq + Copy>(deaths: &mut Vec<T>, actor: T) -> usize {
    if let Some(index) = deaths.iter().position(|dead| *dead == actor) {
        return index + 1;
    }
    deaths.push(actor);
    deaths.len()
}
