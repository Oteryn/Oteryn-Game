//! A bounded source party rite reuses native group movement and altar receipts.
use super::*;
use crate::content::spell_data::Vocation;
use crate::durability::quest_world_callback::QuestWorldPartyMember;

pub(super) struct Member {
    actor: ExactActorRef,
    session: GameSessionId,
    expected: MovementPositionSnapshot,
}
pub(super) struct Plan<P> {
    pub(super) proofs: Vec<P>,
    members: Vec<Member>,
}
impl<P: crate::foundation::SourceStepCommitProof> Plan<P> {
    pub(super) fn paid_arrivals(
        &self,
        owner: &ComposedFreshAdmission<'_, '_, '_>,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
    ) -> Option<Vec<PaidArrival>> {
        self.proofs
            .iter()
            .zip(&self.members)
            .map(|(proof, member)| owner.paid_arrival(runtime, states, member.session, proof))
            .collect()
    }
}

impl<P> Plan<P> {
    pub(super) fn context(
        &self,
        owner: &ComposedFreshAdmission<'_, '_, '_>,
        initiator: GameSessionId,
        callback: &Callback,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        fences: Vec<CurrentCharacterGameplayFence>,
    ) -> Option<Vec<QuestWorldPartyMember>> {
        if fences.len() != self.members.len() {
            return None;
        }
        let mut result = Vec::new();
        for (member, fence) in self.members.iter().zip(fences) {
            if runtime.read_actor_position(member.actor) != Ok(member.expected)
                || !runtime
                    .player_control_facts(member.actor, member.session)
                    .is_ok_and(|facts| facts.control_loss.is_none())
                || !states.current_cooldown_transport(
                    member.actor,
                    member.session,
                    fence.connection_generation.get(),
                )
                || fence.runtime_scope != runtime.binding().runtime_scope()
                || fence.scope_ownership_generation != runtime.binding().scope_generation()
                || !owner.paid_callback_can_start(member.session, initiator, |pending| {
                    pending.callback == callback.key
                        && pending.participants.contains(&member.session)
                })
            {
                return None;
            }
            let lease = runtime
                .bound_attacker_lease(member.actor, member.session)
                .ok()?;
            if lease.character_id().as_bytes() != fence.character_id.as_bytes()
                || lease.generation() != fence.character_lease_generation
            {
                return None;
            }
            result.push(QuestWorldPartyMember {
                character: *fence.character_id.as_bytes(),
                session: *member.session.as_bytes(),
                connection_generation: fence.connection_generation.get(),
                lease_generation: fence.character_lease_generation,
                scope_generation: fence.scope_ownership_generation.get(),
                actor_placement: member.actor.placement_identity(),
                movement_revision: member.expected.revision(),
            });
        }
        Some(result)
    }

