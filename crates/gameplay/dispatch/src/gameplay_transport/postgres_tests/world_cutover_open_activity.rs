//! A World cutover while a Character is inside an activity. Only the content that opened the
//! activity can return its player, so the cutover waits for that return and writes nothing.
use super::TestResult;
use super::fixture::{self, Harness, debug};
use crate::durability::activity_handoff::{
    ActivityHandoffOwner, ActivityReturnOutcome, ActivityReturnReason, ActivityReturnRequest,
};
use crate::durability::world_reset::{WorldContentTuple, WorldCutover, WorldCutoverOutcome};
use crate::foundation::{AuthenticatedTransportRefV1, GameSessionId};
use serde_json::Value;

#[test]
fn world_cutover_waits_until_the_player_of_an_open_activity_returned() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| scenario().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "World cutover activity fixture panicked")??;
    Ok(())
}

fn scenario() -> TestResult {
    fixture::run(async |admin| {
        let harness =
            Harness::create_with_admission_seed(admin, "cutover_activity", true, false).await?;
        case(&harness).await?;
        harness.cleanup().await
    })
}

async fn case(h: &Harness) -> TestResult {
    let entered = super::activity_runtime_fixtures::enter_fixture(h).await?;
    let world = entered.fence.runtime_scope.world_id();
    let content = |bundle: u8| WorldContentTuple {
        target: [bundle; 32],
        map_revision: format!("sha256:{}", format!("{bundle:02x}").repeat(32)),
        server: [0x33; 32],
        client: [0x44; 32],
        frame: [0x11; 32],
    };
    sqlx::query("INSERT INTO game_world_reset_bundle_house_catalogues(bundle_digest,house_tiles) VALUES($1,'[]')")
        .bind([0xa1_u8; 32].as_slice())
        .execute(&h.pool)
        .await?;
    assert_eq!(
        h.root.initialize_world_epoch(world, content(0xa1)).await?,
        Ok(true)
    );
    let cutover = WorldCutover {
        epoch: 0,
        content: content(0xb2),
        house_tiles: Vec::new(),
        house_keys: Default::default(),
        house_kinds: Default::default(),
        base_entries: Default::default(),
    };

    // The node of the first release stopped while the player was inside.
    set_channel_ready(h, false).await?;
    let open = activity(h).await?;
    assert_eq!(
        h.root.publish_world_cutover(world, cutover.clone()).await?,
        WorldCutoverOutcome::Refused(
            "World cutover refused: a Character is still in an Instance of the World".into()
        )
    );
    assert_eq!(activity(h).await?, open, "the refusal keeps every row");
    assert_eq!(jobs(h).await?, 0);

    // It starts again with its own content and returns the player.
    set_channel_ready(h, true).await?;
    {
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let owner = ActivityHandoffOwner::new(h.root.clone());
        let placement = owner
            .read_return_placement(&authority, &h.node, entered.fence)
            .await?
            .ok_or("return placement")?;
        let position = &entered.request.participants[0].source_position;
        let returned = owner
            .return_participant(
                &authority,
                &h.node,
                ActivityReturnRequest {
                    return_id: fixture::id(100),
                    handoff_id: entered.receipt.handoff_id,
                    command_id: None,
                    source: entered.fence,
                    destination_game_session_id: GameSessionId::decode(&fixture::id(101))
                        .map_err(debug)?,
                    destination_transport: Some(
                        AuthenticatedTransportRefV1::decode(&[101; 16]).map_err(debug)?,
                    ),
                    destination_generation: placement.destination_generation,
                    reason: ActivityReturnReason::IdleLogout,
                    current_vitals: position.vitals,
                    current_rest: position.rest,
                },
            )
            .await?;
        assert!(
            matches!(returned, ActivityReturnOutcome::Returned(_)),
            "{returned:?}"
        );
    }

    // Now nobody is inside: the same request publishes and leaves the closed activity as it is.
    set_channel_ready(h, false).await?;
    let closed = activity(h).await?;
    assert_ne!(closed, open);
    assert_eq!(
        h.root.publish_world_cutover(world, cutover).await?,
        WorldCutoverOutcome::Published
    );
    assert_eq!(activity(h).await?, closed);
    assert_eq!(jobs(h).await?, 1);
    Ok(())
}

/// The Channel readiness that a stopping and a starting node publish.
async fn set_channel_ready(h: &Harness, ready: bool) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let changed = sqlx::query(
        "UPDATE game_durability_admission_runtime_guards g SET ready=$1
         FROM game_runtime_scope_assignments a WHERE a.scope_key=g.scope_key AND a.scope_kind=1",
    )
    .bind(ready)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    assert_eq!(changed, 1);
    tx.commit().await?;
    Ok(())
}

/// The sessions, the saved position and the return receipts of the Character.
async fn activity(h: &Harness) -> TestResult<Value> {
    Ok(sqlx::query_scalar(
        "SELECT jsonb_build_object(
           'sessions',(SELECT jsonb_agg(to_jsonb(s) ORDER BY to_jsonb(s)::text) FROM game_durability_reconnect_sessions s),
           'positions',(SELECT jsonb_agg(to_jsonb(p)) FROM game_character_last_positions p),
           'returns',(SELECT jsonb_agg(to_jsonb(r)) FROM game_activity_runtime_returns r))",
    )
    .fetch_one(&h.pool)
    .await?)
}

async fn jobs(h: &Harness) -> TestResult<i64> {
    Ok(
        sqlx::query_scalar("SELECT count(*) FROM game_world_reset_jobs")
            .fetch_one(&h.pool)
            .await?,
    )
}
