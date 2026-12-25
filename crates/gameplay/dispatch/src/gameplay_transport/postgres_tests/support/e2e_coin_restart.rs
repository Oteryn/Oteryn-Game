//! World-reset boot drain for the converter restart.
use super::{
    TestResult,
    fixture::{Harness, debug},
};
use crate::content::QualifiedNativeEntryRoom;
use crate::durability::world_reset::RetiringWorldReset;
use crate::foundation::GameSessionId;
use crate::gameplay_transport::ComposedFreshAdmission;
use std::time::Duration;

pub(super) async fn drain_retired_holder(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    reset: &RetiringWorldReset,
    room: &QualifiedNativeEntryRoom,
    session: GameSessionId,
) -> TestResult<u64> {
    await_grace_expiry(h, session).await?;
    owner
        .root
        .finish_world_reset(owner.character, owner.holder, reset, room, room)
        .await
        .map_err(debug)?
        .ok_or_else(|| "replacement generation did not complete the retired-holder drain".into())
}

async fn await_grace_expiry(h: &Harness, session: GameSessionId) -> TestResult {
    let store = crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone());
    let (predecessor, now) = store.current_session_at(session).await?;
    let grace = predecessor
        .current_original_grace_deadline()
        .ok_or("lost session grace")?;
    let remaining = u64::try_from(grace.saturating_sub(now).max(0))?;
    tokio::time::timeout(Duration::from_secs(remaining + 5), async {
        let mut tick = tokio::time::interval(Duration::from_millis(250));
        loop {
            tick.tick().await;
            let (current, now) = store.current_session_at(session).await?;
            assert_eq!(current.current_original_grace_deadline(), Some(grace));
            if now >= grace {
                eprintln!("original reconnect grace expired db_now={now} deadline={grace}");
                return Ok::<(), Box<dyn std::error::Error>>(());
            }
        }
    })
    .await??;
    Ok(())
}

pub(super) async fn publish_restart_reset(
    h: &Harness,
    room: &QualifiedNativeEntryRoom,
) -> TestResult<RetiringWorldReset> {
    let scope = room.movement_cells().scope();
    let server = room.compiled().server_digest();
    let client = room.compiled().client_digest();
    let frame = room.frame_binding().digest();
    let map = scope.map_revision.as_str();
    let world = scope.world_id.as_bytes().as_slice();
    assert!(sqlx::query_scalar::<_, bool>(
        "SELECT game_world_reset_initialize(encode($1,'hex')::uuid,$2,$3,$2,$4,$5,'TIBIA_SERVER_SAVE_BERLIN_06',1)",
    ).bind(world).bind(server.as_slice()).bind(map).bind(client.as_slice()).bind(frame.as_slice())
        .fetch_one(&h.pool).await?);
    assert!(sqlx::query_scalar::<_, bool>(
        "SELECT game_world_reset_publish(encode($1,'hex')::uuid,0,$2,$3,$2,$4,$5,'[]'::jsonb,1)",
    ).bind(world).bind(server.as_slice()).bind(map).bind(client.as_slice()).bind(frame.as_slice())
        .fetch_one(&h.pool).await?);
    h.root
        .retiring_world_reset(scope.world_id)
        .await?
        .ok_or_else(|| "coin retiring reset".into())
}
