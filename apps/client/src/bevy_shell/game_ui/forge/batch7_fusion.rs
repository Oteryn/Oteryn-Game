//! A fusion of two items with a core, on a real session.
use super::*;
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, scenario},
    game_ui::live_client_tests::Live,
};
use oteryn_client_runtime::{
    CommandStatus,
    cui3::item_forge::{COMMAND_TYPE_ITEM_FORGE, RefusalReason},
};
use oteryn_protocol_oteryn::{
    item_forge::CAPABILITY_ITEM_FORGE_V1, refusal_detail::CAPABILITY_REFUSAL_DETAIL_V1,
};
use wire::COMMAND_TYPE_FORGE_PREVIEW;

const CAPABILITIES: [u32; 2] = [CAPABILITY_REFUSAL_DETAIL_V1, CAPABILITY_ITEM_FORGE_V1];
/// `game_forge.lua`: `chanceBase` 50 and `chanceImproved` 15 with a core.
const CHANCE_WITH_CORE: u8 = 50 + 15;
/// The items the player chooses out of three equal ones.
const RECEIVER: u64 = 13;
const SOURCE: u64 = 11;
const OTHER: u64 = 12;

fn control(kind: Kind) -> impl Fn(&mut App) -> Option<Entity> {
    move |app| {
        let world = app.world_mut();
        world
            .query::<(Entity, &Control)>()
            .iter(world)
            .find_map(|(entity, control)| (control.kind == kind).then_some(entity))
    }
}

fn window(app: &mut App) -> Option<Entity> {
    let widgets = app.world().get_resource::<State>()?.widgets.as_ref()?;
    Some(widgets.panel)
}

/// Equal items of class 1, which ends at tier 1.
fn sword(handle: u64, tier: u8) -> Result<wire::Item, Error> {
    Ok(wire::Item {
        definition_ref: 7,
        name: "Sword".into(),
        maximum_tier: 1,
        ..item(handle, tier)?
    })
}

fn resources(gold: u64, dust: u32, cores: u64) -> wire::Resources {
    wire::Resources {
        carried_gold: gold,
        dust,
        dust_limit: 100,
        cores,
        ..Default::default()
    }
}

fn preview(live: &mut Live) -> TestResult<(u64, wire::Request)> {
    let (id, payload) = live.request(COMMAND_TYPE_FORGE_PREVIEW)?;
    let request = wire::Request::decode(&payload).ok_or("the preview request")?;
    Ok((id, request))
}

/// Answers a read as `project` of `dispatch-items` (`gameplay_transport/forge_preview.rs`).
fn answer(live: &mut Live, id: u64, nonce: u64, payload: wire::Payload) -> TestResult {
    let reply = wire::Reply { nonce, payload };
    let reply = reply.encode().ok_or("the preview reply")?;
    live.reply(id, CommandStatus::Accepted, &reply)
}

/// The next command, which reads the items again.
fn browse(live: &mut Live, items: Vec<wire::Item>, resources: wire::Resources) -> TestResult {
    let (id, request) = preview(live)?;
    assert_eq!(request.selection, wire::Selection::BrowseSlots { after: 0 });
    let page = wire::Page {
        after: 0,
        next: None,
        items,
        resources,
    };
    let groups = page
        .items
        .iter()
        .map(|item| if item.container { 0 } else { 5 })
        .collect();
    answer(
        live,
        id,
        request.nonce,
        wire::Payload::SlotPage(page, groups),
    )
}

