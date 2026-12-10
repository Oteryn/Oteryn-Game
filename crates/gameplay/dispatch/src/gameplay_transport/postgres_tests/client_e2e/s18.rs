//! Local speech projects a visible chat line, while low-level yells stay out of the log.
use super::super::fixture::{Harness, debug, id};
use super::TestResult;
use super::support::{self, Case};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_client_runtime::chat::{ChatIntent, ChatLine, ChatSpeechMode};
use oteryn_session::ChatDisposition;
use std::time::Duration;

#[test]
fn local_say_reaches_chat_log_and_low_level_yell_is_refused_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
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
            let refused = client
                .chat(&intent(ChatSpeechMode::Yell, "Yell test"))
                .await?;
            assert_eq!(refused.disposition, ChatDisposition::LevelTooLow);
            // The Say drains behind anything the previous attempt queued.
            let spoken = client
                .chat(&intent(ChatSpeechMode::Say, "Hello there"))
                .await?;
            assert_eq!(spoken.disposition, ChatDisposition::Ok);
            let hello = |line: &ChatLine| {
                matches!(line, ChatLine::Local { mode: ChatSpeechMode::Say, text, .. } if text == "Hello there")
            };
            tokio::time::timeout(Duration::from_secs(15), async {
                while !client.chat_log().ok_or("chat log")?.lines().any(hello) {
                    client.service_liveness_discarding_events(Duration::from_millis(25)).await?;
                }
                Ok::<_, Box<dyn std::error::Error>>(())
            }).await??;
            let log = client.chat_log().ok_or("chat log")?;
            assert!(log.lines().any(hello));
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
