//! The transfer and the disposition of a house: reviewed, confirmed and answered on a real session.
use super::super::houses::Field;
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, player_keys::button_captioned, scenario},
    game_ui::live_client_tests::{Live, texts},
};
use bevy::{
    input::{ButtonState, keyboard::Key},
    prelude::*,
};
use oteryn_client_runtime::CommandStatus;
use oteryn_protocol_oteryn::{
    house::CAPABILITY_HOUSE_V1,
    house_sale::{
        COMMAND, HouseSaleReply, HouseSaleRequest, HouseSaleRow, encode_reply, encode_request,
    },
    refusal_detail::{CAPABILITY_COMMAND_REFUSAL_DETAIL_V1, CAPABILITY_REFUSAL_DETAIL_V1},
};

const CAPABILITIES: [u32; 3] = [
    CAPABILITY_HOUSE_V1,
    CAPABILITY_REFUSAL_DETAIL_V1,
    CAPABILITY_COMMAND_REFUSAL_DETAIL_V1,
];
const NOW: i64 = 1_800_000_000_000;
/// Two days later, inside the notice window of `game_house_sale_port`.
const DUE: i64 = 1_800_172_800_000;
const DUE_TEXT: &str = "2027-01-17 08:00:00 UTC";
const OWN: &str = "oteryn:content.house.fibula_village_3";
const OFFERED: &str = "oteryn:content.house.demon_tower";
const PLAYER: &str = "Tomas Reed";
const BUYER: &str = "Mira Vale";
/// `OwnershipPanel::prepare` for an action the server does not allow on the row.
const UNAVAILABLE: &str = "This action is unavailable";
const SELLER: &str = "Elara Vale";

fn field(app: &mut App, wanted: usize) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Field)>()
        .iter(world)
        .find_map(|(entity, field)| (field.0 == wanted).then_some(entity))
}

/// The outermost node of the house window.
fn window(app: &mut App) -> Option<Entity> {
    let mut entity = field(app, 0)?;
    let world = app.world();
    while let Some(parent) = world.get::<ChildOf>(entity) {
        entity = parent.parent();
    }
    Some(entity)
}

/// The house of the player. Names and rents: `content/houses/houses-00000-00499.json`; `allowed`
/// here and below: `game_house_sale_projection` (migration 2604).
fn own(revision: u64) -> HouseSaleRow {
    HouseSaleRow {
        house: OWN.into(),
        name: "Fibula Village 3".into(),
        revision,
        owner: PLAYER.into(),
        recipient: String::new(),
        transfer_state: 0,
        due_at_unix_ms: 0,
        price: 0,
        rent: 80_000,
        allowed: 10,
        move_out_state: 0,
    }
}

/// The house another player offers to this one.
fn offered() -> HouseSaleRow {
    HouseSaleRow {
        house: OFFERED.into(),
        name: "Demon Tower".into(),
        revision: 4,
        owner: SELLER.into(),
        recipient: PLAYER.into(),
        transfer_state: 1,
        due_at_unix_ms: DUE,
        price: 5_000,
        rent: 100_000,
        allowed: 96,
        move_out_state: 0,
    }
}

/// Answers as `house_sale_wire` (`crates/gameplay/dispatch-house`) does: every accepted action
/// returns the fresh list in the order of the house keys.
fn answer(live: &mut Live, id: u64, rows: Vec<HouseSaleRow>) -> TestResult {
    let reply = encode_reply(&HouseSaleReply {
        now_unix_ms: NOW,
        rows,
        has_more: false,
    })
    .map_err(|error| format!("{error:?}"))?;
    live.reply(id, CommandStatus::Accepted, &reply)?;
    live.client.wait("the answer to the house command", |app| {
        Live::play(app).is_some_and(|play| !play.link.house_ownership_panel().model.pending())
    })
}

/// Clicks the button and lets the window draw what the click changed.
fn press(live: &mut Live, caption: &str) -> TestResult {
    let client = &mut live.client;
    client.option_press(caption, |app| button_captioned(app, caption))?;
    for _ in 0..3 {
        client.app.update();
    }
    Ok(())
}

