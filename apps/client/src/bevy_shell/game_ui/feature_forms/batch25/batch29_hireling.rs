//! The Hireling management window with two hirelings: every order names the chosen one, and a
//! paid service is bought only after its confirmation.
use super::{super::services::picks::row, fill, id, press, reads};
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, scenario},
    game_ui::live_client_tests::{
        Live,
        batch17_script::{Answer, Played, fault},
    },
};
use oteryn_protocol_oteryn::{
    hireling::management::{Entry, Refusal, Reply, Request},
    npc_service::{self, NpcConversation, NpcTradeWindow},
    store::{self, StoreCataloguePage, StoreOffer, StorePurchaseCode, StorePurchaseResult},
};
use oteryn_session::test_support::wire::DomainSnapshot;

/// Store, hireling and hireling management, with the NPC service and staff they require.
const CAPABILITIES: [u32; 5] = [3, 51, 154, 165, 250];
const MANAGEMENT: u32 = 470;
const CATALOGUE: u32 = 183;
const PURCHASE: u32 = 185;
const ANTON: [u8; 16] = id(1);
const MILA: [u8; 16] = id(2);
/// The lists of the hirelings, of the outfits and of the head colours.
const HIRELINGS: usize = 0;
const OUTFITS: usize = 1;
const HEAD: usize = 2;
const REVISION: &str = "hireling-prices-1";
/// The offers of `rulesets/economy/store/hirelings.json`.
const RENAME: (&str, &str, u64) = ("store:hireling:25438", "Hireling Name Change", 250);
const COOK: (&str, &str, u64) = ("store:hireling:1002", "Hireling Cook", 900);

fn hireling(hireling: [u8; 16], name: &str, sex: u8, look_type: u16, x: u16) -> Entry {
    Entry {
        hireling,
        name: name.into(),
        sex,
        look_type,
        colors: [10, 20, 30, 40],
        skills: 0,
        // The dress of the cook.
        outfits: 0b10,
        position: Some((x, 100, 7)),
    }
}

/// `hireling_management.rs` (`dispatch`) accepts every request it could read, and says no in
/// the reply. The first way back to the lamp finds a full inbox.
fn manage(payload: &[u8], full: &mut bool) -> Result<Answer, String> {
    let reply = match Request::decode(payload).ok_or("no management request")? {
        Request::List => Reply::State(vec![
            hireling(ANTON, "Anton", 1, 1108, 101),
            hireling(MILA, "Mila", 2, 1107, 102),
        ]),
        Request::ReturnToLamp { .. } if std::mem::take(full) => {
            Reply::Refused(Refusal::InventoryFull)
        }
        Request::ReturnToLamp { .. } | Request::Outfit { .. } => Reply::Committed,
        other @ Request::Projection => return Err(fault(other)),
    };
    Ok(Answer::accept(
        reply.encode_wire().ok_or("no management reply")?,
    ))
}

/// The page and the purchase of `store.rs` (`dispatch-store`).
fn sell(kind: u32, payload: &[u8]) -> Result<Answer, String> {
    let bytes = if kind == CATALOGUE {
        store::encode_catalogue_page(&StoreCataloguePage {
            catalog_revision: REVISION.into(),
            offers: [RENAME, COOK]
                .map(|(key, title, price)| StoreOffer {
                    offer_key: key.into(),
                    title: title.into(),
                    price,
                    currency: "TIBIA_COIN".into(),
                })
                .to_vec(),
            next_page_cursor: String::new(),
            total_coins: 5_000,
            transferable_coins: 0,
        })
    } else {
        let (request, _) = store::decode_purchase_request_with_hireling(payload).map_err(fault)?;
        store::encode_purchase_result(&StorePurchaseResult {
            code: StorePurchaseCode::Accepted,
            order_id: Some(request.purchase_request_id),
            operation_id: Some(request.purchase_request_id),
        })
    };
    bytes.map(Answer::accept).map_err(fault)
}

/// The window, opened with its keys, with the second hireling chosen in the list.
fn opened(size: [u32; 2]) -> TestResult<Played> {
    let conversation =
        npc_service::encode_npc_conversation(&NpcConversation::default()).map_err(fault)?;
    let trade = npc_service::encode_npc_trade_window(&NpcTradeWindow::default()).map_err(fault)?;
    let domains = [
        (npc_service::STATE_DOMAIN_NPC_CONVERSATION, &conversation),
        (npc_service::STATE_DOMAIN_NPC_TRADE_WINDOW, &trade),
    ]
    .map(|(domain_id, payload)| DomainSnapshot {
        domain_id,
        revision: 0,
        snapshot_type: 1,
        payload,
    });
    let mut full = true;
    let mut played = Played::new(
        size,
        &CAPABILITIES,
        &domains,
        move |kind, payload| match kind {
            MANAGEMENT => manage(payload, &mut full),
            CATALOGUE | PURCHASE => sell(kind, payload),
            _ => Err("no command of this window".into()),
        },
    )?;
    let client = &mut played.client;
    client.wait("hireling management of the session", |app| {
        Live::play(app).is_some_and(|play| play.link.hireling_management_panel().selected)
    })?;
    client.press_chord("CTRL+SHIFT+H")?;
    reads(client, "Anton")?;
    row(client, HIRELINGS, "Mila")?;
    // The choice alone takes the hireling; its sex and its dresses stand beside the list.
    reads(client, "Female")?;
    press(client, "Select hireling")?;
    reads(client, "Citizen")?;
    Ok(played)
}

