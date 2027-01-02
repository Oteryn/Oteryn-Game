//! Health-gated wards on the shared source encounter owner.

use super::*;
use oteryn_gameplay_domain::domain::condition::ConditionValues;
use oteryn_gameplay_domain::domain::condition::DotElement;
use oteryn_gameplay_foundation::foundation::condition::ApplicationFacts;
use oteryn_gameplay_foundation::foundation::condition::ConditionDefinition;
use oteryn_gameplay_foundation::foundation::condition::ConditionProvenance;
use oteryn_gameplay_foundation::foundation::condition::ConditionSourceKind;
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_gameplay_quests::quest::world_callbacks::WardWaves;
use oteryn_simulation_determinism::DecisionOccurrenceId;
use oteryn_simulation_determinism::GameplayDecisionRoot;

const CURSE: &str = "environment.encounter-curse";

#[derive(Debug)]
pub struct Ward {
    actor: ExactActorRef,
    position: MovementLocalPosition,
    remaining: u64,
    add: ExactActorRef,
    hits_seen: u64,
}

#[derive(Debug)]
pub struct FightState {
    pub boss: ExactActorRef,
    config: WardWaves,
    maximum: i64,
    wave: usize,
    wards: Vec<Ward>,
    deadline: u64,
    victory_exit: Option<u64>,
    curse_wave: usize,
    won: bool,
}

fn local(at: Position) -> MovementLocalPosition {
    MovementLocalPosition {
        x: at.x.into(),
        y: at.y.into(),
        floor: -i16::from(at.floor),
    }
}

fn health_floor(maximum: i64, threshold: u8) -> i64 {
    (maximum / 100 * i64::from(threshold) + maximum % 100 * i64::from(threshold) / 100).max(1)
}

fn nearby(lhs: MovementLocalPosition, rhs: MovementLocalPosition, radius: u8) -> bool {
    lhs.floor == rhs.floor && lhs.x.abs_diff(rhs.x).max(lhs.y.abs_diff(rhs.y)) <= u32::from(radius)
}

impl FightState {
    pub fn bind(
        runtime: &mut ChannelRuntimeV1,
        boss: ExactActorRef,
        config: &WardWaves,
        now: u64,
    ) -> Result<Self, CarrierError> {
        let (_, maximum, _) = runtime.encounter_health_and_hits(boss)?;
        runtime.set_encounter_health_floor(boss, health_floor(maximum, config.thresholds[0]))?;
        runtime.companion_policy(&config.ward_creature)?;
        runtime.companion_policy(&config.add_creature)?;
        Ok(Self {
            boss,
            config: config.clone(),
            maximum,
            wave: 0,
            wards: Vec::new(),
            deadline: now.saturating_add(u64::from(config.time_limit_ms) * 1_000),
            victory_exit: None,
            curse_wave: 0,
            won: false,
        })
    }

    pub fn projected_death(&mut self, actor: ExactActorRef) -> bool {
        if actor == self.boss && self.wave == self.config.thresholds.len() {
            self.won = true;
        }
        self.won
    }

    pub fn won(&self) -> bool {
        self.won
    }