fn typed(live: &mut Live, wanted: usize, text: &str) -> TestResult {
    live.client
        .option_type(&format!("field {wanted}"), |app| field(app, wanted), text)
}

/// The next command is this one. `Live::request` takes the commands in their order, so nothing
/// was sent before it.
fn sent(live: &mut Live, wanted: &HouseSaleRequest) -> TestResult<u64> {
    let (id, payload) = live.request(COMMAND)?;
    let bytes = encode_request(wanted).map_err(|error| format!("{error:?}"))?;
    assert_eq!(payload, bytes, "wanted {wanted:?}");
    Ok(id)
}

fn action(action: u8, house: &str, revision: u64) -> HouseSaleRequest {
    HouseSaleRequest {
        action,
        house: house.into(),
        expected_revision: revision,
        due_at_unix_ms: 0,
        recipient: String::new(),
        price: 0,
        after_house: String::new(),
    }
}

/// The house window with the offered house first and the own house second.
fn listed(size: [u32; 2]) -> TestResult<Live> {
    let mut live = Live::new(size, &CAPABILITIES, &[])?;
    let client = &mut live.client;
    client.wait("the houses of the session", |app| {
        Live::play(app).is_some_and(|play| play.link.house_panel().model.selected)
    })?;
    let held = [
        (KeyCode::ControlLeft, Key::Control),
        (KeyCode::ShiftLeft, Key::Shift),
    ];
    for (code, key) in held.clone() {
        client.key(code, key, ButtonState::Pressed)?;
    }
    client.type_text(&[(KeyCode::KeyH, "H")])?;
    for (code, key) in held {
        client.key(code, key, ButtonState::Released)?;
    }
    press(&mut live, "Owned / incoming")?;
    let id = sent(&mut live, &HouseSaleRequest::catalogue(String::new()))?;
    answer(&mut live, id, vec![offered(), own(7)])?;
    live.reads("2. Fibula Village 3", window)?;
    Ok(live)
}

const OFFER: &str = "Offer Fibula Village 3 to Mira Vale at 2027-01-17 08:00:00 UTC for 200000 gold? \
    The recipient must also reserve 80000 gold rent.";

/// Reviews the offer of the second house, leaves one review and has a second one on the window.
fn reviewed_offer(size: [u32; 2]) -> TestResult<Live> {
    let mut live = listed(size)?;
    typed(&mut live, 2, "2")?;
    typed(&mut live, 3, "200000")?;
    typed(&mut live, 4, BUYER)?;
    typed(&mut live, 5, DUE_TEXT)?;
    press(&mut live, "Review transfer")?;
    live.reads(OFFER, window)?;
    press(&mut live, "Cancel review")?;
    live.client.wait("the review left", |app| {
        window(app).is_some_and(|root| !texts(app.world(), root).contains(OFFER))
    })?;
    press(&mut live, "Confirm reviewed action")?;
    press(&mut live, "Review transfer")?;
    live.reads(OFFER, window)?;
    Ok(live)
}

fn offer() -> HouseSaleRequest {
    HouseSaleRequest {
        due_at_unix_ms: DUE,
        recipient: BUYER.into(),
        price: 200_000,
        ..action(3, OWN, 7)
    }
}

/// A price typed after the review does not reach the server: the terms on the window do.
#[test]
fn a_transfer_offers_the_second_house_on_the_reviewed_terms() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = reviewed_offer(size)?;
            typed(&mut live, 3, "1")?;
            live.reads(OFFER, window)?;
            press(&mut live, "Confirm reviewed action")?;
            let id = sent(&mut live, &offer())?;
            let promised = HouseSaleRow {
                recipient: BUYER.into(),
                transfer_state: 1,
                due_at_unix_ms: DUE,
                price: 200_000,
                allowed: 16,
                ..own(8)
            };
            answer(&mut live, id, vec![offered(), promised])?;
            // The offer the server now holds is the one the window takes back.
            press(&mut live, "Review cancel transfer")?;
            live.reads(
                "Cancel the transfer of Fibula Village 3 to Mira Vale on 2027-01-17 08:00:00 UTC?",
                window,
            )?;
            press(&mut live, "Confirm reviewed action")?;
            let id = sent(&mut live, &action(4, OWN, 8))?;
            answer(&mut live, id, vec![offered(), own(9)])?;
            press(&mut live, "Review cancel transfer")?;
            live.reads(UNAVAILABLE, window)?;
        }
        Ok(())
    })
}

