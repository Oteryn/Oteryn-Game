use management::{Intent, Panel, wire};
use oteryn_client_runtime::{
    CommandStatus,
    cui3::store::{self as wire_store, StoreCataloguePage, StoreOffer, StorePurchaseCode},
    raw_feature::GatedCommandResult,
    server_mechanic::ServerMechanicResponse,
};
use oteryn_client_ui::{hireling_management as management, store};

fn id(last: u8) -> [u8; 16] {
    [0, 0, 0, 0, 0, 0, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, last]
}

fn management_reply(command_id: u64, payload: Vec<u8>) -> GatedCommandResult {
    GatedCommandResult {
        command_id,
        status: CommandStatus::Accepted,
        server_sequence: command_id,
        payload,
    }
}

#[test]
fn hireling_wire_replay_preserves_selection_through_outfit_refusal_service_purchase_and_recall()
-> Result<(), Box<dyn std::error::Error>> {
    let mut panel = Panel {
        selected: true,
        ..Panel::default()
    };
    let alice = wire::Entry {
        hireling: id(1),
        name: "Alice".into(),
        sex: 2,
        look_type: 1107,
        colors: [1, 2, 3, 4],
        skills: 0,
        outfits: 1,
        position: Some((7, 9, 1)),
    };
    let mut ava = alice.clone();
    ava.hireling = id(2);
    ava.name = "Ava".into();
    ava.position = Some((8, 9, 1));
    let entries = vec![alice, ava];
    management::request(&mut panel, Intent::List).ok_or("list request")?;
    let list = wire::Reply::State(entries.clone())
        .encode_wire()
        .ok_or("list reply")?;
    assert!(management::apply_result(
        &mut panel,
        &management_reply(1, list)
    ));
    assert!(management::select(&mut panel, 1));

    let request = management::request(
        &mut panel,
        Intent::Outfit {
            look_type: 1109,
            colors: [5, 6, 7, 8],
        },
    )
    .ok_or("outfit request")?;
    assert_eq!(wire::Request::decode(&request.payload), panel.pending);
    assert_eq!(
        panel.pending,
        Some(wire::Request::Outfit {
            hireling: id(2),
            look_type: 1109,
            colors: [5, 6, 7, 8],
        })
    );
    assert!(!management::select(&mut panel, 0));
    // Command 470 refusal payload when the server no longer grants the listed outfit.
    assert!(!management::apply_result(
        &mut panel,
        &management_reply(2, vec![2, 4])
    ));
    assert_eq!(panel.identity, Some(id(2)));
    assert_eq!(panel.entries, entries);
    assert_eq!(panel.feedback, Some("This outfit is not owned"));
    assert_eq!(panel.pending, None);

    let mut shop = store::StorePanel {
        selected: true,
        hireling_id: panel.identity,
        purchase_request_id: id(3),
        purchase_confirmed: true,
        catalogue: Some(StoreCataloguePage {
            catalog_revision: "house-services".into(),
            offers: vec![StoreOffer {
                offer_key: "store:hireling:1002".into(),
                title: "Hireling Cook".into(),
                price: 900,
                currency: "TIBIA_COIN".into(),
            }],
            next_page_cursor: String::new(),
            total_coins: 1000,
            transferable_coins: 0,
        }),
        ..store::StorePanel::default()
    };
    let purchase = store::purchase(&mut shop).ok_or("Cook purchase")?;
    assert_eq!((purchase.capability, purchase.command_type), (154, 185));
    let (quote, customization) =
        wire_store::decode_purchase_request_with_hireling(&purchase.payload)
            .map_err(|error| format!("{error:?}"))?;
    assert_eq!(
        (quote.offer_key.as_str(), quote.price),
        ("store:hireling:1002", 900)
    );
    assert_eq!(
        customization, None,
        "Cook applies to all of the character's hirelings"
    );
    assert!(shop.pending);
    // Command 185 receipt payload with its order and delivery operation UUIDs.
    let payload = [[8, 1, 18, 16].as_slice(), &id(4), &[26, 16], &id(5)].concat();
    store::apply_result(
        &mut shop,
        &ServerMechanicResponse {
            command_id: 3,
            status: CommandStatus::Accepted,
            server_sequence: 3,
            payload,
        },
    );
    assert!(!shop.pending);
    assert_eq!(shop.confirmed_purchase, None);
    assert_eq!(shop.feedback, None);
    let receipt = shop.purchase.as_ref().ok_or("displayed purchase receipt")?;
    assert_eq!(
        (receipt.code, receipt.order_id, receipt.operation_id),
        (StorePurchaseCode::Accepted, Some(id(4)), Some(id(5)))
    );
    assert!(store::panel_text(&shop).contains("Purchase completed."));
    assert_eq!(panel.identity, Some(id(2)));

    let recall = management::request(&mut panel, Intent::Return).ok_or("recall request")?;
    assert_eq!(
        wire::Request::decode(&recall.payload),
        Some(wire::Request::ReturnToLamp { hireling: id(2) })
    );
    assert_eq!(
        panel.pending,
        Some(wire::Request::ReturnToLamp { hireling: id(2) })
    );
    assert_eq!(panel.feedback, None);
    // Command 470 committed recall payload.
    assert!(management::apply_result(
        &mut panel,
        &management_reply(4, vec![1])
    ));
    assert_eq!(panel.identity, Some(id(2)));
    assert_eq!(panel.pending, None);
    assert_eq!(panel.entries[0], entries[0]);
    assert_eq!(
        panel.entries[1],
        wire::Entry {
            position: None,
            ..entries[1].clone()
        }
    );
    assert_eq!(
        panel.feedback,
        Some("Returned to lamp; refresh to read current server state")
    );
    Ok(())
}
