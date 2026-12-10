//! The captain quotes the fare, refuses insufficient funds, and settles a paid passage.
use super::super::fixture::{Harness, debug, id};
use super::super::npc_paid_travel_fixtures::{scenario_with_client, seed_bank};
use super::{TestResult, support};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_client_runtime::npc_shop::{
    NpcIntentDisposition,
    npc_service::{NpcConversationState, NpcTalkIntent},
    talk,
};
use oteryn_session::SessionEvent;

#[test]
fn travel_dialogue_reports_fare_refusal_and_committed_arrival_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "ce2e-s10",
        256 << 20,
        || {
            scenario_with_client(
                false,
                false,
                Some(|h, owner, admitted| Box::pin(exercise(h, owner, admitted))),
            )
        },
    )
}

async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    let captain = {
        let runtime = owner.runtime.lock().await;
        let npc = runtime
            .visible_entities()
            .npcs
            .into_iter()
            .find(|npc| runtime.npc_key(npc.actor) == Some("oteryn:npc.captain_bluebear"))
            .ok_or("captain")?;
        oteryn_session::EntityRef {
            identity: npc.actor.placement_identity(),
            generation: npc.generation,
        }
    };
    support::with_client(
        owner,
        admitted,
        oteryn_protocol_oteryn::CharacterId::decode(&id(41)).map_err(debug)?,
        async |mut client| {
            let mut latest = None;
            for text in ["hi", "venore", "yes"] {
                assert_eq!(
                    talk(
                        &mut client,
                        &NpcTalkIntent {
                            npc_actor: captain,
                            text: text.into()
                        }
                    )
                    .await?,
                    NpcIntentDisposition::Ok
                );
                client
                    .service_liveness(std::time::Duration::from_millis(100))
                    .await?;
                latest = client
                    .take_events()
                    .into_iter()
                    .rev()
                    .find_map(|event| match event {
                        SessionEvent::NpcConversation(delta) => Some(delta.value),
                        _ => None,
                    });
                if text == "venore" {
                    let quote = latest.as_ref().ok_or("fare quote")?;
                    assert_eq!(
                        quote.open,
                        Some((captain, NpcConversationState::Confirming))
                    );
                    assert_eq!(
                        quote.lines,
                        ["Do you seek a passage to Venore for 170 gold?"]
                    );
                }
            }
            let refusal = latest.ok_or("fare refusal message")?;
            assert!(
                refusal
                    .lines
                    .iter()
                    .any(|line| line.contains("don't have enough money"))
            );
            assert_eq!(
                support::count(h, "SELECT count(*) FROM game_newhaven_travel_receipts").await?,
                0
            );

            let mut tx = h.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role=replica")
                .execute(&mut *tx)
                .await?;
            seed_bank(&mut tx).await?;
            tx.commit().await?;
            // The refusal consumed talk tokens. Keep the session live through their reset.
            client
                .service_liveness(std::time::Duration::from_millis(1050))
                .await?;
            for text in ["venore", "yes"] {
                assert_eq!(
                    talk(
                        &mut client,
                        &NpcTalkIntent {
                            npc_actor: captain,
                            text: text.into()
                        }
                    )
                    .await?,
                    NpcIntentDisposition::Ok
                );
            }
            client
                .service_liveness(std::time::Duration::from_millis(200))
                .await?;
            assert!(client.take_events().into_iter().any(|event| matches!(event,
                SessionEvent::NpcConversation(delta) if delta.value.open.is_none()
            )));
            Ok(())
        },
    )
    .await?;
    assert_eq!(
        support::count(h, "SELECT count(*) FROM game_newhaven_travel_receipts").await?,
        1
    );
    Ok(())
}