    pub(super) fn sessions(&self) -> Vec<GameSessionId> {
        self.members.iter().map(|m| m.session).collect()
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn prepare_party_transfer<'a>(
        &'a self,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        closed: &'a dyn crate::map::floor::CellBlocker,
        callback: &Callback,
        initiator: GameSessionId,
    ) -> Result<Plan<impl crate::foundation::SourceStepCommitProof + 'a>, UseDisposition> {
        let party = callback
            .effects
            .party_transfer
            .as_ref()
            .ok_or(UseDisposition::Rejected)?;
        let census = runtime
            .positioned_melee_census()
            .map_err(|_| UseDisposition::Rejected)?;
        if let Some(admission) = &party.carried_admission
            && (self
                .states
                .quest_callbacks
                .timed
                .lock()
                .map_or(true, |timed| {
                    timed.iter().any(|memo| {
                        memo.callback
                            .effects
                            .shared_latch
                            .as_ref()
                            .is_some_and(|latch| {
                                latch.room_min == admission.room_min
                                    && latch.room_max == admission.room_max
                            })
                    })
                })
                || !census.iter().any(|(_, at, session)| {
                    *session == Some(initiator) && at.position() == local(admission.initiator)
                })
                || census.iter().any(|(_, at, session)| {
                    session.is_some()
                        && native(at.position()).is_some_and(|at| {
                            at.floor == admission.room_min.floor
                                && (admission.room_min.x..=admission.room_max.x).contains(&at.x)
                                && (admission.room_min.y..=admission.room_max.y).contains(&at.y)
                        })
                }))
        {
            return Err(UseDisposition::Rejected);
        }
        let mut members = Vec::new();
        let mut proofs = Vec::new();
        for station in &party.stations {
            let mut occupants = census
                .iter()
                .filter(|(_, at, _)| at.position() == local(station.from));
            let Some(&(actor, expected, Some(session))) = occupants.next() else {
                return Err(UseDisposition::Rejected);
            };
            let state = states
                .get(runtime, actor, session)
                .ok_or(UseDisposition::Rejected)?;
            let Some(base) = base_vocation(state.source_party_vocation()) else {
                return Err(UseDisposition::Rejected);
            };
            if occupants.next().is_some()
                || base != station.vocation
                || states.is_dead(actor)
                || !states.spell_idle(runtime, actor, session)
                || !runtime
                    .player_control_facts(actor, session)
                    .is_ok_and(|f| f.control_loss.is_none())
                || runtime.bound_attacker_lease(actor, session).is_err()
                || !self.paid_callback_can_start(session, initiator, |pending| {
                    pending.callback == callback.key && pending.participants.contains(&session)
                })
                || !self.states.player_trades.physical(session, None)
                || self.party_member_has_foreign_pending(session, initiator)
            {
                return Err(UseDisposition::Rejected);
            }
            let blocked =
                super::super::pvp_live::pz_blocked(states, actor, session, self.owner_now());
            let proof = crate::map::floor::prepare_quest_callback_teleport(
                runtime,
                &self.movement_cells,
                actor,
                session,
                expected,
                local(station.to),
                blocked,
                closed,
            )
            .map_err(|_| UseDisposition::NotPossible)?;
            members.push(Member {
                actor,
                session,
                expected,
            });
            proofs.push(proof);
        }
        Ok(Plan { proofs, members })
    }

    pub(super) async fn party_fences<P>(
        &self,
        plan: &Plan<P>,
    ) -> Option<Vec<CurrentCharacterGameplayFence>> {
        let mut fences = Vec::with_capacity(plan.members.len());
        for member in &plan.members {
            fences.push(self.current_quest_fence(member.session).await.ok()??);
        }
        Some(fences)
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "one owner turn projects the prepared exact party and lever"
    )]
    pub(super) fn commit_party_transfer<P: crate::foundation::SourceStepCommitProof>(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        map: &BundleMap,
        plan: Plan<P>,
        key: u64,
        revision: u64,
        after: crate::map::view::EntryFacts,
        close: bool,
        initiator: GameSessionId,
        optional_pvp: Option<bool>,
    ) -> UseDisposition {
        let Ok(snapshots) = runtime.commit_source_steps_and_project(plan.proofs, || {
            map.facts
                .apply_quest_callback(key, revision, after, &[], &[], close, None)
        }) else {
            return UseDisposition::Rejected;
        };
        for (member, snapshot) in plan.members.into_iter().zip(snapshots) {
            states.stage_special_movement_step(
                runtime,
                map,
                member.actor,
                member.session,
                self.owner_now().get(),
                Some(member.expected.position()),
                snapshot.position(),
                optional_pvp,
            );
            states.stage_underwater_step(
                runtime,
                member.actor,
                member.session,
                self.owner_now().get(),
                underwater(map, member.expected.position()),
                underwater(map, snapshot.position()),
            );
            if let Some(at) = native(snapshot.position()) {
                map.facts.emit_movement_effect(at, 11);
            }
            if let Some(at) = native(member.expected.position()) {
                map.facts.emit_movement_effect(at, 3);
            }
        }
        if let Ok(mut pending) = self.states.quest_callbacks.records.lock() {
            pending.remove(&initiator);
        }
        UseDisposition::Committed
    }

    fn party_member_has_foreign_pending(
        &self,
        member: GameSessionId,
        initiator: GameSessionId,
    ) -> bool {
        if self.states.grizzly_boss.has_pending(member)
            || self
                .states
                .quest_callbacks
                .soul_rewards
                .lock()
                .map_or(true, |p| p.contains_key(&member))
        {
            return true;
        }
        self.states
            .quest_callbacks
            .records
            .lock()
            .map_or(true, |p| {
                p.iter().any(|(owner, pending)| {
                    *owner != initiator
                        && (*owner == member || pending.participants.contains(&member))
                })
            })
    }
}

pub(super) fn base_vocation(vocation: Vocation) -> Option<&'static str> {
    Some(match vocation {
        Vocation::Druid | Vocation::ElderDruid => "druid",
        Vocation::Sorcerer | Vocation::MasterSorcerer => "sorcerer",
        Vocation::Paladin | Vocation::RoyalPaladin => "paladin",
        Vocation::Knight | Vocation::EliteKnight => "knight",
        Vocation::Monk | Vocation::ExaltedMonk => "monk",
        Vocation::None => return None,
    })
}