    pub fn advance(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        room: &Encounter,
        states: &ChannelSpellStates,
        cells: &crate::content::NativeEntryMovementCells,
        now: u64,
    ) -> Result<bool, CarrierError> {
        let players: Vec<_> = runtime
            .positioned_melee_player_rows()?
            .into_iter()
            .filter(|(_, at, session)| {
                session.is_some()
                    && super::super::quest_callbacks::room_contains(room, at.position())
            })
            .collect();
        let deadline = if self.won {
            *self.victory_exit.get_or_insert_with(|| {
                now.saturating_add(u64::from(self.config.victory_exit_ms) * 1_000)
            })
        } else {
            self.deadline
        };
        if !players.iter().any(|(actor, _, _)| !states.is_dead(*actor))
            || now >= deadline
            || (!self.won && !runtime.contains_live_creature(self.boss))
        {
            eject_room(runtime, cells, players, local(self.config.exit))?;
            for actor in self
                .wards
                .iter()
                .flat_map(|ward| [ward.actor, ward.add])
                .chain([self.boss])
            {
                if runtime.contains_live_creature(actor) {
                    runtime.remove_encounter_actor(actor)?;
                }
            }
            return Ok(false);
        }
        let Some(&threshold) = self.config.thresholds.get(self.wave) else {
            return Ok(true);
        };
        if self.wards.is_empty() {
            let (health, _, _) = runtime.encounter_health_and_hits(self.boss)?;
            if health > health_floor(self.maximum, threshold) {
                return Ok(true);
            }
            let ward_health = runtime
                .companion_policy(&self.config.ward_creature)?
                .maximum_health;
            let add_health = runtime
                .companion_policy(&self.config.add_creature)?
                .maximum_health;
            let spawns: Vec<_> = self
                .config
                .wards
                .iter()
                .zip(&self.config.add_spawns)
                .flat_map(|(&ward, &add)| {
                    [
                        (self.config.ward_creature.as_str(), ward_health, local(ward)),
                        (self.config.add_creature.as_str(), add_health, local(add)),
                    ]
                })
                .collect();
            if spawns
                .iter()
                .any(|&(_, _, at)| !placement(cells, runtime, at))
            {
                return Err(CarrierError::PlanConflict);
            }
            let actors = runtime.commit_quest_creature_spawn(&spawns)?;
            for (pair, &position) in actors.as_chunks::<2>().0.iter().zip(&self.config.wards) {
                runtime.lock_encounter_ward(pair[0])?;
                runtime.track_encounter_hits_near(
                    pair[1],
                    local(position),
                    self.config.reflection_range,
                )?;
                self.wards.push(Ward {
                    actor: pair[0],
                    position: local(position),
                    remaining: u64::from(self.config.hits_per_ward),
                    add: pair[1],
                    hits_seen: 0,
                });
            }
            return Ok(true);
        }
        let full = u64::from(self.config.hits_per_ward);
        for (ward, &spawn) in self.wards.iter_mut().zip(&self.config.add_spawns) {
            if ward.remaining == 0 {
                continue;
            }
            let contact = players
                .iter()
                .any(|(_, at, _)| nearby(at.position(), ward.position, 1));
            if let Ok((_, _, hits)) = runtime.encounter_health_and_hits(ward.add) {
                let reflected = hits.saturating_sub(ward.hits_seen);
                let remaining = if contact {
                    full
                } else {
                    ward.remaining.saturating_sub(reflected)
                };
                if remaining == 0 {
                    runtime.remove_encounter_actor(ward.actor)?;
                }
                ward.remaining = remaining;
                ward.hits_seen = hits;
                if remaining == 0 {
                    continue;
                }
            }
            if !runtime.contains_live_creature(ward.add) {
                let at = local(spawn);
                if !placement(cells, runtime, at) {
                    return Err(CarrierError::PlanConflict);
                }
                let health = runtime
                    .companion_policy(&self.config.add_creature)?
                    .maximum_health;
                let actors = runtime.commit_quest_creature_spawn(&[(
                    &self.config.add_creature,
                    health,
                    at,
                )])?;
                ward.add = actors[0];
                runtime.track_encounter_hits_near(
                    ward.add,
                    ward.position,
                    self.config.reflection_range,
                )?;
                ward.hits_seen = 0;
            }
        }
        if self.wards.iter().all(|ward| ward.remaining == 0) {
            for ward in &self.wards {
                if runtime.contains_live_creature(ward.add) {
                    runtime.remove_encounter_actor(ward.add)?;
                }
            }
            let floor = self
                .config
                .thresholds
                .get(self.wave + 1)
                .map_or(0, |&next| health_floor(self.maximum, next));
            runtime.set_encounter_health_floor(self.boss, floor)?;
            self.wave += 1;
            self.wards.clear();
        }
        Ok(true)
    }

    pub fn take_curse(&mut self) -> Option<Curse> {
        if self.wards.is_empty() || self.curse_wave > self.wave {
            return None;
        }
        self.curse_wave = self.wave + 1;
        Some(Curse {
            interval: self.config.curse_interval_ms,
            percent: self.config.curse_damage_percent,
            ticks: self.config.curse_ticks,
        })
    }
}

#[derive(Clone, Copy)]
pub struct Curse {
    interval: u32,
    percent: u8,
    ticks: u8,
}

impl Curse {
    pub fn apply(
        self,
        runtime: &ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        actor: ExactActorRef,
        session: GameSessionId,
        now: u64,
    ) -> Option<()> {
        let state = states.get_mut(runtime, actor, session)?;
        if state.vitals().health == 0 {
            return None;
        }
        let damage = u32::try_from(
            u64::from(state.character_facts().max_health) * u64::from(self.percent) / 100,
        )
        .ok()?
        .max(1);
        let total = damage.checked_mul(u32::from(self.ticks))?;
        let definition = ConditionDefinition::new(
            CURSE,
            1,
            ConditionValues::DamageOverTime {
                element: DotElement::Cursed,
                total_min: total,
                total_max: total,
                per_tick: damage,
                interval_ms: self.interval,
                delayed: true,
            },
        )?;
        let root = GameplayDecisionRoot::from_bytes(runtime.content_pin().server_artifact_digest());
        let facts = ApplicationFacts {
            now,
            base_speed: 1,
            mana_shield_capacity: 0,
            target_reentry_protected: false,
            source_reentry_protected: false,
            target_is_player: true,
            decision_root: &root,
            occurrence: DecisionOccurrenceId::from_bytes(actor.placement_identity()),
        };
        let (mut next, _) = state.stage_environment_field_contact(
            CURSE.into(),
            &definition,
            &facts,
            DotElement::Cursed,
            |_, _, _, _| None,
        )?;
        next.source_set_batch_revision(state.revision().checked_add(1)?);
        *state = next;
        Some(())
    }
}

pub fn is_curse(provenance: &ConditionProvenance<String>) -> bool {
    provenance.source_kind == ConditionSourceKind::Field
        && provenance.source.as_deref() == Some(CURSE)
        && provenance.definition_key == CURSE
        && provenance.lineage.is_none()
}
