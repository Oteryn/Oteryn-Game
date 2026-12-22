//! Oressa refuses a premature confirmation and commits the first confirmed vocation.
use super::super::client_e2e_wait::for_events;
use super::super::weather_wire_fixtures::fixture_access::with_client;
use super::{DAWNPORT_CHOICE_NPC, Harness, TestResult, debug, id, scenario_with_client};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_client_runtime::npc_shop::{
    NpcIntentDisposition,
    npc_service::{NpcConversation, NpcTalkIntent},
    talk,
};
use oteryn_session::SessionEvent;

#[test]
fn oressa_requires_a_choice_before_committing_the_first_vocation_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::super::kill_reward_e2e_fixtures::scenario_thread::run("ce2e-s16a", || {
        scenario_with_client(
            "ce2e_s16a_oressa",
            70,
            30,
            Some(|h, owner, admitted| Box::pin(exercise(h, owner, admitted))),
        )
    })
}

async fn speak(
    client: &mut oteryn_session::Session<tokio::io::DuplexStream>,
    npc: oteryn_session::EntityRef,
    text: &str,
    expected: NpcIntentDisposition,
) -> TestResult<NpcConversation> {
    assert_eq!(
        talk(
            client,
            &NpcTalkIntent {
                npc_actor: npc,
                text: text.into()
            }
        )
        .await?,
        expected
    );
    for_events(client, "Oressa dialogue", |_, events| {
        events
            .iter()
            .any(|event| matches!(event, SessionEvent::NpcConversation(_)))
    })
    .await?
    .into_iter()
    .rev()
    .find_map(|event| match event {
        SessionEvent::NpcConversation(delta) => Some(delta.value),
        _ => None,
    })
    .ok_or_else(|| format!("Oressa dialogue for {text}").into())
}

async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    let npc = {
        let runtime = owner.runtime.lock().await;
        let npc = runtime
            .visible_entities()
            .npcs
            .into_iter()
            .find(|npc| runtime.npc_key(npc.actor) == Some(DAWNPORT_CHOICE_NPC))
            .ok_or("Oressa")?;
        oteryn_session::EntityRef {
            identity: npc.actor.placement_identity(),
            generation: npc.generation,
        }
    };
    with_client(
        owner,
        admitted,
        oteryn_session::CharacterId::decode(&id(41)).map_err(debug)?,
        async |mut client| {
            let greeting = speak(&mut client, npc, "hi", NpcIntentDisposition::Ok).await?;
            assert_eq!(
                greeting.lines,
                ["Welcome. Ask about a vocation when you are ready to choose."]
            );
            let refused = speak(&mut client, npc, "yes", NpcIntentDisposition::Rejected).await?;
            assert_eq!(refused.lines, ["Choose a vocation before confirming."]);
            let choice = speak(&mut client, npc, "knight", NpcIntentDisposition::Ok).await?;
            assert_eq!(
                choice.lines,
                ["Do you wish to become a knight? Say yes to confirm, or no to reconsider."]
            );
            let confirmed = speak(&mut client, npc, "yes", NpcIntentDisposition::Ok).await?;
            assert_eq!(confirmed.lines, ["Your vocation is now knight."]);
            Ok(())
        },
    )
    .await?;
    let vocation: String = sqlx::query_scalar(
        "SELECT vocation FROM game_character_build_state WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(id(41).as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(vocation, "knight");
    let receipts: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_character_build_receipts WHERE cause='vocation_choice'",
    )
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(receipts, 1);
    Ok(())
}
