//! NOLOGOUT leaves the lease active; a later accepted logout ends it and saves the position.
use super::super::autowalk_fixtures::place;
use super::super::fixture::{Harness, debug, id};
use super::TestResult;
use super::support::{self, Case};
use crate::foundation::MovementLocalPosition;
use crate::gameplay_transport::last_position::AdmissionPosition;
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_protocol_oteryn::zones_nologout::ServerMessage;
use oteryn_session::{LogoutResult, SessionEvent};
use std::time::Duration;

#[test]
fn logout_displays_zone_refusal_then_saves_and_ends_session_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    support::scenario(Case::S09)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    let session = admitted.game_session_id;
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(debug)?
        .ok_or("logout gameplay fence")?;
    assert!(owner.track_restored(
        session,
        admitted.runtime_actor.ok_or("logout actor")?,
        &AdmissionPosition::FirstLogin,
        fence,
    ));
    support::with_client(owner, admitted, oteryn_protocol_oteryn::CharacterId::decode(&id(41)).map_err(debug)?, async |mut client| {
        assert_eq!(client.logout().await?.result, Some(LogoutResult::Busy));
        let bound = Duration::from_secs(15);
        tokio::time::timeout(bound, async {
            while !client.wait_for_events(bound).await?.into_iter().any(|event| matches!(event,
                SessionEvent::ServerMessage(delta) if delta.value == ServerMessage::StatusText("You can not logout here.".into())
            )) {}
            Ok::<_, oteryn_session::SessionError>(())
        }).await??;
        assert_eq!(support::count(h, "SELECT count(*) FROM game_character_last_positions").await?, 0);
        place(owner, admitted, MovementLocalPosition { x: 6, y: 0, floor: 7 }).await?;
        support::logout_position(h, &mut client, (6, 0, 7)).await?;
        assert!(matches!(client.logout().await, Err(oteryn_session::SessionError::SessionUnusable)));
        Ok(())
    }).await?;
    assert_eq!(support::count(h, "SELECT count(*) FROM game_durability_reconnect_sessions WHERE session_state=3 AND control_loss_epoch IS NULL").await?, 1);
    assert_eq!(
        support::count(h, "SELECT count(*) FROM game_character_last_positions").await?,
        1
    );
    Ok(())
}