#[test]
fn a_refused_transfer_is_named_and_not_sent_again() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = reviewed_offer(size)?;
            press(&mut live, "Confirm reviewed action")?;
            let id = sent(&mut live, &offer())?;
            // `HouseSaleReply::Rejected` of `house_sale_wire`: a recipient without Premium.
            live.reply(id, CommandStatus::Rejected, &[])?;
            live.reads(
                "The server refused the action; refresh the house list",
                window,
            )?;
            press(&mut live, "Confirm reviewed action")?;
            press(&mut live, "Owned / incoming")?;
            let id = sent(&mut live, &HouseSaleRequest::catalogue(String::new()))?;
            answer(&mut live, id, vec![offered(), own(7)])?;
            live.reads("2. Fibula Village 3", window)?;
        }
        Ok(())
    })
}

#[test]
fn an_own_house_is_left_and_kept_only_after_the_confirmation() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = listed(size)?;
            typed(&mut live, 2, "2")?;
            typed(&mut live, 5, DUE_TEXT)?;
            let notice = "Move out of Fibula Village 3 at 2027-01-17 08:00:00 UTC?";
            press(&mut live, "Review move-out")?;
            live.reads(notice, window)?;
            press(&mut live, "Cancel review")?;
            press(&mut live, "Review move-out")?;
            live.reads(notice, window)?;
            press(&mut live, "Confirm reviewed action")?;
            let wanted = HouseSaleRequest {
                due_at_unix_ms: DUE,
                ..action(1, OWN, 7)
            };
            let id = sent(&mut live, &wanted)?;
            let leaving = HouseSaleRow {
                due_at_unix_ms: DUE,
                allowed: 4,
                move_out_state: 1,
                ..own(8)
            };
            answer(&mut live, id, vec![offered(), leaving])?;
            // The house keeps its notice until the player takes it back.
            press(&mut live, "Review cancel move-out")?;
            live.reads(
                "Cancel the scheduled move-out from Fibula Village 3 on 2027-01-17 08:00:00 UTC?",
                window,
            )?;
            press(&mut live, "Confirm reviewed action")?;
            let id = sent(&mut live, &action(2, OWN, 8))?;
            answer(&mut live, id, vec![offered(), own(9)])?;
            press(&mut live, "Review cancel move-out")?;
            live.reads(UNAVAILABLE, window)?;
        }
        Ok(())
    })
}

#[test]
fn an_offered_house_is_accepted_and_given_back_after_the_confirmation() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = listed(size)?;
            typed(&mut live, 2, "1")?;
            // The house of another player cannot be left.
            press(&mut live, "Review move-out")?;
            live.reads(UNAVAILABLE, window)?;
            press(&mut live, "Review accept transfer")?;
            live.reads(
                "Accept Demon Tower from Elara Vale on 2027-01-17 08:00:00 UTC for 5000 gold plus \
                 100000 gold rent (105000 gold total)?",
                window,
            )?;
            press(&mut live, "Confirm reviewed action")?;
            let id = sent(&mut live, &action(5, OFFERED, 4))?;
            let accepted = HouseSaleRow {
                revision: 5,
                transfer_state: 2,
                allowed: 64,
                move_out_state: 1,
                ..offered()
            };
            answer(&mut live, id, vec![accepted, own(7)])?;
            live.reads("Transfer accepted; price and rent are reserved.", window)?;
            press(&mut live, "Review reject transfer")?;
            live.reads(
                "Reject the transfer of Demon Tower on 2027-01-17 08:00:00 UTC? Any reserved \
                 105000 gold will be refunded.",
                window,
            )?;
            press(&mut live, "Confirm reviewed action")?;
            let id = sent(&mut live, &action(6, OFFERED, 5))?;
            answer(&mut live, id, vec![own(7)])?;
            live.reads("1. Fibula Village 3", window)?;
        }
        Ok(())
    })
}
