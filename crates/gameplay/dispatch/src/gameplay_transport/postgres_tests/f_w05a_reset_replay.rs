use super::e2e_mkt_rows;
use super::planned_world_reset_fixtures::reset_fixture;
use super::*;
use crate::durability::content_activation::ContentActivationRequest;
use crate::foundation::{ChannelId, GameSessionState, WorldId};

#[test]
fn old_reset_job_replays_after_takeover_without_advancing_epoch_twice() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| scenario().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "reset replay scenario panicked")?
        .map_err(Into::into)
}

fn scenario() -> TestResult {
    run(async |admin| {
        let harness =
            Harness::create_with_admission_seed(admin, "w05a_reset_replay", true, false).await?;
        let result = verify_replay(&harness).await;
        harness.cleanup().await?;
        result?;
        eprintln!(
            "POSTGRES_CASE_COMPLETED old_reset_job_replays_after_takeover_without_advancing_epoch_twice"
        );
        Ok(())
    })
}

async fn verify_replay(harness: &Harness) -> TestResult {
    let world = WorldId::decode(&id(42)).map_err(debug)?;
    let channel = ChannelId::decode(&id(43)).map_err(debug)?;
    let (_, pin) = crate::content::native_gameplay::test_support::activated_with_loot_tables(
        world,
        Some(include_bytes!(
            "../../../../../../tools/content-schema/native-gameplay/canary-thalom-world.json"
        )),
    );
    let room = pin.qualified_room();
    let seal = harness.recovery.seal_current().map_err(debug)?;
    let authority = harness
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let server = room.compiled().server_digest();
    let client = room.compiled().client_digest();
    let frame = room.frame_binding().digest();
    sqlx::query("INSERT INTO game_control_scope_grants(control_role,world_id,channel_id,operation) VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(world.as_bytes().as_slice())
        .bind(channel.as_bytes().as_slice())
        .execute(&harness.pool)
        .await?;
    assert!(
        harness
            .root
            .record_content_activation(&ContentActivationRequest {
                world_id: world,
                channel_id: channel,
                activation_sequence: 1,
                previous_sequence: None,
                server_artifact_digest: server,
                client_artifact_digest: client,
                frame_binding_digest: frame,
            })
            .await?
    );
    e2e_mkt_rows::initialize_reset(harness, room).await?;
    prepare_current_session(harness).await?;
    let session = Dependencies::new()?.admitted.game_session_id;
    let sessions = FreshAdmissionStore::from_root(harness.root.clone());
    assert_eq!(
        sessions.current_session(session).await?.session_state(),
        GameSessionState::Active
    );
    let (statistics_id, started): (String, i64) = sqlx::query_as(
        "SELECT statistics_id::text,started_ms FROM game_character_online_intervals
         WHERE character_id=encode($1,'hex')::uuid AND state=1",
    )
    .bind(id(41).as_slice())
    .fetch_one(&harness.pool)
    .await?;
    let job = e2e_mkt_rows::publish_reset(harness, room).await?;
    assert_eq!(
        harness
            .root
            .finish_world_reset(&authority, &harness.node, &job, room, room)
            .await
            .map_err(debug)?,
        None
    );
    assert_eq!(harness.root.active_world_reset_epoch(world).await?, Some(0));

    let successor = fixture::registered_node(&harness.root, 2).await?;
    reset_fixture::replace(harness, world, channel, &successor).await?;
    harness
        .root
        .revoke_node_registration(harness.node.fact())
        .await
        .map_err(debug)?;
    assert_eq!(
        harness
            .root
            .finish_world_reset(&authority, &successor, &job, room, room)
            .await
            .map_err(debug)?,
        Some(1)
    );
    let drained = sessions.current_session(session).await?;
    assert_eq!(drained.session_state(), GameSessionState::Terminal);
    assert!(drained.current_transport().is_none());
    let (state, ended): (i16, i64) = sqlx::query_as(
        "SELECT state,ended_ms FROM game_character_online_intervals WHERE statistics_id=$1::uuid",
    )
    .bind(&statistics_id)
    .fetch_one(&harness.pool)
    .await?;
    assert_eq!(state, 2);
    assert!(ended >= started);
    // The old worker can recover its result after losing the reply and its node registration.
    assert_eq!(
        harness
            .root
            .finish_world_reset(&authority, &harness.node, &job, room, room)
            .await
            .map_err(debug)?,
        Some(1)
    );
    assert_eq!(harness.root.active_world_reset_epoch(world).await?, Some(1));
    assert!(harness.root.retiring_world_reset(world).await?.is_none());
    let issuance = harness
        .root
        .read_current_content_activation(world, channel)
        .await?
        .ok_or("content issuance")?;
    assert_eq!(issuance.activation_sequence, 2);
    Ok(())
}
