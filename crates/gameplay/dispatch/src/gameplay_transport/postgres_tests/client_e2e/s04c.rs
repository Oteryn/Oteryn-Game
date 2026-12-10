//! Help opens for ordinary players while Gamemaster chat stays restricted.
use super::super::fixture::{Harness, debug, id};
use super::TestResult;
use super::support::{self, Case};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_client_runtime::chat_public_channels::{ChatDisposition, ChatIntent, ChatRoom};

#[test]
fn help_room_opens_and_gamemaster_room_is_refused_postgres() -> TestResult {
    support::scenario(Case::S04c)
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
            let help = client.chat(&ChatIntent::OpenRoom(ChatRoom::Help)).await?;
            assert_eq!(help.disposition, ChatDisposition::Ok);
            let restricted = client
                .chat(&ChatIntent::OpenRoom(ChatRoom::Gamemaster))
                .await?;
            assert_eq!(restricted.disposition, ChatDisposition::NotAllowed);
            client
                .service_liveness(std::time::Duration::from_millis(200))
                .await?;
            let rooms = client.chat_log().ok_or("chat log")?.rooms();
            assert!(rooms.contains(ChatRoom::Help));
            assert!(!rooms.contains(ChatRoom::Gamemaster));
            Ok(())
        },
    )
    .await?;
    let account: Vec<u8> = sqlx::query_scalar("SELECT uuid_send(account_id) FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid")
        .bind(id(41).as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(account, id(40));
    assert_eq!(
        support::count(h, "SELECT count(*) FROM game_chat_help_mutes").await?,
        0
    );
    Ok(())
}
