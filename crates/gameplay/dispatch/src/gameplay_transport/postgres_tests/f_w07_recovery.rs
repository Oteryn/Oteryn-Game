use super::fixture::{Harness, debug, id, run};
use super::house_transfer_fixtures::RecoverySource;
use super::soulpit_shared_entry_fixtures::{admit, entry_counts, prepare_source};
use super::{Dependencies, TestResult};
use crate::domain::soulpit::{EncounterEffect, EncounterPhase};
use crate::durability::activity_handoff::ActivityHandoffOwner;
use crate::durability::recovery_evidence_composition::RecoveryEvidenceSubject;
use crate::durability::soulpit::{SoulpitAction, SoulpitStepRequest, SoulpitWriteError};
use crate::foundation::AuthenticatedTransportRefV1;
use crate::foundation::fnd04_verifier::fresh_grant_signing_key_id;
use std::sync::Arc;

#[test]
fn f_w07_soulpit_unacknowledged_entry_recovers_same_instance_and_fences_mastery_postgres()
-> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("f-w07-recovery", || {
        run(async |admin| {
            let h =
                Harness::create_with_admission_seed(admin, "f_w07_recovery", true, false).await?;
            let result: TestResult = async {
                super::reset();
                let evidence = prepare_source(&h).await?;
                let deps = Dependencies::new()?;
                let admitted = admit(&h, &deps, &evidence).await?;
                let seal = h.recovery.seal_current().map_err(debug)?;
                let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
                let old = admitted.destination;
                let owner = ActivityHandoffOwner::new(h.root.clone());
                let candidate = owner.transfer_recovery(deps.admitted.game_session_id)
                    .await?.ok_or("unacknowledged Soulpit successor")?;
                assert!(!candidate.started);
                assert!(!candidate.has_owning_loss);
                assert_eq!(candidate.current_session, old.game_session_id);
                assert_eq!(candidate.runtime_scope, old.runtime_scope);
                let initial = h.root.read_soulpit_encounter(
                    &authority, &h.node, admitted.handoff_id, old.runtime_scope,
                    old.scope_ownership_generation,
                ).await?.ok_or("committed Soulpit encounter")?;
                let mut revision = initial.revision;
                let mut now = initial.encounter.snapshot().started_at_micros;
                for wave in 1..=crate::domain::soulpit::WAVE_COUNT {
                    now += crate::domain::soulpit::SPAWN_DELAY_MICROS;
                    let ids = [1,2,3,4,5,6,7].map(|slot| Some(u64::from(wave) * 100 + slot));
                    let actions = [SoulpitAction::Advance, SoulpitAction::Spawned { wave, monster_ids: ids }]
                        .into_iter().chain(ids.into_iter().flatten().map(|monster_id| SoulpitAction::Defeated { wave, monster_id }));
                    for action in actions {
                        revision = h.root.advance_soulpit(&authority, &h.node, SoulpitStepRequest {
                            handoff_id: admitted.handoff_id,
                            occurrence: id(u8::try_from(150 + revision)?),
                            runtime_scope: old.runtime_scope,
                            scope_ownership_generation: old.scope_ownership_generation,
                            expected_revision: revision,
                            now_micros: now,
                            action,
                            survivors: vec![old],
                        }).await?.revision;
                    }
                    now += crate::domain::soulpit::WAVE_CHECK_DELAY_MICROS - crate::domain::soulpit::SPAWN_DELAY_MICROS;
                    if wave < crate::domain::soulpit::WAVE_COUNT {
                        let next = h.root.advance_soulpit(&authority, &h.node, SoulpitStepRequest {
                            handoff_id: admitted.handoff_id,
                            occurrence: id(u8::try_from(150 + revision)?),
                            runtime_scope: old.runtime_scope,
                            scope_ownership_generation: old.scope_ownership_generation,
                            expected_revision: revision,
                            now_micros: now,
                            action: SoulpitAction::Advance,
                            survivors: vec![old],
                        }).await?;
                        assert_eq!(next.effect, EncounterEffect::WaveStarted { wave: wave + 1 });
                        revision = next.revision;
                    }
                }
                let token = RecoverySource::token(7)?;
                let key = fresh_grant_signing_key_id(&token).ok_or("registered recovery key")?;
                evidence.evidence.refresh_recovery(&h.root, &h.node, &candidate.current.account_id, &key)
                    .await.map_err(debug)?;
                let subject = RecoveryEvidenceSubject::new(&candidate.current.account_id, &key).map_err(debug)?;
                let facts = h.root.verify_registered_recovery(&h.node, &subject, &token, &candidate.current)
                    .await.map_err(debug)?.map_err(debug)?;
                let transport = AuthenticatedTransportRefV1::decode(&[91; 16]).map_err(debug)?;
                let recovered = owner.recover_transfer(
                    &authority, &h.node, candidate, facts, transport, Arc::new(move |scope, generation, _| {
                        scope == old.runtime_scope && generation == old.scope_ownership_generation.get()
                    }),
                ).await?;
                assert_eq!(recovered.current_session, old.game_session_id);
                let current = h.root.read_current_gameplay_fence(&authority, recovered.current_session)
                    .await.map_err(debug)?.ok_or("recovered current gameplay fence")?;
                assert_eq!(current.connection_generation.get(), old.connection_generation.get() + 1);
                assert_eq!(current.runtime_scope, old.runtime_scope);
                assert_eq!(current.scope_ownership_generation, old.scope_ownership_generation);
                assert_eq!(entry_counts(&h).await?, (1,1,1,1));
                let mut terminal = SoulpitStepRequest {
                    handoff_id: admitted.handoff_id,
                    occurrence: id(201),
                    runtime_scope: old.runtime_scope,
                    scope_ownership_generation: old.scope_ownership_generation,
                    expected_revision: revision,
                    now_micros: now,
                    action: SoulpitAction::Advance,
                    survivors: vec![old],
                };
                let rejected = h.root.advance_soulpit(&authority, &h.node, terminal.clone()).await;
                assert!(matches!(rejected, Err(SoulpitWriteError::AuthorityRejected)), "{rejected:?}");
                terminal.survivors = vec![current];
                let completed = h.root.advance_soulpit(&authority, &h.node, terminal.clone()).await?;
                assert!(!completed.replayed);
                assert_eq!(completed.encounter.snapshot().phase, EncounterPhase::Completed);
                let replay = h.root.advance_soulpit(&authority, &h.node, terminal).await?;
                assert!(replay.replayed);
                assert_eq!(replay.revision, completed.revision);
                let grants: (i64, i64) = sqlx::query_as(
                    "SELECT (SELECT count(*) FROM game_soulpit_survival_rewards WHERE handoff_id=encode($1,'hex')::uuid), \
                     (SELECT count(*) FROM game_character_animus_masteries WHERE character_id=encode($2,'hex')::uuid AND species_key=$3)",
                )
                .bind(admitted.handoff_id.as_slice())
                .bind(current.character_id.as_bytes().as_slice())
                .bind(initial.species)
                .fetch_one(&h.pool).await?;
                assert_eq!(grants, (1, 1));
                Ok(())
            }.await;
            let cleanup = h.cleanup().await;
            result?;
            cleanup?;
            eprintln!(
                "POSTGRES_CASE_COMPLETED f_w07_soulpit_unacknowledged_entry_recovers_same_instance_and_fences_mastery_postgres"
            );
            Ok(())
        })
    })
}
