//! NOLOGOUT leaves the lease active; a later accepted logout ends it and saves the position.
use super::super::autowalk_fixtures::place;
use super::super::fixture::{Harness, debug, id};
use super::TestResult;
use super::support::{self, Case};
use crate::foundation::MovementLocalPosition;
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_protocol_oteryn::zones_nologout::ServerMessage;
use oteryn_session::{LogoutResult, SessionEvent};

#[test]
fn logout_displays_zone_refusal_then_saves_and_ends_session_postgres() -> TestResult {
    support::scenario(Case::S09)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    support::with_client(owner, admitted, oteryn_protocol_oteryn::CharacterId::decode(&id(41)).map_err(debug)?, async |mut client| {
        assert_eq!(client.logout().await?.result, Some(LogoutResult::Busy));
        client.service_liveness(std::time::Duration::from_millis(200)).await?;
        assert!(client.take_events().into_iter().any(|event| matches!(event,
            SessionEvent::ServerMessage(delta) if delta.value == ServerMessage::StatusText("You can not logout here.".into())
        )));
        assert_eq!(support::count(h, "SELECT count(*) FROM game_character_last_positions").await?, 0);
        place(owner, admitted, MovementLocalPosition { x: 6, y: 0, floor: 7 }).await?;
        assert_eq!(client.logout().await?.result, Some(LogoutResult::Accepted));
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
