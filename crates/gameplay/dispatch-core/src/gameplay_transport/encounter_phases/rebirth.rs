//! Core part of `gameplay_transport::encounter_phases::rebirth`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::BundleCollisionIndexExt;
use super::*;

#[derive(Debug)]
pub struct Rebirth {
    scope: (
        crate::foundation::RuntimeScopeRefV1,
        crate::foundation::ScopeOwnershipGeneration,
    ),
    boss: ExactActorRef,
    companions: Vec<Option<ExactActorRef>>,
    selected: Option<usize>,
    deadline: u64,
    reverts: Option<u64>,
    won: bool,
    players: Vec<(ExactActorRef, GameSessionId)>,
}

impl Rebirth {
    pub fn bind(
        runtime: &mut ChannelRuntimeV1,
        actors: &[ExactActorRef],
        players: &[(ExactActorRef, GameSessionId)],
        plan: &oteryn_gameplay_quests::quest::world_callbacks::RebirthPhase,
        now_us: u64,
    ) -> Result<Self, CarrierError> {
        let (&boss, companions) = actors.split_first().ok_or(CarrierError::PlanConflict)?;
        if companions.len() != plan.vulnerable_forms.len()
            || !runtime.matches_live_creature_identity(boss, plan.boss.as_bytes())
        {
            return Err(CarrierError::PlanConflict);
        }
        for form in plan.vulnerable_forms.iter().chain(&plan.dormant_forms) {
            runtime.companion_policy(form)?;
        }
        let mut fight = Self {
            scope: runtime.encounter_owner_scope(),
            boss,
            companions: companions.iter().copied().map(Some).collect(),
            selected: None,
            deadline: now_us.saturating_add(u64::from(plan.attempt_ms) * 1000),
            reverts: None,
            won: false,
            players: players.to_vec(),
        };
        fight.arm(runtime, plan.heal)?;
        Ok(fight)
    }

    fn arm(&mut self, runtime: &mut ChannelRuntimeV1, heal: i64) -> Result<(), CarrierError> {
        self.selected = self.companions.iter().position(Option::is_some);
        runtime.arm_encounter_rebirth(
            self.boss,
            self.selected
                .and_then(|index| self.companions[index])
                .map(|anchor| (anchor, heal)),
        )
    }

    pub fn is_current(&self, runtime: &ChannelRuntimeV1) -> bool {
        runtime.encounter_owner_scope() == self.scope
    }

    pub fn contains(&self, actor: ExactActorRef) -> bool {
        self.is_boss(actor) || self.companions.contains(&Some(actor))
    }

    pub(super) fn is_boss(&self, actor: ExactActorRef) -> bool {
        self.boss == actor
    }

    pub fn projected_death(&mut self, actor: ExactActorRef) -> bool {
        if self.is_boss(actor) {
            self.won = true;
        } else if let Some(index) = self
            .companions
            .iter()
            .position(|member| *member == Some(actor))
        {
            self.companions[index] = None;
        }
        self.won
    }

    pub fn victors(
        &self,
        runtime: &ChannelRuntimeV1,
    ) -> Result<Option<&[(ExactActorRef, GameSessionId)]>, CarrierError> {
        if !self.is_current(runtime) {
            return Err(CarrierError::ContentPinWorldMismatch);
        }
        Ok(self.won.then_some(&self.players))
    }

    pub fn advance(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        room: &Encounter,
        cells: &crate::content::NativeEntryMovementCells,
        now_us: u64,
    ) -> Result<bool, CarrierError> {
        let Some(EncounterPhase::Rebirth(plan)) = &room.phase else {
            return Err(CarrierError::PlanConflict);
        };
        let local =
            |at: oteryn_gameplay_quests::quest::world_callbacks::Position| MovementLocalPosition {
                x: i32::from(at.x),
                y: i32::from(at.y),
                floor: -i16::from(at.floor),
            };
        let present = self.players.iter().any(|&(actor, session)| {
            runtime.player_control_facts(actor, session).is_ok()
                && runtime.read_actor_position(actor).is_ok_and(|at| {
                    super::super::quest_callbacks::room_contains(room, at.position())
                })
        });
        if self.won || now_us >= self.deadline || !present {
            if !self.won || now_us >= self.deadline {
                let crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle(index) =
                    cells.index()
                else {
                    return Err(CarrierError::PlanConflict);
                };
                let closed = crate::map::floor::BundleDoors(&index.map().facts);
                let proofs = runtime
                    .positioned_melee_player_rows()?
                    .into_iter()
                    .filter_map(|(actor, expected, session)| {
                        session
                            .filter(|_| {
                                super::super::quest_callbacks::room_contains(
                                    room,
                                    expected.position(),
                                )
                            })
                            .map(|session| (actor, expected, session))
                    })
                    .map(|(actor, expected, session)| {
                        crate::map::floor::prepare_quest_encounter_ejection(
                            runtime,
                            cells,
                            actor,
                            session,
                            expected,
                            local(plan.exit),
                            &closed,
                        )
                        .map_err(|_| CarrierError::PlanConflict)
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                if !proofs.is_empty() {
                    runtime.commit_quest_relocation(proofs, || true)?;
                }
                if runtime.contains_live_creature(self.boss) {
                    runtime.remove_encounter_actor(self.boss)?;
                }
            }
            for actor in &mut self.companions {
                if let Some(live) = actor.filter(|actor| runtime.contains_live_creature(*actor)) {
                    runtime.remove_encounter_actor(live)?;
                    *actor = None;
                }
            }
            // Keep the source timer after victory so uncredited
            // participants are still ejected at the authored deadline.
            return Ok(self.won && present && now_us < self.deadline);
        }
        let Some(index) = self.selected else {
            return Ok(true);
        };
        if let Some(actor) = self.companions[index]
            && runtime
                .borrow_combat_death()
                .committed_lethal_receipt(actor)
                .is_ok()
        {
            self.companions[index] = None;
        }
        let companion = self.companions[index];
        if let Some(due) = self.reverts {
            if companion.is_some() && now_us < due {
                return Ok(true);
            }
            let original = &room.monsters[index + 1];
            self.companions[index] = runtime.commit_encounter_rebirth_step(
                self.boss,
                local(plan.return_to),
                companion,
                companion.map(|_| (plan.dormant_forms[index].as_str(), local(original.position))),
            )?;
            self.reverts = None;
            self.arm(runtime, plan.heal)?;
        } else if let Some(started) = runtime.encounter_rebirth_started(self.boss)
            && companion.is_some()
        {
            self.companions[index] = runtime.commit_encounter_rebirth_step(
                self.boss,
                local(plan.refuge),
                companion,
                Some((
                    &plan.vulnerable_forms[index],
                    local(room.monsters[index + 1].position),
                )),
            )?;
            self.reverts = Some(
                (if started == 0 {
                    now_us
                } else {
                    started.saturating_mul(1000)
                })
                .saturating_add(u64::from(plan.window_ms) * 1000),
            );
        } else if companion.is_none() {
            self.arm(runtime, plan.heal)?;
        }
        Ok(true)
    }
}
