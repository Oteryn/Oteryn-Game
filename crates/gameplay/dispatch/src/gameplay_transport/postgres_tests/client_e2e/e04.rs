use super::super::client_e2e_combat_wait as client_wait;
use super::TestResult;
use super::super::client_e2e_runtime::play;
use super::support::{Client, runtime};
use crate::bestiary_postgres_harness::{Harness, id};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_client_ui::player_trade::{Intent, PlayerTradePanel, apply_result, request};
use runtime::player_trade::{EntityRef, player_trade::State, send};
use std::{future::Future, pin::Pin};

#[test]
fn client_e2e_e04_trade_swaps_both_backpacks_and_refuses_unavailable_item() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::super::player_trade_fixtures::run_client(drive)
}

fn drive<'a>(
    h: &'a Harness,
    owner: &'a ComposedFreshAdmission<'_, '_, '_>,
    admitted: [AdmittedSession; 2],
    targets: [EntityRef; 2],
) -> Pin<Box<dyn Future<Output = TestResult> + 'a>> {
    Box::pin(async move {
        let [a, b] = admitted;
        let (start_b, start) = tokio::sync::oneshot::channel();
        let (publish_b, admitted_b) = tokio::sync::oneshot::channel();
        let (finish, did_finish) = tokio::sync::oneshot::channel();
        tokio::try_join!(
            play(owner, a, async |client_a| {
                start_b.send(()).map_err(|()| "start second trader")?;
                exercise(h, admitted, targets, client_a, admitted_b.await?).await?;
                finish.send(()).map_err(|()| "finish second trader")?;
                Ok(())
            }),
            async {
                start.await?;
                play(owner, b, async |client_b| {
                    publish_b
                        .send(client_b)
                        .map_err(|_| "deliver second client")?;
                    did_finish.await?;
                    Ok(())
                })
                .await
            }
        )?;
        Ok(())
    })
}

async fn exercise(
    h: &Harness,
    admitted: [AdmittedSession; 2],
    targets: [EntityRef; 2],
    mut a: Client,
    mut b: Client,
) -> TestResult {
    let mut first = PlayerTradePanel {
        selected: true,
        ..Default::default()
    };
    let mut second = first.clone();
    let from_a = *a
        .inventory()
        .and_then(|inventory| inventory.entries.first())
        .ok_or("first trader's item")?;
    let from_b = *b
        .inventory()
        .and_then(|inventory| inventory.entries.first())
        .ok_or("second trader's item")?;

    trade(
        &mut a,
        &mut first,
        Intent::Offer {
            partner: targets[1],
            item: u64::MAX,
        },
    )
    .await?;
    assert_eq!(first.feedback, Some("This item cannot be traded."));
    assert_eq!(a.inventory().ok_or("first backpack")?.entries, [from_a]);
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_player_trades")
            .fetch_one(&h.pool)
            .await?,
        0
    );

    trade(
        &mut a,
        &mut first,
        Intent::Offer {
            partner: targets[1],
            item: from_a.handle.get(),
        },
    )
    .await?;
    let offered = first
        .state
        .as_ref()
        .and_then(|state| state.own.as_ref())
        .ok_or("visible trade offer")?;
    assert_eq!(
        (offered.definition, offered.count),
        (from_a.item_definition_ref.get(), from_a.count.get())
    );
    let invitation = wait_trade(&mut b, "incoming trade invitation", |state| {
        state.phase == 1 && state.partner == Some(targets[0]) && !state.message.is_empty()
    })
    .await?;
    assert_eq!(invitation.trade_id, None, "an invitation has no paired trade id");
    assert_eq!((invitation.own, invitation.counter), (None, None));
    second.state = Some(invitation);
    trade(
        &mut b,
        &mut second,
        Intent::Offer {
            partner: targets[0],
            item: from_b.handle.get(),
        },
    )
    .await?;
    let paired = wait_trade(&mut a, "trade counteroffer", |state| {
        state.phase == 2 && state.counter.is_some()
    })
    .await?;
    let trade_id = paired.trade_id.ok_or("paired trade id")?;
    let counterparty = wait_trade(&mut b, "paired trade projection", |state| {
        state.phase == 2 && state.counter.is_some()
    })
    .await?;
    assert_eq!(counterparty.trade_id, Some(trade_id));
    first.state = Some(paired);

    trade(&mut a, &mut first, Intent::Accept).await?;
    assert!(first.state.as_ref().is_some_and(|state| state.accepted[0]));
    second.state = Some(wait_trade(&mut b, "partner trade acceptance", |state| state.accepted[1]).await?);
    trade(&mut b, &mut second, Intent::Accept).await?;
    assert!(
        second
            .state
            .as_ref()
            .is_some_and(|state| state.phase == 4 && state.reason == 1)
    );
    wait_trade(&mut a, "completed trade", |state| state.phase == 4 && state.reason == 1).await?;

    for (client, expected) in [(&mut a, from_b), (&mut b, from_a)] {
        client_wait::for_client_state(client, "swapped trade inventory", |client| {
            client.inventory().is_some_and(|inventory| {
                inventory
                    .entries
                    .iter()
                    .any(|item| item.item_definition_ref == expected.item_definition_ref)
            })
        })
        .await?;
        let inventory = client.inventory().ok_or("swapped backpack")?;
        assert_eq!(inventory.entries.len(), 1);
        assert_eq!(
            (
                inventory.entries[0].item_definition_ref,
                inventory.entries[0].count
            ),
            (expected.item_definition_ref, expected.count)
        );
    }
    for (owner, item) in [(admitted[0], 93), (admitted[1], 91)] {
        let character = owner
            .item_fence
            .ok_or("trade character fence")?
            .character_id;
        let present: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid AND character_id=encode($2,'hex')::uuid)")
            .bind(id(item).as_slice()).bind(character.as_bytes().as_slice()).fetch_one(&h.pool).await?;
        assert!(present);
    }
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_player_trades")
            .fetch_one(&h.pool)
            .await?,
        1
    );
    Ok(())
}

async fn trade(client: &mut Client, panel: &mut PlayerTradePanel, intent: Intent) -> TestResult {
    let command = request(panel, intent).ok_or("player trade command")?;
    apply_result(panel, &send(client, &command).await?);
    Ok(())
}

async fn wait_trade(
    client: &mut Client,
    stage: &'static str,
    ready: impl Fn(&State) -> bool,
) -> TestResult<State> {
    client_wait::for_client_state(client, stage, |client| {
        client.player_trade_state().as_ref().is_some_and(&ready)
    })
    .await?;
    client.player_trade_state().ok_or_else(|| stage.into())
}
