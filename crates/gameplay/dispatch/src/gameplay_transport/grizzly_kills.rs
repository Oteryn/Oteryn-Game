//! Grizzly and personal native-goal capture on the existing kill queue. The most-damage principal and
//! the task runs observed at death never change while a delayed settlement is retried.
//! Crystal 201189f `creaturescripts_monster_kill.lua:18-56`, `party.lua:129-139`.

#[cfg(test)]
use std::sync::Arc;
mod encounters;
pub(super) use encounters::{KosheiVisitClaim, PreparedEncounter};
mod guardians;
pub(super) use guardians::note_projected_death as note_guardian_death;
pub(super) mod native_goals;

#[cfg(test)]
use oteryn_gameplay_quests::quest::grizzly_adams::GrizzlyAction;

use super::ComposedFreshAdmission;
use super::kill_reward::{KillSettlementQueue, PendingKillSettlement, SettleReport};
use crate::durability::DurabilityError;
#[cfg(test)]
use crate::foundation::PartySnapshot;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId};

#[cfg(test)]
use oteryn_gameplay_dispatch_core::gameplay_transport::grizzly_kills::TaskSnapshot;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::grizzly_kills::participants;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::grizzly_kills::{
    EncounterCredit, FrozenGrizzlyDeath,
};
#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::grizzly_kills::{
    GrizzlyCaptureCache, freeze_encounter_credit,
};
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::grizzly_kills::{
    capture, retain_library_room_credit, tracks_creature, tracks_native_creature,
};
#[cfg(test)]
use oteryn_gameplay_dispatch_quests::gameplay_transport::grizzly_kills::{
    capture_native, freeze, freeze_at,
};

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn refresh_grizzly_kill_snapshot(&self, session: GameSessionId) {
        self.quests().refresh_grizzly_kill_snapshot(session).await;
    }

    pub(super) fn refresh_grizzly_kill_snapshot_in_runtime(
        &self,
        runtime: &ChannelRuntimeV1,
        session: GameSessionId,
        queue: &KillSettlementQueue,
    ) {
        self.quests()
            .refresh_grizzly_kill_snapshot_in_runtime(runtime, session, queue);
    }

    pub(super) fn refresh_grizzly_kill_snapshot_in_turn(
        &self,
        runtime: &ChannelRuntimeV1,
        session: GameSessionId,
    ) -> bool {
        self.quests()
            .refresh_grizzly_kill_snapshot_in_turn(runtime, session)
    }
}

pub(super) async fn settle(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    entry: &PendingKillSettlement,
    ordinary: impl std::future::Future<Output = Result<SettleReport, DurabilityError>>,
) -> Result<SettleReport, DurabilityError> {
    oteryn_gameplay_dispatch_quests::gameplay_transport::grizzly_kills::settle(
        &admission.quests(),
        entry,
        ordinary,
    )
    .await
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "grizzly_kills/tests.rs"]
mod tests;

