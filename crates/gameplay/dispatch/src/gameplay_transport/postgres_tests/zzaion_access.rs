use super::fixture::{Harness, debug, id};
use super::{Dependencies, TestResult};
use crate::foundation::MovementLocalPosition;
use crate::gameplay_transport::{ComposedFreshAdmission, raid_live::RaidEffectProgress};
use oteryn_gameplay_dispatch_core::gameplay_transport::raid_live_world::siege;
use oteryn_gameplay_encounter_rules::raid::RaidCatalogue;

use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_protocol_oteryn::world_spatial::{StepDirection, StepDisposition};

const EXIT: MovementLocalPosition = MovementLocalPosition {
    x: 33306,
    y: 31489,
    floor: 7,
};
const ENTRY: MovementLocalPosition = MovementLocalPosition {
    x: 33306,
    y: 31500,
    floor: 7,
};

#[test]
fn zzaion_breach_admits_the_native_gate_once_after_twenty_minutes() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    super::kill_reward_e2e_fixtures::scenario_thread::run("zzaion-access", move || {
        crate::bestiary_postgres_harness::runtime()?.block_on(async {
            let h =
                Harness::create_with_admission_seed(admin, "zzaion_access", false, false).await?;
            let result = exercise(&h).await;
            let cleanup = h.cleanup().await;
            result?;
            cleanup
        })
    })?;
    eprintln!(
        "POSTGRES_CASE_COMPLETED zzaion_breach_admits_the_native_gate_once_after_twenty_minutes"
    );
    Ok(())
}

async fn exercise(h: &Harness) -> TestResult {
    let (scene, _, entry) =
        super::srx3_soul_war_world_fixture_fixtures::source_world_with_bundle(EXIT)?;
    let deps = Dependencies::with_content_and_capacity(
        scene.pin.clone(),
        scene.room.clone(),
        crate::spell::cast::v1_spell_book().map_err(debug)?,
        16,
    )?;
    let evidence = super::house_transfer_fixtures::RecoverySource::start(h).await?;
    super::house_transfer_fixtures::prepare_owned_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut owner = deps.owner(h, &authority);
    owner.evidence = &evidence.evidence;
    owner.active_generation = scene.controller.active();
    owner.rooms = crate::gameplay_transport::SeamRooms::new(None, Some(&scene.room));
    owner.reset_epoch = 1;
    owner
        .active_generation
        .and_then(|active| active.native_gameplay())
        .ok_or("native policies")?
        .install_companion_policies(&mut *owner.runtime.lock().await)
        .map_err(debug)?;
    // The equipment writer proves the recorded Content activation of the Channel.
    let scope = super::fixture::fence(1)?.runtime_scope;
    let channel = scope.channel_id().ok_or("World Channel")?;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(scope.world_id().as_bytes().as_slice()).bind(channel.as_bytes().as_slice())
        .execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(scope.world_id().as_bytes().as_slice()).bind(channel.as_bytes().as_slice())
        .bind(entry.server_artifact_digest().as_slice()).bind(entry.client_artifact_digest().as_slice())
        .bind(entry.frame_binding_digest().as_slice()).execute(&h.pool).await?;
    let mut admitted = deps.admitted;
    super::srx3_activity_source_fixture::prepare_player(h, &owner, &mut admitted, 1999).await?;

    let catalogue = RaidCatalogue::embedded().map_err(debug)?;
    let key =
        crate::content::ProductionKey::new("raid:farmine.zulazzathecorruptor").map_err(debug)?;
    let digest = owner.bundle_map().ok_or("map")?.overlay.base().digest();
    let firing = id(91);
    let now = i64::try_from(crate::world_clock::now_utc_ms().ok_or("clock")?)?;
    let start = now - 1_200_000;
    seed(
        h,
        &owner,
        key.as_str(),
        firing,
        digest,
        (start, now + 900_000),
    )
    .await?;
    let mut progress = RaidEffectProgress::default();
    let actor = admitted.runtime_actor.ok_or("actor")?;
    let session = admitted.game_session_id;
    for time in [now - 1, now, now] {
        owner
            .drive_raid_firing(firing, &key, &catalogue, digest, time, &mut progress)
            .await
            .map_err(|_| "siege")?;
        if time < now {
            assert_eq!(
                restored(&owner).await?,
                None,
                "a firing before its breach leaves the gate closed"
            );
            assert_eq!(
                owner
                    .ordinary_paced_step(actor, session, StepDirection::South, None, None)
                    .await
                    .0
                    .disposition,
                StepDisposition::Blocked
            );
        }
    }
    owner.states.test_owner_time.store(
        owner.owner_now().get() + 5_000_000,
        std::sync::atomic::Ordering::Relaxed,
    );
    assert_eq!(
        owner
            .ordinary_paced_step(actor, session, StepDirection::South, None, None)
            .await
            .0
            .disposition,
        StepDisposition::Moved
    );
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(actor)
            .map_err(debug)?
            .position(),
        ENTRY
    );
    // The gate stays open until the World resets. A restarted owner reads the committed
    // breach step, also while the raid still runs or after its run was lost with the node.
    let breached = owner.states.spell_states.lock().await.siege_access;
    assert!(breached.is_some());
    assert_eq!(restored(&owner).await?, breached, "a running raid");
    sqlx::query(
        "UPDATE game_world_raid_firings SET state=3 WHERE firing_id=encode($1,'hex')::uuid",
    )
    .bind(firing.as_slice())
    .execute(&h.pool)
    .await?;
    owner
        .drive_raid_firing(firing, &key, &catalogue, digest, now + 1, &mut progress)
        .await
        .map_err(|()| "retired siege")?;
    let run: i16 = sqlx::query_scalar(
        "SELECT state FROM game_world_raid_channel_runs WHERE firing_id=encode($1,'hex')::uuid",
    )
    .bind(firing.as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(run, 3, "the run is lost");
    assert_eq!(
        restored(&owner).await?,
        breached,
        "a run lost after its breach"
    );
    Ok(())
}

