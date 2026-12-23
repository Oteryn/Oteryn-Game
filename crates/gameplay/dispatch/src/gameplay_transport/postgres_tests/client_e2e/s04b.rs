//! The created private channel appears in the native client list exactly once.
use super::super::client_e2e_combat_wait as combat_wait;
use super::super::fixture::{Harness, debug, id};
use super::TestResult;
use super::support::{self, Case};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_client_runtime::chat_private_channel::{
    ChatDisposition, ChatIntent, PrivateChannelIntent,
};

#[test]
fn private_channel_list_updates_and_duplicate_create_is_refused_postgres() -> TestResult {
    support::scenario(Case::S04b)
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
            let create = ChatIntent::PrivateChannel(PrivateChannelIntent::Create);
            assert_eq!(client.chat(&create).await?.disposition, ChatDisposition::Ok);
            assert_eq!(
                client.chat(&create).await?.disposition,
                ChatDisposition::Rejected
            );
            assert_eq!(
                client
                    .chat(&ChatIntent::PrivateChannel(PrivateChannelIntent::List))
                    .await?
                    .disposition,
                ChatDisposition::Ok,
            );
            combat_wait::for_client_state(&mut client, "private channel list", |client| {
                client
                    .chat_log()
                    .and_then(|log| log.private_channels())
                    .and_then(|list| list.own_channel)
                    .is_some()
            })
            .await?;
            let channel = client
                .chat_log()
                .and_then(|log| log.private_channels())
                .and_then(|list| list.own_channel)
                .ok_or("private channel in client list")?;
            assert_eq!(channel, 100);
            let rows: Vec<(i32, Vec<u8>)> = sqlx::query_as(
                "SELECT channel_id,uuid_send(owner_session_id) FROM game_private_chat_channels",
            )
            .fetch_all(&h.pool)
            .await?;
            assert_eq!(
                rows,
                [(
                    i32::from(channel),
                    admitted.game_session_id.as_bytes().to_vec()
                )]
            );
            Ok(())
        },
    )
    .await
}
