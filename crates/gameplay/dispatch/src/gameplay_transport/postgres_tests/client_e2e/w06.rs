use super::super::client_e2e_combat_wait as combat_wait;
use super::super::source_boss_handoff_fixtures::with_client_peer;
use super::{
    AdmittedSession, ComposedFreshAdmission, ExactActorRef, FirstEntryOutcome, GameSessionId,
    Harness, POSITION, PostgresScenario, SessionContinuity, TestResult, run_postgres,
};
use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use oteryn_protocol_oteryn::world_spatial::{StepDirection, StepDisposition};

#[test]
fn client_e2e_w06_echo_portal_entry_and_blocked_step_refusal() -> TestResult {
    run_postgres(
        "client_e2e_w06_echo_portal_entry_and_blocked_step_refusal",
        PostgresScenario::ClientPortal,
    )
}

pub(super) async fn exercise(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    (actor, session): (ExactActorRef, GameSessionId),
    h: &Harness,
) -> TestResult {
    let fence = owner
        .current_quest_fence_durable(session)
        .await?
        .ok_or("Echo player fence")?;
    let admitted = AdmittedSession {
        game_session_id: session,
        world_id: owner.world_id,
        channel_id: owner.channel_id,
        runtime_actor: Some(actor),
        first_entry: FirstEntryOutcome::Positioned,
        controller: None,
        continuity: SessionContinuity {
            selected_capabilities: SelectedCapabilities::select(
                BUNDLE_WORLD_OFFERED_CAPABILITIES,
                &[4, 6, 18],
            )
            .ok_or("Echo map capabilities")?,
            ..SessionContinuity::FRESH
        },
        item_fence: Some(fence.item_fence()),
    };
    let receipt_count = || {
        sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM game_character_echo_warden_kill_receipts",
        )
    };
    let stored = receipt_count().fetch_one(&h.pool).await?;
    with_client_peer(owner, admitted, async |mut peer| {
        let portal_visible = |peer: &oteryn_session::Session<_>| -> TestResult<bool> {
            Ok(peer
                .world_map_snapshot()
                .ok_or("Echo map")?
                .tiles
                .iter()
                .flat_map(|tile| &tile.items)
                .any(|item| item.appearance_id == 54133))
        };
        let outside = peer.world_spatial().actor_position;
        assert_eq!((outside.x, outside.y), (POSITION.x + 1, POSITION.y));
        assert!(portal_visible(&peer)?);
        assert_eq!(
            peer.step(StepDirection::North).await?.disposition,
            StepDisposition::Blocked
        );
        assert_eq!(peer.world_spatial().actor_position, outside);
        assert!(portal_visible(&peer)?);
        assert_eq!(receipt_count().fetch_one(&h.pool).await?, stored);

        assert_eq!(
            peer.step(StepDirection::West).await?.disposition,
            StepDisposition::Moved
        );
        combat_wait::for_client_state(&mut peer, "Echo portal entry", |peer| {
            let at = peer.world_spatial().actor_position;
            (at.x, at.y) == (POSITION.x, POSITION.y) && matches!(portal_visible(peer), Ok(false))
        })
        .await?;
        let inside = peer.world_spatial().actor_position;
        assert_eq!((inside.x, inside.y), (POSITION.x, POSITION.y));
        assert!(!portal_visible(&peer)?);
        assert_eq!(receipt_count().fetch_one(&h.pool).await?, stored);
        Ok(())
    })
    .await?;
    Ok(())
}
