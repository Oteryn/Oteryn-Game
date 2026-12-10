//! Local speech projects a visible chat line, while low-level yells stay out of the log.
use super::super::fixture::{Harness, debug, id};
use super::TestResult;
use super::support::{self, Case};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_client_runtime::chat::{ChatIntent, ChatLine, ChatSpeechMode};
use oteryn_session::ChatDisposition;

#[test]
fn local_say_reaches_chat_log_and_low_level_yell_is_refused_postgres() -> TestResult {
    support::scenario(Case::S18)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    support::with_client(
        owner,
        admitted,
        oteryn_protocol_oteryn::CharacterId::decode(&id(41)).map_err(debug)?,
        async |mut client| {
            let intent = |mode, text: &str| ChatIntent::Say {
                mode,
                text: text.into(),
            };
            let spoken = client
                .chat(&intent(ChatSpeechMode::Say, "Hello there"))
                .await?;
            assert_eq!(spoken.disposition, ChatDisposition::Ok);
            let refused = client
                .chat(&intent(ChatSpeechMode::Yell, "Yell test"))
                .await?;
            assert_eq!(refused.disposition, ChatDisposition::LevelTooLow);
            client
                .service_liveness(std::time::Duration::from_millis(200))
                .await?;
            let log = client.chat_log().ok_or("chat log")?;
            assert!(log.lines().any(|line| matches!(line, ChatLine::Local { mode: ChatSpeechMode::Say, text, .. } if text == "Hello there")));
            assert!(
                !log.lines()
                    .any(|line| matches!(line, ChatLine::Local { mode: ChatSpeechMode::Yell, text, .. } if text.eq_ignore_ascii_case("Yell test")))
            );
            Ok(())
        },
    )
    .await?;
    // Local speech is transient. The underlying session still belongs to this character.
    let character: Vec<u8> = sqlx::query_scalar("SELECT uuid_send(character_id) FROM game_durability_reconnect_sessions WHERE game_session_id=encode($1,'hex')::uuid")
        .bind(admitted.game_session_id.as_bytes().as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(character, id(41));
    Ok(())
}