/// The gate access that a restarted owner reads back, starting from a closed gate.
async fn restored(owner: &ComposedFreshAdmission<'_, '_, '_>) -> TestResult<Option<siege::Access>> {
    owner.states.spell_states.lock().await.siege_access = None;
    owner
        .quests()
        .restore_siege_gate()
        .await
        .map_err(|()| "restored siege")?;
    Ok(owner.states.spell_states.lock().await.siege_access)
}

async fn seed(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    key: &str,
    firing: [u8; 16],
    digest: [u8; 32],
    window: (i64, i64),
) -> TestResult {
    let world = owner.world_id.as_bytes().as_slice();
    sqlx::query("INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month) VALUES(encode($1,'hex')::uuid,1,$2,'raid-test-map',$2,$2,$2,'TIBIA_SERVER_SAVE_BERLIN_06',1,to_timestamp(0),'1970-01')")
        .bind(world).bind(digest.as_slice()).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,1)")
        .bind(world)
        .execute(&h.pool)
        .await?;
    sqlx::query("INSERT INTO game_world_raid_schedules VALUES(encode($1,'hex')::uuid,$2,2,1,1,2,$3,$4,NULL,false)")
        .bind(world).bind(key).bind(window.0 + 60_000).bind(window.0).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_world_raid_firings VALUES(encode($1,'hex')::uuid,$2,1,encode($3,'hex')::uuid,1,$4,$5,$6,1)")
        .bind(world).bind(key).bind(firing.as_slice()).bind(window.0).bind(window.1).bind(digest.as_slice()).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_world_raid_targets VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1)")
        .bind(firing.as_slice()).bind(owner.channel_id.as_bytes().as_slice()).execute(&h.pool).await?;
    Ok(())
}