/// The next management command that is not the list, which the window also reads on its own.
fn order(played: &mut Played) -> TestResult<Option<Request>> {
    loop {
        let request = Request::decode(&played.sent(MANAGEMENT)?);
        if request != Some(Request::List) {
            return Ok(request);
        }
    }
}

#[test]
fn the_second_hireling_is_dressed_and_sent_back_and_a_full_inbox_is_named() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut played = opened(size)?;
            row(&mut played.client, OUTFITS, "Cook")?;
            row(&mut played.client, HEAD, "15")?;
            press(&mut played.client, "Save outfit")?;
            // A female cook wears 1113 (`hireling.lua`).
            assert_eq!(
                order(&mut played)?,
                Some(Request::Outfit {
                    hireling: MILA,
                    look_type: 1113,
                    colors: [15, 20, 30, 40],
                })
            );
            reads(&mut played.client, "Outfit saved")?;
            for answer in ["Inbox is full", "Returned to lamp"] {
                press(&mut played.client, "Return to lamp")?;
                assert_eq!(
                    order(&mut played)?,
                    Some(Request::ReturnToLamp { hireling: MILA })
                );
                reads(&mut played.client, answer)?;
            }
        }
        Ok(())
    })
}

/// Reviews with this button, checks that nothing was bought yet, confirms and returns the
/// purchase.
fn buy(
    played: &mut Played,
    caption: &str,
    review: &str,
) -> TestResult<(
    store::StorePurchaseRequest,
    Option<store::StoreHirelingCustomization>,
)> {
    press(&mut played.client, caption)?;
    reads(&mut played.client, review)?;
    reads(&mut played.client, "Press Confirm to buy.")?;
    assert!(
        played.unread(PURCHASE).is_empty(),
        "bought without a Confirm"
    );
    press(&mut played.client, "Confirm")?;
    let payload = played.sent(PURCHASE)?;
    reads(&mut played.client, "Purchase completed.")?;
    assert!(played.unread(PURCHASE).is_empty(), "bought twice");
    Ok(store::decode_purchase_request_with_hireling(&payload).map_err(fault)?)
}

#[test]
fn a_new_name_and_a_job_are_bought_for_the_second_hireling_only_after_the_confirmation()
-> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut played = opened(size)?;
            press(&mut played.client, "Confirm")?;
            reads(&mut played.client, "Choose a configuration to review first")?;
            press(&mut played.client, "Load prices")?;
            let asked = store::decode_catalogue_request(&played.sent(CATALOGUE)?);
            assert_eq!(asked.map_err(fault)?.category, "houses.hirelings");
            reads(&mut played.client, "Hireling Cook: 900 TIBIA_COIN")?;

            let (request, chosen) = buy(
                &mut played,
                "Unlock Cook",
                "Hireling Cook for Mila: 900 TIBIA_COIN?",
            )?;
            assert_eq!(
                (request.offer_key.as_str(), request.price, chosen),
                (COOK.0, COOK.2, None)
            );
            assert_eq!(request.catalog_revision, REVISION);

            // A second purchase waits until the list has been read again.
            press(&mut played.client, "Refresh")?;
            played.client.wait("the finished purchase to go", |app| {
                super::window(app).is_some_and(|root| {
                    let text = super::texts(app.world(), root);
                    !text.contains("Purchase completed.") && !text.contains("Waiting for")
                })
            })?;
            fill(&mut played.client, 6, "Clara")?;
            let (request, chosen) = buy(
                &mut played,
                "Rename",
                "Hireling Name Change for Mila: 250 TIBIA_COIN?",
            )?;
            assert_eq!(
                (request.offer_key.as_str(), request.price),
                (RENAME.0, RENAME.2)
            );
            assert_eq!(
                chosen,
                Some(store::StoreHirelingCustomization {
                    hireling_id: Some(MILA),
                    name: Some("Clara".into()),
                    sex: None,
                })
            );
        }
        Ok(())
    })
}
