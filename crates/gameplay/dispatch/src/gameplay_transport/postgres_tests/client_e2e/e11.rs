use super::super::coin_platform_fixtures as peer;
use super::super::fixture::{Harness, debug, id};
use super::TestResult;
use super::support::{self, Case, count, count_for_item, runtime, with_step_peer};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_client_ui::store::{StorePanel, gift_control, gift_result};
use runtime::raw_feature::send;
use std::sync::{Arc, Mutex};

const RECIPIENT: &str = "Gift Recipient";

#[test]
fn client_e2e_e11_gift_shows_receipt_and_refuses_insufficient_coins() -> TestResult {
    support::scenario(Case::E11)
}

pub(super) async fn platform(
    h: &Harness,
) -> TestResult<crate::gameplay_transport::store::StorePlatform> {
    use super::super::store_fixtures::uuid;
    use crate::{
        durability::guild_chat_fixture as chars, native_admission_source::store::StoreClient,
    };

    let recipient = chars::sid(91, 1);
    let account = chars::sid(91, 2);
    chars::historical_character(
        &h.pool,
        91,
        crate::domain::CharacterId::from_bytes(recipient).map_err(debug)?,
        account,
        id(99),
        RECIPIENT,
    )
    .await?;
    let mut state = peer::State::default();
    state.wallets.insert(
        uuid(&id(40)),
        peer::Wallet {
            transferable: 100,
            non_transferable: 200,
            reserved: 0,
        },
    );
    state
        .wallets
        .insert(uuid(&account), peer::Wallet::default());
    let client = StoreClient::new(Box::new(peer::NoStore), "platform-test".into())
        .with_coins(Some(peer::client(&Arc::new(Mutex::new(state)))));
    Ok(Arc::new(tokio::sync::Mutex::new(client)))
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    with_step_peer(owner, admitted, async |mut client| {
        let mut panel = StorePanel { selected: client.is_selected(runtime::coin_transfer::CAPABILITY), ..Default::default() };
        let operation = id(120);
        for (action, amount) in [(0, "325"), (0, "25"), (1, "25")] {
            let (request, command) = gift_control(&mut panel, action, [RECIPIENT.into(), amount.into()], operation).ok_or("gift command")?;
            if action == 1 {
                panel.gift.confirmed = Some(request.clone());
            }
            panel.gift.pending = Some(request);
            gift_result(&mut panel, &send(&mut client, &command).await?);
            panel.gift.pending = None;
            match amount {
                "325" => {
                    assert_eq!(panel.feedback.as_deref(), Some("You do not have enough transferable coins for this gift."));
                    assert_eq!(count(h, "SELECT count(*) FROM game_coin_operations").await?, 0);
                }
                _ if action == 0 => {
                    assert_eq!(panel.gift_reviewed.as_ref().ok_or("visible quote")?.amount, 25);
                    assert!(panel.feedback.as_deref().is_some_and(|text| text.contains("Review gift to Gift Recipient: 25 coins. Balance: 300.")));
                }
                _ => {
                    assert!(panel.gift.receipt.contains("Amount: 25\r\nBalance after: 275"));
                    assert_eq!(panel.gift.last_operation, Some(operation));
                }
            }
        }
        assert_eq!(count_for_item(h, "SELECT count(*) FROM game_coin_operations WHERE operation_id=encode($1,'hex')::uuid AND kind='transfer' AND amount=25", 120).await?, 1);
        assert_eq!(count_for_item(h, "SELECT count(*) FROM game_coin_receipts WHERE operation_id=encode($1,'hex')::uuid", 120).await?, 1);
        Ok(())
    }).await
}
