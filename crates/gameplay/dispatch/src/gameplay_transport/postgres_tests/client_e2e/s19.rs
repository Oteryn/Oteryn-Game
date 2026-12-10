//! The client receives the typing indicator for its live actor and rejects malformed updates.
use super::super::fixture::{Harness, debug, id};
use super::TestResult;
use super::support::{self, Case};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_client_runtime::{
    player_typing::{self, PlayerTypingCommand, PlayerTypingOrigin},
    raw_feature::{self, CommandStatus, FeatureCommand},
};
use oteryn_protocol_oteryn::player_typing as wire;
use oteryn_session::SessionEvent;

#[test]
fn typing_indicator_roundtrips_and_invalid_intent_is_refused_postgres() -> TestResult {
    support::scenario(Case::S19)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    let speaker = admitted
        .runtime_actor
        .ok_or("typing actor")?
        .placement_identity();
    support::with_client(owner, admitted, oteryn_protocol_oteryn::CharacterId::decode(&id(41)).map_err(debug)?, async |mut client| {
        for typing in [true, false] {
            let response = player_typing::send(&mut client, &PlayerTypingCommand { typing, origin: PlayerTypingOrigin::Composer }).await?;
            assert_eq!(response.status, CommandStatus::Accepted);
            client.service_liveness(std::time::Duration::from_millis(150)).await?;
            assert!(client.take_events().into_iter().any(|event| matches!(event,
                SessionEvent::PlayerTyping(delta) if delta.value.speaker.identity == speaker && delta.value.typing == typing
            )));
        }
        let invalid = FeatureCommand {
            capability: wire::CAPABILITY_PLAYER_TYPING_V1, kind: wire::COMMAND_TYPE_PLAYER_TYPING, payload: Vec::new(),
        };
        assert_eq!(raw_feature::send(&mut client, &invalid).await?.status, CommandStatus::Rejected);
        client.service_liveness(std::time::Duration::from_millis(150)).await?;
        assert!(!client.take_events().into_iter().any(|event| matches!(event, SessionEvent::PlayerTyping(_))));
        Ok(())
    }).await?;
    // The indicator is transient; the durable actor binding is the session checked by dispatch.
    let character: Vec<u8> = sqlx::query_scalar("SELECT uuid_send(character_id) FROM game_durability_reconnect_sessions WHERE game_session_id=encode($1,'hex')::uuid")
        .bind(admitted.game_session_id.as_bytes().as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(character, id(41));
    Ok(())
}