pub(super) fn capture_encounter_admission(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    runtime: &ChannelRuntimeV1,
    players: &[(ExactActorRef, GameSessionId)],
) -> Result<Vec<EncounterCredit>, crate::foundation::CarrierError> {
    oteryn_gameplay_dispatch_quests::gameplay_transport::grizzly_kills::capture_encounter_admission(
        &owner.quests(),
        runtime,
        players,
    )
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod encounter_credit_tests {
    use super::*;
    use crate::foundation::*;
    use oteryn_gameplay_entities::carrier::{ActorState, LocalPosition};

    fn id(tag: u8) -> [u8; 16] {
        [1, 0, 0, 0, 0, tag, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, tag]
    }

    #[test]
    fn admitted_damage_dealers_get_credit_without_last_hit_and_outside_principal_does_not()
    -> Result<(), CarrierError> {
        let world = WorldId::decode(&id(1)).map_err(|_| CarrierError::PlanConflict)?;
        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            world,
            ChannelId::decode(&id(2)).map_err(|_| CarrierError::PlanConflict)?,
            NodeId::decode(&id(3)).map_err(|_| CarrierError::PlanConflict)?,
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            8,
            ChannelContentPin::test(world),
        )?;
        let mut credits = Vec::new();
        for tag in 4..=6 {
            let session =
                GameSessionId::decode(&id(tag)).map_err(|_| CarrierError::PlanConflict)?;
            let character =
                CharacterId::decode(&id(tag + 10)).map_err(|_| CarrierError::PlanConflict)?;
            let lease = crate::foundation::CharacterLease::new(character, 1)
                .map_err(|_| CarrierError::PlanConflict)?;
            let (carrier, continuity) = runtime.encounter_parts_mut();
            let actor = carrier.admit_bound_test_attacker(continuity, session, lease)?;
            runtime.initialize_pinned_test_position(
                actor,
                MovementLocalPosition {
                    x: 100,
                    y: 100,
                    floor: 7,
                },
            )?;
            let source = PartySnapshot {
                world: *world.as_bytes(),
                character: *character.as_bytes(),
                party_id: None,
                revision: None,
                leader: None,
                shared_xp_enabled: false,
                members: Vec::new(),
                observed_database_micros: 1,
            };
            runtime.project_world_party(actor, session, source.clone())?;
            credits.push(EncounterCredit {
                actor,
                session,
                character: *character.as_bytes(),
                lease_generation: 1,
                observed_revision: 1,
                source,
                counters: vec!["oteryn:quest-transition/native-kills/cults-essence"],
            });
        }
        let shares: Vec<_> = credits
            .iter()
            .enumerate()
            .map(|(i, p)| {
                Ok(crate::foundation::RewardDamageShare {
                    character: CharacterId::decode(&p.character)
                        .map_err(|_| CarrierError::PlanConflict)?,
                    total: (i as u64 + 1) * 10,
                    summon: 0,
                    lease_generation: Some(p.lease_generation),
                    session: Some(p.session),
                    last_damage_at_ms: Some(1),
                })
            })
            .collect::<Result<Vec<_>, CarrierError>>()?;
        let target = ExactActorRef(runtime.admit_encounter_fixture_actor(
            ActorState(0),
            "oteryn:creature.essence_of_malice",
            100,
            Some(LocalPosition {
                x: 101,
                y: 100,
                floor: 7,
            }),
        )?);
        let outsider = &credits[2];
        runtime
            .borrow_exact_actor_commit()
            .commit_damage_for_bound_attacker(
                target,
                outsider.actor,
                CommandRef::new(
                    outsider.session,
                    CommandId::new(1).map_err(|_| CarrierError::PlanConflict)?,
                ),
                0,
                OwnerDamageCommand {
                    target: b"oteryn:creature.essence_of_malice",
                    occurrence: b"phase",
                    binding: b"phase",
                    damage: 100,
                },
            )?;
        let mut death = runtime.borrow_combat_death();
        let lethal = death.committed_lethal_receipt(target)?;
        death.project_committed_lethal(lethal)?;
        let states = super::super::actor_spell::ChannelSpellStates::default();
        let result = freeze_encounter_credit(
            &runtime,
            &states,
            "oteryn:creature.essence_of_malice",
            &credits[..2],
            &shares,
            None,
        );
        assert_eq!(result.len(), 2);
        assert!(
            result
                .iter()
                .all(|recipient| recipient.character != outsider.character)
        );
        use oteryn_gameplay_quests::quest::source_deaths::{
            ARBAZILOTH_ENRAGED, is_arbaziloth_hard_counter,
        };
        let enraged = ExactActorRef(runtime.admit_encounter_fixture_actor(
            ActorState(0),
            ARBAZILOTH_ENRAGED,
            100,
            Some(LocalPosition {
                x: 102,
                y: 100,
                floor: 7,
            }),
        )?);
        for (participant, damage) in credits.iter().zip([20, 30, 50]) {
            runtime
                .borrow_exact_actor_commit()
                .commit_damage_for_bound_attacker(
                    enraged,
                    participant.actor,
                    CommandRef::new(
                        participant.session,
                        CommandId::new(2).map_err(|_| CarrierError::PlanConflict)?,
                    ),
                    0,
                    OwnerDamageCommand {
                        target: ARBAZILOTH_ENRAGED.as_bytes(),
                        occurrence: b"hard-win",
                        binding: b"hard-win",
                        damage,
                    },
                )?;
        }
        let mut death = runtime.borrow_combat_death();
        let lethal = death.committed_lethal_receipt(enraged)?;
        death.project_committed_lethal(lethal)?;
        let (occurrence, _) = death.projected_death(enraged)?;
        let hard_shares = death.reward_damage_shares(enraged)?;
        let hard = freeze_encounter_credit(
            &runtime,
            &states,
            ARBAZILOTH_ENRAGED,
            &credits[..2],
            &hard_shares,
            Some(occurrence),
        );
        for admitted in &credits[..2] {
            assert_eq!(
                hard.iter()
                    .filter(|recipient| {
                        recipient.character == admitted.character
                            && is_arbaziloth_hard_counter(&recipient.death.transition)
                    })
                    .count(),
                1,
            );
        }
        assert!(
            hard.iter()
                .all(|recipient| recipient.character != credits[2].character)
        );

        runtime.remove_test_actor(credits[0].actor)?;
        let result = freeze_encounter_credit(
            &runtime,
            &states,
            "oteryn:creature.essence_of_malice",
            &credits[..2],
            &shares,
            None,
        );
        assert_eq!(
            result.len(),
            1,
            "a retired admitted actor cannot credit its replacement"
        );
        Ok(())
    }
}
