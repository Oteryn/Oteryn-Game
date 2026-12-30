use std::time::Duration;

use super::bosstiary_fixtures::{death, settle};
use super::death_ml_loss_composed_fixtures::{current_fence, production_generation_with_pin};
use super::fixture::{Harness, debug, id};
use super::house_transfer_fixtures::{RecoverySource, prepare_owned_session};
use super::kill_reward_e2e_fixtures::scenario_thread;
use super::{Dependencies, TestResult};
use crate::foundation::{AuthenticatedTransportRefV1, WorldId};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    ControlLossResult, FirstEntryOutcome, FreshAdmissionAuthority, ResumeAttempt,
};
use oteryn_protocol_oteryn::cyclopedia_tracker::{
    CAPABILITY_CYCLOPEDIA_TRACKER_V1, COMMAND_TYPE_BOSSTIARY_TRACKER, TrackerAction,
    TrackerRequest, TrackerSnapshot, decode_domain_snapshot,
};

#[test]
fn replayed_death_after_lost_tracker_delta_rejoins_with_one_credit() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run_async(async |admin| {
        let h = Harness::create_with_admission_seed(admin, "p22d_reconnect", false, false).await?;
        let recovery = RecoverySource::start(&h).await?;
        prepare_owned_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = WorldId::decode(&id(42)).map_err(debug)?;
        let (generation, pin) = production_generation_with_pin(world, "content-1")?;
        let room = pin.qualified_room().clone();
        let (pin, _, _, _) = pin.into_channel_parts();
        let deps = Dependencies::with_content(
            pin,
            room,
            crate::spell::cast::v1_spell_book().map_err(debug)?,
        )?;
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = Some(generation.active().ok_or("active generation")?);
        owner.evidence = &recovery.evidence;
        deps.initialize(&owner).await;
        deps.runtime
            .lock()
            .await
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;

        let mut admitted = deps.admitted;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            owner.offered_capabilities(),
            &[CAPABILITY_CYCLOPEDIA_TRACKER_V1],
        )
        .ok_or("tracker capability")?;
        let fence = current_fence(&owner, admitted.game_session_id).await?;
        admitted.item_fence = Some(fence.item_fence());
        owner.states.command_ingress.admit(admitted.game_session_id);

        let boss = owner
            .reward_table()
            .boss("oteryn:creature.ferumbras")
            .ok_or("Ferumbras reward row")?;
        let (first, second) = {
            let mut runtime = deps.runtime.lock().await;
            (death(&mut runtime, fence)?, death(&mut runtime, fence)?)
        };
        assert_ne!(first.occurrence, second.occurrence);
        settle(&owner, first, boss).await?;
        assert!(
            owner
                .refresh_cyclopedia_tracker(admitted, true)
                .await
                .is_empty()
        );
        let tracked = owner
            .execute_cyclopedia_tracker(
                admitted,
                COMMAND_TYPE_BOSSTIARY_TRACKER,
                TrackerRequest::Change {
                    action: TrackerAction::Add,
                    creature_key: boss.key.clone(),
                },
            )
            .await?
            .ok_or("add credited boss")?;
        assert_eq!(count(&tracked, &boss.key)?, 1);

        settle(&owner, second, boss).await?;
        // The owner hands the update to the transport, but the peer never applies it.
        let lost = owner.refresh_cyclopedia_tracker(admitted, true).await;
        assert_eq!(lost.len(), 1);
        assert_eq!(count(&lost[0], &boss.key)?, 2);
        assert_eq!(
            owner.lose_control(admitted, Duration::ZERO, None).await,
            ControlLossResult::Recorded
        );
        let token = RecoverySource::token(2)?;
        let resumed = owner
            .resume(ResumeAttempt {
                game_session_id: admitted.game_session_id,
                recovery_material: token.as_bytes(),
                transport: AuthenticatedTransportRefV1::decode(&[2; 16]).map_err(debug)?,
                last_applied_server_sequence: admitted.continuity.server_sequence,
                supported_capabilities: &[CAPABILITY_CYCLOPEDIA_TRACKER_V1],
            })
            .await
            .map_err(debug)?;
        assert_eq!(resumed.game_session_id, admitted.game_session_id);
        assert_eq!(resumed.continuity.connection_generation, 2);

        settle(&owner, second, boss).await?;
        assert!(
            owner.cyclopedia_tracker_join(admitted).await.is_err(),
            "generation one cannot publish a join"
        );
        // The replay marks the tracker again, because its first reply may have been lost.
        assert_eq!(
            owner.refresh_cyclopedia_tracker(resumed, true).await,
            lost,
            "replay repeats the committed count, never a second kill"
        );
        let snapshot = owner
            .cyclopedia_tracker_join(resumed)
            .await
            .map_err(|()| "current tracker join")?
            .ok_or("tracker domain")?;
        let (bestiary, bosstiary) = decode_domain_snapshot(&snapshot).ok_or("paired trackers")?;
        assert!(!bestiary.boss && bestiary.entries.is_empty());
        assert_eq!(bosstiary, lost[0]);

        let credits: (i64, i64) = sqlx::query_as(
            "SELECT count(*), sum(kill_credit)::bigint FROM game_character_bosstiary_kill_receipts \
             WHERE character_id = encode($1,'hex')::uuid AND occurrence_id = encode($2,'hex')::uuid",
        ).bind(fence.character_id.as_bytes().as_slice()).bind(second.occurrence.as_slice())
            .fetch_one(&h.pool).await?;
        assert_eq!(credits, (1, 1));
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await?;
        eprintln!(
            "POSTGRES_CASE_COMPLETED replayed_death_after_lost_tracker_delta_rejoins_with_one_credit"
        );
        Ok(())
    })
}

fn count(tracker: &TrackerSnapshot, key: &str) -> TestResult<u32> {
    assert!(tracker.boss);
    assert_eq!(tracker.entries.len(), 1);
    let entry = tracker.entries.first().ok_or("tracked boss entry")?;
    assert_eq!(entry.creature_key, key);
    Ok(entry.kill_count)
}
