//! Help opens for ordinary players while Gamemaster chat stays restricted.
use super::super::fixture::{Harness, debug, id};
use super::TestResult;
use super::support::{self, Case};
use crate::chat::relay::{RelayKey, RelayKeyRing};
use crate::gameplay_transport::{
    ComposedFreshAdmission, chat_relay::ChatRelay, connection::AdmittedSession,
};
use oteryn_client_runtime::chat_public_channels::{ChatDisposition, ChatIntent, ChatRoom};
use std::{sync::Arc, time::Duration};

#[test]
fn help_room_opens_and_gamemaster_room_is_refused_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    support::scenario(Case::S04c)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    let now_us: i64 =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp())*1000000)::bigint")
            .fetch_one(&h.pool)
            .await?;
    let ring = RelayKeyRing::new(vec![RelayKey::new(1, 0, [1; 32])]).map_err(debug)?;
    let relay = ChatRelay::new(
        ring,
        *admitted.world_id.as_bytes(),
        h.root
            .chat_relay_connect_options()
            .ok_or("relay endpoint")?,
    )
    .map_err(debug)?;
    // These intents only open rooms or refuse speech before relay delivery.
    relay.force_ready(u64::try_from(now_us)?);
    owner.states.chat.install_relay(Arc::new(relay));
    let mute_until = now_us / 1000 + 120_000;
    sqlx::query("INSERT INTO game_chat_help_mutes(character_id,world_id,condition_until_ms,speech_until_ms,moderator_character_id,last_game_session_id,last_command_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,$3,encode($1,'hex')::uuid,encode($4,'hex')::uuid,1)")
        .bind(id(41).as_slice()).bind(id(42).as_slice()).bind(mute_until)
        .bind(admitted.game_session_id.as_bytes().as_slice()).execute(&h.pool).await?;
    support::with_client(
        owner,
        admitted,
        oteryn_protocol_oteryn::CharacterId::decode(&id(41)).map_err(debug)?,
        async |mut client| {
            let help = client.chat(&ChatIntent::OpenRoom(ChatRoom::Help)).await?;
            assert_eq!(help.disposition, ChatDisposition::Ok);
            let restricted = client
                .chat(&ChatIntent::OpenRoom(ChatRoom::Gamemaster))
                .await?;
            assert_eq!(restricted.disposition, ChatDisposition::NotAllowed);
            let muted = client
                .chat(&ChatIntent::Room {
                    room: ChatRoom::Help,
                    text: "This line stays out of Help".into(),
                })
                .await?;
            assert_eq!(muted.disposition, ChatDisposition::Muted);
            assert!((1..=120).contains(&muted.wait_seconds));
            tokio::time::timeout(Duration::from_secs(20), async {
                while !client
                    .chat_log()
                    .ok_or("chat log")?
                    .rooms()
                    .contains(ChatRoom::Help)
                {
                    client.wait_for_events(Duration::from_secs(20)).await?;
                }
                TestResult::Ok(())
            })
            .await??;
            let rooms = client.chat_log().ok_or("chat log")?.rooms();
            assert!(rooms.contains(ChatRoom::Help));
            assert!(!rooms.contains(ChatRoom::Gamemaster));
            Ok(())
        },
    )
    .await?;
    let persisted: i64 = sqlx::query_scalar("SELECT speech_until_ms FROM game_chat_help_mutes WHERE character_id=encode($1,'hex')::uuid")
        .bind(id(41).as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(persisted, mute_until);
    Ok(())
}
