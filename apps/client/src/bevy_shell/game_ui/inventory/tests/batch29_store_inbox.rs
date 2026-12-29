//! The deliveries of the store inbox on a real session: the second one is claimed, a refused
//! claim stays, and the hireling's lamp is placed.
use super::super::view::WidgetButton;
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, scenario},
    game_ui::live_client_tests::{
        Live,
        batch17_script::{Answer, Played, fault},
    },
};
use bevy::prelude::*;
use oteryn_client_runtime::{
    cui3::store::{self as wire, StoreClaimCode, StoreInboxEntry, StoreInboxPage},
    world_interaction::world_object,
};
use oteryn_session::test_support::wire::{DomainSnapshot, item_view};
use std::num::NonZeroU32;

/// Item view, the content window it requires, item use and the Store.
const CAPABILITIES: [u32; 4] = [4, 6, 15, 154];
const INBOX: u32 = 186;
const USE: u32 = 2;
const LAMP: u32 = 33;

const fn unit(marker: u8) -> [u8; 16] {
    [0, 0, 0, 0, 0, 0, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, marker]
}

const AXE: StoreInboxEntry = StoreInboxEntry {
    fulfilment_unit_id: unit(1),
    item_id: 28_553,
};
const ROD: StoreInboxEntry = StoreInboxEntry {
    fulfilment_unit_id: unit(2),
    item_id: 35_289,
};

/// `store/inbox.rs` (`dispatch-store`) answers a query, and `store/claim.rs` a claim. The axe
/// cannot be delivered. After the claims the character stands in its house, where only the lamp
/// may leave the inbox.
fn answer(payload: &[u8], waiting: &mut Vec<StoreInboxEntry>) -> Result<Answer, String> {
    if wire::decode_inbox_query(payload).is_some() {
        let home = waiting.len() == 1;
        let page = StoreInboxPage {
            entries: waiting.clone(),
            next: None,
            lamp_definition: if home { NonZeroU32::new(LAMP) } else { None },
            claims_require_channel: home,
        };
        return wire::encode_inbox_page(&page)
            .map(Answer::accept)
            .map_err(fault);
    }
    let request = wire::decode_inbox_claim_request(payload).map_err(fault)?;
    if request.fulfilment_unit_id != ROD.claim_key() {
        return Ok(Answer::reject(Vec::new()));
    }
    waiting.retain(|entry| *entry != ROD);
    wire::encode_claim_receipt(&wire::StoreClaimReceipt {
        operation_id: unit(9),
        fulfilment_unit_id: request.fulfilment_unit_id,
        result: StoreClaimCode::Committed,
        recovery_generation: 1,
        decided_at_unix_ms: 1_000,
    })
    .map(Answer::accept)
    .map_err(fault)
}

fn purse(app: &mut App) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &WidgetButton)>()
        .iter(world)
        .find_map(|(entity, button)| (*button == WidgetButton::Purse).then_some(entity))
}

/// Clicks this claim button and checks the delivery in the request.
fn claim(played: &mut Played, caption: &str, entry: StoreInboxEntry) -> TestResult {
    played.press(caption)?;
    let sent = wire::decode_inbox_claim_request(&played.sent(INBOX)?).map_err(fault)?;
    assert_eq!(sent.fulfilment_unit_id, entry.claim_key());
    Ok(())
}

fn listed(texts: &[String], caption: &str) -> bool {
    texts.iter().any(|text| text == caption)
}

#[test]
fn the_second_delivery_is_claimed_a_refused_one_stays_and_the_lamp_is_placed() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let inventory =
                item_view::encode_character_inventory(&item_view::CharacterInventory::default())
                    .map_err(fault)?;
            let container = item_view::encode_open_container(&item_view::OpenContainer::default())
                .map_err(fault)?;
            let domains = [
                (item_view::STATE_DOMAIN_CHARACTER_INVENTORY, &inventory),
                (item_view::STATE_DOMAIN_OPEN_CONTAINER, &container),
            ]
            .map(|(domain_id, payload)| DomainSnapshot {
                domain_id,
                revision: 1,
                snapshot_type: 1,
                payload,
            });
            let mut waiting = vec![AXE, ROD];
            let script = move |kind: u32, payload: &[u8]| match kind {
                INBOX => answer(payload, &mut waiting),
                USE => Ok(Answer::accept(Vec::new())),
                _ => Err("no command of this window".to_owned()),
            };
            let mut played = Played::new(size, &CAPABILITIES, &domains, script)?;
            played.client.wait("the Store of the session", |app| {
                Live::play(app).is_some_and(|play| play.link.store_panel().selected)
            })?;
            played.client.click("the store inbox button", purse)?;
            assert_eq!(played.sent(INBOX)?, wire::encode_inbox_query(None));

            claim(&mut played, "Claim item 35289", ROD)?;
            played.texts("the claimed delivery to go", |texts| {
                listed(texts, "Claim item 28553") && !listed(texts, "Claim item 35289")
            })?;
            claim(&mut played, "Claim item 28553", AXE)?;
            played.reads("The server refused the claim.")?;
            played.reads("Claim item 28553")?;

            played.press("Refresh")?;
            assert_eq!(played.sent(INBOX)?, wire::encode_inbox_query(None));
            played.reads("Return to the Channel to claim Store items")?;
            played.press("Place Hireling")?;
            let used = world_object::decode_use_intent_target(&CAPABILITIES, &played.sent(USE)?);
            assert_eq!(
                Some(used.map_err(fault)?.target),
                NonZeroU32::new(LAMP).map(world_object::UseTarget::ItemByDefinition)
            );
        }
        Ok(())
    })
}
