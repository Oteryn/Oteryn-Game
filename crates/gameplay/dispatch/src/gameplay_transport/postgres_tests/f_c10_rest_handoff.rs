//! Retained C10 cadence at the House handoff receipt and reconnect boundary.
use super::fixture::{Harness, debug};
use super::house_transfer_fixtures::{
    RecoverySource, TRANSFER_TEST_HOUSE, bytes, initialize_transfer_source, prepare_owned_session,
    prepare_transfer_scene, resume_same_session, scalar,
};
use super::{TestResult, kill_reward_e2e_fixtures::scenario_thread};
use oteryn_protocol_oteryn::house_transfer::CAPABILITY_HOUSE_TRANSFER_V1;

#[test]
fn lost_house_transfer_ack_retains_one_partial_rest_cadence_for_the_successor() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run_async(async |admin| {
        let h = Harness::create_with_admission_seed(admin, "f_c10_handoff", true, false).await?;
        let result = exercise(&h).await;
        h.cleanup().await?;
        result?;
        eprintln!(
            "POSTGRES_CASE_COMPLETED lost_house_transfer_ack_retains_one_partial_rest_cadence_for_the_successor"
        );
        Ok(())
    })
}

async fn exercise(h: &Harness) -> TestResult {
    let evidence = RecoverySource::start(h).await?;
    prepare_owned_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let (content, cells, deps) = prepare_transfer_scene(h).await?;
    let mut owner = deps.owner(h, &authority);
    owner.movement_cells = (&cells).into();
    owner.evidence = &evidence.evidence;
    let source =
        initialize_transfer_source(h, &owner, &deps, cells.scope().generation_digest).await?;
    let actor = source.runtime_actor.ok_or("source actor")?;
    let character = source.item_fence.ok_or("source fence")?.character_id;
    let streak = h
        .root
        .read_daily_reward_streak(&authority, character, source.world_id)
        .await
        .map_err(debug)?;
    owner
        .states
        .resting_areas
        .install(source.game_session_id, actor, streak);
    for second in 1..120 {
        assert_eq!(
            owner.states.resting_areas.cadence(
                source.game_session_id,
                actor,
                true,
                true,
                2520,
                120
            ),
            (false, false),
            "partial second {second}"
        );
    }
    let mut intent = Vec::new();
    scalar(&mut intent, 1, 1);
    bytes(&mut intent, 2, TRANSFER_TEST_HOUSE.as_bytes());
    // Use the wire route's durable transfer owner, then discard its acknowledgement.
    let (pending, _) =
        Box::pin(owner.transfer_house(source, source.continuity.next_command_id, &intent))
            .await
            .ok_or("house transfer reply")?;
    let pending = pending.ok_or("committed successor")?;
    assert_ne!(pending.game_session_id, source.game_session_id);
    assert_eq!(pending.runtime_actor, Some(actor));
    let receipt = h
        .root
        .house_transfer_recovery(source.game_session_id)
        .await?
        .ok_or("transfer receipt")?;
    assert_eq!(receipt.ack.session, *pending.game_session_id.as_bytes());

    owner.active_generation = content.active();
    let token = RecoverySource::token(7)?;
    let supported = [CAPABILITY_HOUSE_TRANSFER_V1];
    let recovered =
        resume_same_session(&owner, source.game_session_id, &token, 10, &supported).await?;
    assert_eq!(recovered.game_session_id, pending.game_session_id);
    assert_eq!(recovered.runtime_actor, Some(actor));
    assert_eq!(
        recovered.continuity.connection_generation,
        pending.continuity.connection_generation + 1
    );
    let resting = &owner.states.resting_areas;
    assert_eq!(resting.streak(source.game_session_id, actor), None);
    assert_eq!(
        resting.streak(recovered.game_session_id, actor),
        Some(streak)
    );
    assert_eq!(
        resting.cadence(source.game_session_id, actor, true, true, 2520, 120),
        (false, false)
    );
    assert_eq!(
        resting.cadence(recovered.game_session_id, actor, true, true, 2520, 120),
        (false, true)
    );
    let replay =
        resume_same_session(&owner, source.game_session_id, &token, 10, &supported).await?;
    assert_eq!(replay.game_session_id, recovered.game_session_id);
    assert_eq!(
        replay.continuity.connection_generation,
        recovered.continuity.connection_generation
    );
    assert_eq!(
        resting.cadence(replay.game_session_id, actor, true, true, 2520, 120),
        (false, false)
    );
    let receipts: i64 =
        sqlx::query_scalar("SELECT count(*) FROM game_house_transfer_receipts WHERE state = 2")
            .fetch_one(&h.pool)
            .await?;
    assert_eq!(receipts, 1);
    Ok(())
}
