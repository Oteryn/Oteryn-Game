use std::time::Duration;

use super::super::client_e2e_wait::for_events;
use super::{Harness, MovementLocalPosition, TestResult, debug, scenario};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_client_ui::ambient_sound::protocol::cue;
use oteryn_session::SessionEvent;

#[test]
fn client_e2e_w24_ambient_city_loop_and_outside_stop() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| scenario(true).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "ambient sound client E2E panicked")??;
    Ok(())
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    super::super::source_boss_handoff_fixtures::with_client_peer(owner, admitted, async |mut peer| {
        let collect = |events: Vec<SessionEvent>| events.into_iter().filter_map(|event| match event {
            SessionEvent::Presentation(delta) => Some(delta.value),
            _ => None,
        }).flatten().filter_map(|event| cue(event.kind)).collect::<Vec<_>>();

        let first = for_events(&mut peer, "city ambient cue", |_, events| {
            !collect(events.to_vec()).is_empty()
        })
        .await?;
        let mut initial = collect(first);
        // A second cue would follow the first no-op result's publications.
        for _ in 0..2 {
            peer.use_object(b"fixture:absent-placement", 0).await?;
        }
        peer.service_liveness(Duration::from_millis(400)).await?;
        initial.extend(collect(peer.take_events()));
        assert!(matches!(initial.as_slice(), [25 | 28]), "Thais day or night cue: {initial:?}");
        {
            let mut runtime = owner.runtime.lock().await;
            let actor = admitted.runtime_actor.ok_or("city observer")?;
            let at = runtime.read_actor_position(actor).map_err(debug)?;
            runtime.borrow_movement_position().commit_cardinal(at, MovementLocalPosition { x: 32361, y: 31009, floor: 7 }).map_err(debug)?;
        }
        let first = for_events(&mut peer, "outside ambient stop", |_, events| {
            !collect(events.to_vec()).is_empty()
        })
        .await?;
        let mut outside = collect(first);
        for _ in 0..2 {
            peer.use_object(b"fixture:absent-placement", 0).await?;
        }
        peer.service_liveness(Duration::from_millis(400)).await?;
        outside.extend(collect(peer.take_events()));
        assert_eq!(outside, [0]);
        for _ in 0..2 {
            peer.use_object(b"fixture:absent-placement", 0).await?;
        }
        peer.service_liveness(Duration::from_millis(400)).await?;
        assert!(collect(peer.take_events()).is_empty());
        let row: (i16, String) = sqlx::query_as("SELECT session_state,current_generation::text FROM game_durability_reconnect_sessions WHERE game_session_id=encode($1,'hex')::uuid")
            .bind(admitted.game_session_id.as_bytes().as_slice()).fetch_one(&h.pool).await?;
        assert_eq!(row, (2, admitted.continuity.connection_generation.to_string()));
        Ok(())
    }).await?;
    Ok(())
}
