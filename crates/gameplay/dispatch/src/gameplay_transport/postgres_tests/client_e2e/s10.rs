//! The captain quotes the fare, refuses insufficient funds, and settles a paid passage.
use super::super::client_e2e_combat_wait as combat_wait;
use super::super::fixture::{Harness, debug, id};
use super::super::npc_paid_travel_fixtures::{scenario_with_client, seed_bank};
use super::{TestResult, support};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_client_runtime::npc_shop::{
    NpcIntentDisposition,
    npc_service::{NpcConversation, NpcConversationState, NpcTalkIntent},
    talk,
};
use oteryn_session::SessionEvent;
use std::time::Duration;

const WAIT_FOR_CONVERSATION: Duration = Duration::from_secs(15);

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

async fn conversation(
    client: &mut support::Client,
    ready: impl Fn(&NpcConversation) -> bool,
) -> TestResult<NpcConversation> {
    tokio::time::timeout(WAIT_FOR_CONVERSATION, async {
        loop {
            for event in client.wait_for_events(WAIT_FOR_CONVERSATION).await? {
                if let SessionEvent::NpcConversation(delta) = event
                    && ready(&delta.value)
                {
                    return Ok(delta.value);
                }
            }
        }
    })
    .await?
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
            let confirming = Some((captain, NpcConversationState::Confirming));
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
                if text == "venore" {
                    let quote = conversation(&mut client, |value| value.open == confirming).await?;
                    assert_eq!(quote.open, confirming);
                    assert_eq!(
                        quote.lines,
                        ["Do you seek a passage to Venore for 170 gold?"]
                    );
                }
            }
            conversation(&mut client, |value| {
                value
                    .lines
                    .iter()
                    .any(|line| line.contains("don't have enough money"))
            })
            .await?;
            assert_eq!(
                support::count(h, "SELECT count(*) FROM game_newhaven_travel_receipts").await?,
                0
            );

            let mut tx = h.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role=replica")
                .execute(&mut *tx)
                .await?;
            // Bank shortfalls are payable only once the V2 fee tuple is active.
            sqlx::query("INSERT INTO game_type2_audit_activation VALUES(1,now()) ON CONFLICT (id) DO NOTHING")
                .execute(&mut *tx)
                .await?;
            seed_bank(&mut tx).await?;
            tx.commit().await?;
            // All preceding intents are older than this semantic clock sample.
            let next_window =
                owner.owner_now().get() + oteryn_gameplay_npc::npc_command::RATE_WINDOW_MICROS;
            tokio::time::timeout(WAIT_FOR_CONVERSATION, async {
                while owner.owner_now().get() < next_window {
                    client.service_liveness(Duration::from_millis(25)).await?;
                }
                Ok::<_, oteryn_session::SessionError>(())
            })
            .await??;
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
                if text == "venore" {
                    let quote = conversation(&mut client, |value| value.open == confirming).await?;
                    assert_eq!(
                        quote.lines,
                        ["Do you seek a passage to Venore for 170 gold?"]
                    );
                }
            }
            conversation(&mut client, |value| value.open.is_none()).await?;
            combat_wait::for_client_state(&mut client, "arrival in Venore", |client| {
                let at = client.world_spatial().actor_position;
                (at.x, at.y, at.floor) == (32954, 32022, 6)
            })
            .await?;
            Ok(())
        },
    )
    .await?;
    assert_eq!(
        support::count(h, "SELECT count(*) FROM game_newhaven_travel_receipts").await?,
        1
    );
    // The seeded bank balance of 200 paid the whole fare.
    assert_eq!(
        support::count(
            h,
            "SELECT fare_gold_units FROM game_newhaven_travel_receipts"
        )
        .await?,
        170
    );
    let balance: i64 = sqlx::query_scalar(
        "SELECT balance FROM game_account_bank_balances WHERE account_id=encode($1,'hex')::uuid",
    )
    .bind(id(40).as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(balance, 30);
    assert_eq!(
        support::count(
            h,
            "SELECT count(*) FROM game_newhaven_travel_receipts WHERE arrived_at IS NOT NULL",
        )
        .await?,
        1
    );
    Ok(())
}