/// Chooses the receiver, the source and the core, asks for the quote, forges, and returns the
/// number of the paid request.
fn fuse(live: &mut Live) -> TestResult<u64> {
    live.client.wait("the Forge of the session", |app| {
        Live::play(app).is_some_and(|play| play.link.item_forge_panel().preview.selected)
    })?;
    live.client.press_chord("CTRL+SHIFT+F")?;
    let swords = vec![sword(SOURCE, 0)?, sword(OTHER, 0)?, sword(RECEIVER, 0)?];
    let before = resources(30_000, 100, 2);
    browse(live, swords, before)?;
    live.reads("Available: 30000 carried gold", window)?;
    live.client
        .click_scrolled("the receiver", control(Kind::First(RECEIVER)))?;
    live.reads("Receiver selected", window)?;
    live.client
        .click_scrolled("the source", control(Kind::Second(SOURCE)))?;
    live.reads("Source selected", window)?;
    live.client
        .click_scrolled("the core", control(Kind::Boost))?;
    live.reads("Boost: on", window)?;
    live.client
        .click_scrolled("the quote", control(Kind::Quote))?;
    let (id, request) = preview(live)?;
    let (first, second) = (sword(RECEIVER, 0)?, sword(SOURCE, 0)?);
    let chosen = wire::Selection::Pair {
        operation: Operation::Fusion,
        first: first.handle,
        second: second.handle,
        boost: true,
        protect: false,
    };
    assert_eq!(request.selection, chosen);
    let quote = wire::Quote {
        selection: chosen,
        first,
        second,
        resources: before,
        cost: wire::Cost {
            gold: 25_000,
            dust: 100,
            cores: 1,
        },
        target_tier: 1,
        success_percent: CHANCE_WITH_CORE,
        protection_percent: 0,
    };
    answer(live, id, request.nonce, wire::Payload::Quote(quote))?;
    live.reads("Cost: 25000 gold, 100 dust, 1 cores", window)?;
    live.reads("Target tier: 1; success: 65%", window)?;
    live.client
        .click_scrolled("the Forge button", control(Kind::Submit))?;
    let (id, payload) = live.request(COMMAND_TYPE_ITEM_FORGE)?;
    let paid = Request::decode(&payload).ok_or("the forge request")?;
    assert_eq!(
        (
            paid.operation,
            paid.first_item.map(std::num::NonZeroU64::get),
            paid.second_item.map(std::num::NonZeroU64::get),
            paid.boost,
            paid.protect,
        ),
        (Operation::Fusion, Some(RECEIVER), Some(SOURCE), true, false)
    );
    Ok(id)
}

/// `game_forge.lua`, `g_game.forgeRequest`: the request names the two chosen items and the core, and
/// leaves the client once.
#[test]
fn a_fusion_with_a_core_consumes_the_two_chosen_items() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = Live::new(size, &CAPABILITIES, &[])?;
            let id = fuse(&mut live)?;
            // The receipt of `durability/item_forge_live/actions.rs` after the commit.
            let receipt = serde_json::json!({
                "operation": "fusion", "succeeded": true, "applied": true,
                "reason": null, "bonus": 0,
                "result": {
                    "first_item": RECEIVER, "first_tier": 1,
                    "second_item": SOURCE, "second_tier": null,
                    "dust": 0, "dust_limit": 100, "gold_spent": 25_000, "cores_spent": 1,
                    "slivers_spent": 0, "slivers_created": 0, "cores_created": 0
                }
            });
            live.reply(id, CommandStatus::Accepted, receipt.to_string().as_bytes())?;
            // The next command reads the items again: the fusion itself was sent once.
            let left = vec![sword(OTHER, 0)?, sword(RECEIVER, 1)?];
            browse(&mut live, left, resources(5_000, 0, 1))?;
            live.reads("Available: 5000 carried gold", window)?;
            live.reads("Fuse item pair\nSucceeded", window)?;
            live.reads("Donor: consumed", window)?;
            live.reads("Actually spent: 25000 gold, 1 cores", window)?;
            live.reads("Sword — tier 1, item 7", window)?;
        }
        Ok(())
    })
}

#[test]
fn a_refused_fusion_says_why_and_is_not_sent_again() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = Live::new(size, &CAPABILITIES, &[])?;
            let id = fuse(&mut live)?;
            // `refusal_detail` of `dispatch-items` (`gameplay_transport/item_forge.rs`): the
            // player walked away from the Forge.
            let refused = RefusalReason::NotAtForge.encode();
            live.reply(id, CommandStatus::Rejected, &refused)?;
            live.reads("Move closer to the Forge.", window)?;
            live.client
                .click_scrolled("the Refresh button", control(Kind::Refresh))?;
            let (_, request) = preview(&mut live)?;
            assert_eq!(request.selection, wire::Selection::BrowseSlots { after: 0 });
        }
        Ok(())
    })
}
