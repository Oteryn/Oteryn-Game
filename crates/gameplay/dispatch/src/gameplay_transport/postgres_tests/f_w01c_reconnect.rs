use super::TestResult;
use super::e2e_eqp_wire::publish_loss;
use super::fixture::debug;
use super::house_transfer_fixtures::{RecoverySource, prepare_owned_session, resume_same_session};
use super::loop_monster_fixtures::fixture::{dependencies, run_case};
use super::srx3_native_source_cast_fixtures::drain_ready_monster_melee_at;
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::gameplay_transport::{
    ComposedFreshAdmission, connection::AdmittedSession, item_fence_of,
    last_position::AdmissionPosition,
};
use oteryn_protocol_oteryn::{
    MessageType, actor_spell, decode_snapshot_chunk, decode_wire_envelope,
};

#[test]
fn w01c_successor_observes_committed_melee_damage_once_when_the_update_was_lost() -> TestResult {
    run_case(async |harness| {
        prepare_owned_session(harness).await?;
        let recovery = RecoverySource::start(harness).await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = crate::foundation::WorldId::decode(&super::fixture::id(42)).map_err(debug)?;
        let (controller, pin) =
            crate::content::native_gameplay::test_support::activated_loop_monster(world, false);
        let active = controller.active().ok_or("active native generation")?;
        let (deps, _) = dependencies(active, &pin)?;
        let mut owner = deps.owner(harness, &authority);
        owner.evidence = &recovery.evidence;
        owner.active_generation = Some(active);
        owner.movement_cells = deps.room.movement_cells().into();
        let mut prior = deps.admitted;
        let session = prior.game_session_id;
        let actor = prior.runtime_actor.ok_or("admitted actor")?;
        prior.item_fence = item_fence_of(
            FreshAdmissionStore::from_root(harness.root.clone())
                .current_session_at(session)
                .await?
                .0,
        );
        prior.first_entry = crate::gameplay_transport::connection::FirstEntryOutcome::Positioned;
        owner.states.command_ingress.admit(session);
        deps.initialize_player(&owner, actor, session).await;
        let fence = owner
            .current_monk_fence(session)
            .await
            .map_err(debug)?
            .ok_or("vitals save fence")?;
        assert!(owner.track_restored(session, actor, &AdmissionPosition::FirstLogin, fence));

        // Deliberately leave the predecessor without a post-hit wire update.
        let original = vitals(&owner, prior).await?;
        let start = owner.owner_now().get() + 10_000_000;
        let mut committed = None;
        for tick in 0..32 {
            let now = start + tick * 1_000_000;
            drain_ready_monster_melee_at(&owner, now).await?;
            let after = vitals(&owner, prior).await?;
            if after != original {
                assert!((1..=8).contains(&(original.0 - after.0)));
                assert_eq!(after.1, original.1 + 1);
                committed = Some((now, after));
                break;
            }
        }
        let (hit_at, after_hit) = committed.ok_or("the Rat committed a positive native hit")?;
        assert_eq!(owner.write_due_last_positions(true).await, 0);
        let durable = sqlx::query_as::<_, (i64, i64)>(
            "SELECT health::bigint, write_sequence::bigint FROM game_character_last_positions WHERE character_id = encode($1,'hex')::uuid",
        )
        .bind(super::fixture::id(41).as_slice())
        .fetch_one(&harness.pool)
        .await?;
        assert_eq!(durable.0, i64::from(after_hit.0));

        publish_loss(&owner, prior).await?;
        let token = RecoverySource::token(93)?;
        let mut successor = resume_same_session(
            &owner,
            session,
            &token,
            93,
            prior.continuity.selected_capabilities.as_slice(),
        )
        .await?;
        assert_eq!(
            successor.continuity.connection_generation,
            prior.continuity.connection_generation + 1
        );
        assert_eq!(successor.runtime_actor, prior.runtime_actor);
        assert_eq!(vitals(&owner, successor).await?, after_hit);

        // A second owner turn at the original attack deadline cannot charge the
        // successor again, even though the old connection never saw the hit.
        drain_ready_monster_melee_at(&owner, hit_at).await?;
        assert_eq!(vitals(&owner, successor).await?, after_hit);
        let mut frames = Vec::new();
        super::boss_activity_fixtures::capture_current_snapshot(
            &owner,
            &mut successor,
            &mut frames,
        )
        .await?;
        let mut wire_health = Vec::new();
        for frame in frames {
            let envelope = decode_wire_envelope(&frame).map_err(debug)?;
            assert_eq!(
                envelope.connection_generation(),
                successor.continuity.connection_generation
            );
            if envelope.message_type() == MessageType::SnapshotChunk {
                let (_, domains) = decode_snapshot_chunk(envelope.payload()).map_err(debug)?;
                for domain in domains {
                    if domain.domain_id == actor_spell::STATE_DOMAIN_ACTOR_VITALS {
                        wire_health.push(
                            actor_spell::decode_actor_vitals(domain.payload)
                                .map_err(debug)?
                                .health,
                        );
                    }
                }
            }
        }
        assert_eq!(wire_health, [after_hit.0]);
        let saved = sqlx::query_as::<_, (i64, i64)>(
            "SELECT health::bigint, write_sequence::bigint FROM game_character_last_positions WHERE character_id = encode($1,'hex')::uuid",
        )
        .bind(super::fixture::id(41).as_slice())
        .fetch_one(&harness.pool)
        .await?;
        assert_eq!(saved, durable);
        eprintln!(
            "POSTGRES_CASE_COMPLETED w01c_successor_observes_committed_melee_damage_once_when_the_update_was_lost"
        );
        Ok(())
    })
}

async fn vitals(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult<(u32, u64)> {
    let runtime = owner.runtime.lock().await;
    let states = owner.states.spell_states.lock().await;
    let actor = admitted.runtime_actor.ok_or("admitted actor")?;
    let state = states
        .get(&runtime, actor, admitted.game_session_id)
        .ok_or("admitted player vitals")?;
    Ok((state.vitals().health, state.revision()))
}
