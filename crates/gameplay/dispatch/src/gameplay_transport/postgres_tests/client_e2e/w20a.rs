use super::{AdmittedSession, Case, ClockInput, Duration, Harness, TestResult, run_case};
use oteryn_client_ui::world_light::{ambient_rgb, clock_text};
use oteryn_dev_client::client_runtime::world_light::decode_world_clock;
use oteryn_session::{SessionError, SessionEvent, world_clock::STATE_DOMAIN_WORLD_CLOCK};

#[test]
fn client_e2e_w20a_daylight_transition_and_unavailable_clock() -> TestResult {
    run_case(
        Case::Client,
        "client_e2e_w20a_daylight_transition_and_unavailable_clock",
    )
}

pub(super) async fn exercise(
    h: &Harness,
    admitted: AdmittedSession,
    clock: &ClockInput<'_, '_, '_, '_>,
) -> TestResult {
    let (_, ()) = super::super::source_boss_handoff_fixtures::with_client_peer(clock, admitted, async |mut peer| {
        let join = peer.gated_snapshot(STATE_DOMAIN_WORLD_CLOCK).ok_or("visible clock at join")?;
        let daytime = decode_world_clock(&join.payload).map_err(|error| format!("{error:?}"))?;
        assert_eq!(clock_text(daytime), "17:26");
        assert_eq!(ambient_rgb(daytime), [250; 3]);
        peer.take_events();
        clock.minute.set(Some(1050));
        let dusk = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                peer.service_liveness(Duration::from_millis(50)).await?;
                if let Some(dusk) = peer.take_events().into_iter().find_map(|event| match event {
                    SessionEvent::WorldClock(delta) => Some(delta.value),
                    _ => None,
                }) {
                    break Ok::<_, SessionError>(dusk);
                }
            }
        }).await??;
        assert_eq!(clock_text(dusk), "17:30");
        assert_eq!(ambient_rgb(dusk), [243; 3]);
        clock.minute.set(None);
        let closed = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                match peer.service_liveness(Duration::from_millis(50)).await {
                    Ok(()) => assert!(!peer.take_events().iter().any(|event| matches!(event, SessionEvent::WorldClock(_)))),
                    Err(error) => break error,
                }
            }
        }).await?;
        assert!(matches!(closed, SessionError::Io(ref e) if e.kind() == std::io::ErrorKind::UnexpectedEof), "{closed:?}");
        Ok(())
    }).await?;
    let row: (i16, String) = sqlx::query_as(
        "SELECT session_state, current_generation::text FROM game_durability_reconnect_sessions WHERE game_session_id=encode($1,'hex')::uuid",
    ).bind(admitted.game_session_id.as_bytes().as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(
        row,
        (2, admitted.continuity.connection_generation.to_string())
    );
    Ok(())
}
