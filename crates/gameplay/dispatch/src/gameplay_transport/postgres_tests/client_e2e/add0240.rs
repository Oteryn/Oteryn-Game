use super::super::{party_chat_fixtures, party_membership_fixtures};
use super::{TestResult, support};
use crate::bestiary_postgres_harness::{Harness, debug};
use crate::chat::relay::{RelayDestination, ReplayWindow};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_client_runtime::{
    CommandStatus,
    chat::{ChatIntent, ChatLine},
    party::{self, PartyCommand},
};
use oteryn_protocol_oteryn::{chat::ChatDisposition, party::PartyIntent};

#[test]
fn client_e2e_add0240_party_line_is_visible_and_departed_member_is_refused() -> TestResult {
    party_membership_fixtures::run_client_chat(|h, owner, admitted| {
        Box::pin(exercise(h, owner, admitted))
    })
}

async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut [AdmittedSession],
) -> TestResult {
    let (ring, mut listener, channel) = party_chat_fixtures::prepare(h, owner, admitted).await?;
    let sender = admitted[0].item_fence.ok_or("sender fence")?.character_id;
    let member = async || -> TestResult<bool> {
        Ok(sqlx::query_scalar("SELECT EXISTS (SELECT FROM game_party_members WHERE character_id=encode($1,'hex')::uuid)")
            .bind(sender.as_bytes().as_slice()).fetch_one(&h.pool).await?)
    };
    support::play_selected(owner, admitted[0], async |mut session| {
        assert!(member().await?);
        let text = "Meet at the west gate";
        let send = session
            .chat(&ChatIntent::Party { text: text.into() })
            .await?;
        assert_eq!(send.disposition, ChatDisposition::Ok);
        let note = tokio::time::timeout(support::WAIT, listener.recv()).await??;
        let now: i64 = sqlx::query_scalar(
            "SELECT floor(extract(epoch FROM clock_timestamp())*1000000)::bigint",
        )
        .fetch_one(&h.pool)
        .await?;
        let line = ReplayWindow::starting_at(0)
            .receive(&ring, &channel, note.payload(), u64::try_from(now)?)
            .map_err(debug)?;
        assert!(matches!(line.destination, RelayDestination::Party { .. }));
        owner.states.chat.deliver(&line);
        let shown = |session: &support::Client| {
            session.chat_log().is_some_and(|log| {
                log.lines().any(
                    |line| matches!(line, ChatLine::Party { text: message, .. } if message == text),
                )
            })
        };
        support::wait_for_session_events(&mut session, shown).await?;
        assert!(shown(&session));

        let leave = PartyCommand::intent(PartyIntent::Leave).map_err(debug)?;
        assert_eq!(
            party::send(&mut session, &leave).await?.status,
            CommandStatus::Accepted
        );
        assert!(!member().await?);
        let refused = session
            .chat(&ChatIntent::Party {
                text: "Must never echo".into(),
            })
            .await?;
        assert_eq!(refused.disposition, ChatDisposition::NotAllowed);
        sqlx::query("SELECT pg_notify($1,'client-e2e-barrier')")
            .bind(&channel)
            .execute(&h.pool)
            .await?;
        let barrier = tokio::time::timeout(support::WAIT, listener.recv()).await??;
        assert_eq!(barrier.payload(), "client-e2e-barrier");
        assert!(session.chat_log().ok_or("chat log")?.lines().all(
            |line| !matches!(line, ChatLine::Party { text, .. } if text == "Must never echo")
        ));
        Ok(())
    })
    .await
}
