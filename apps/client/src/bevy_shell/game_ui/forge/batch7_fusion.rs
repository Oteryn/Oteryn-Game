//! A fusion of two items with a core, on a real session.
use super::*;
use crate::bevy_shell::{
    click_harness::{Client, SIZES, TestResult, scenario},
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

pub(super) const CAPABILITIES: [u32; 2] = [CAPABILITY_REFUSAL_DETAIL_V1, CAPABILITY_ITEM_FORGE_V1];
/// `game_forge.lua`: `chanceBase` 50 and `chanceImproved` 15 with a core.
const CHANCE_WITH_CORE: u8 = 50 + 15;
/// Three equal items: the click takes the first one and consumes the second.
pub(super) const RECEIVER: u64 = 11;
pub(super) const SOURCE: u64 = 12;
pub(super) const OTHER: u64 = 13;

pub(super) fn control(kind: Kind) -> impl Fn(&mut App) -> Option<Entity> {
    move |app| {
        let world = app.world_mut();
        world
            .query::<(Entity, &Control)>()
            .iter(world)
            .find_map(|(entity, control)| (control.0 == kind).then_some(entity))
    }
}

pub(super) fn window(app: &mut App) -> Option<Entity> {
    let window = app.world().get_resource::<State>()?.window.as_ref()?;
    Some(window.root)
}
/// The drawn cell of an item in a list.
pub(super) fn cell(role: pair::Role, index: usize) -> impl Fn(&mut App) -> Option<Entity> {
    move |app| {
        let world = app.world_mut();
        let list = world
            .query::<(Entity, &pair::Grid)>()
            .iter(world)
            .find_map(|(entity, grid)| (grid.role == role).then_some(entity))?;
        world
            .query::<(Entity, &parts::Cell)>()
            .iter(world)
            .find(|(_, cell)| cell.list() == list && cell.index() == Some(index))
            .map(|(entity, _)| entity)
    }
}
/// The time each frame takes for the client.
pub(super) fn frame_time(client: &mut Client, milliseconds: u64) {
    let time = Duration::from_millis(milliseconds);
    client
        .app
        .insert_resource(TimeUpdateStrategy::ManualDuration(time));
}

/// Equal items of class 1, which ends at tier 1.
pub(super) fn sword(handle: u64, tier: u8) -> Result<wire::Item, Error> {
    Ok(wire::Item {
        definition_ref: 7,
        name: "Sword".into(),
        maximum_tier: 1,
        ..item(handle, tier)?
    })
}

pub(super) fn resources(gold: u64, dust: u32, cores: u64) -> wire::Resources {
    wire::Resources {
        carried_gold: gold,
        dust,
        dust_limit: 100,
        cores,
        ..Default::default()
    }
}

pub(super) fn preview(live: &mut Live) -> TestResult<(u64, wire::Request)> {
    let (id, payload) = live.request(COMMAND_TYPE_FORGE_PREVIEW)?;
    let request = wire::Request::decode(&payload).ok_or("the preview request")?;
    Ok((id, request))
}

/// Answers a read as `project` of `dispatch-items` (`gameplay_transport/forge_preview.rs`).
pub(super) fn answer(live: &mut Live, id: u64, nonce: u64, payload: wire::Payload) -> TestResult {
    let reply = wire::Reply { nonce, payload };
    let reply = reply.encode().ok_or("the preview reply")?;
    live.reply(id, CommandStatus::Accepted, &reply)
}

/// The next command, which reads the items again.
pub(super) fn browse(
    live: &mut Live,
    items: Vec<wire::Item>,
    resources: wire::Resources,
) -> TestResult {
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

/// The window opened with its keys, with three equal items and enough for a fusion.
pub(super) fn opened(size: [u32; 2]) -> TestResult<Live> {
    let mut live = Live::new(size, &CAPABILITIES, &[])?;
    live.client.wait("the Forge of the session", |app| {
        Live::play(app).is_some_and(|play| play.link.item_forge_panel().preview.selected)
    })?;
    live.client.press_own_key("0152-item-forge-open")?;
    let swords = vec![sword(RECEIVER, 0)?, sword(SOURCE, 0)?, sword(OTHER, 0)?];
    browse(&mut live, swords, resources(30_000, 100, 2))?;
    live.reads("30,000", window)?;
    Ok(live)
}

/// The client asks by itself for the price of the chosen pair.
pub(super) fn priced(live: &mut Live, boost: bool, protect: bool) -> TestResult {
    let (id, request) = preview(live)?;
    let (first, second) = (sword(RECEIVER, 0)?, sword(SOURCE, 0)?);
    let chosen = wire::Selection::Pair {
        operation: Operation::Fusion,
        first: first.handle,
        second: second.handle,
        boost,
        protect,
    };
    assert_eq!(request.selection, chosen);
    let quote = wire::Quote {
        selection: chosen,
        first,
        second,
        resources: resources(30_000, 100, 2),
        cost: wire::Cost {
            gold: 25_000,
            dust: 100,
            cores: u8::from(boost) + u8::from(protect),
        },
        target_tier: 1,
        success_percent: if boost { CHANCE_WITH_CORE } else { 50 },
        protection_percent: if protect { 50 } else { 0 },
    };
    answer(live, id, request.nonce, wire::Payload::Quote(quote))
}

/// Chooses the item and the core, forges, and returns the number of the paid request.
pub(super) fn fuse(live: &mut Live) -> TestResult<u64> {
    live.client.click("the item", cell(pair::Role::Fuse, 0))?;
    priced(live, false, false)?;
    live.reads("25,000", window)?;
    live.reads("50%", window)?;
    live.client.click("the core", control(Kind::Boost))?;
    priced(live, true, false)?;
    live.reads("65%", window)?;
    live.client
        .click("the button of the fusion", control(Kind::Submit))?;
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
            let mut live = opened(size)?;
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
            let left = vec![sword(RECEIVER, 1)?, sword(OTHER, 0)?];
            browse(&mut live, left, resources(5_000, 0, 1))?;
            // The arrows run before the outcome is told.
            assert!(!live.says("successful."));
            frame_time(&mut live.client, 250);
            live.reads("Fusion Result", window)?;
            live.reads("Your fusion attempt was", window)?;
            live.reads("successful.", window)?;
            live.client
                .click("the Close button", control(Kind::ResultNext))?;
            live.client.wait("the forge again", |app| {
                control(Kind::ResultNext)(app).is_none()
            })?;
            live.reads("5,000", window)?;
            // Both places are empty again, and the lone item cannot be fused.
            let panel = live.client.link()?.item_forge_panel();
            assert_eq!((panel.first_item, panel.second_item), (0, 0));
            assert!(cell(pair::Role::Fuse, 0)(&mut live.client.app).is_none());
        }
        Ok(())
    })
}

#[test]
fn a_refused_fusion_says_why_and_is_not_sent_again() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = opened(size)?;
            let id = fuse(&mut live)?;
            // `refusal_detail` of `dispatch-items` (`gameplay_transport/item_forge.rs`): the
            // player walked away from the Forge.
            let refused = RefusalReason::NotAtForge.encode();
            live.reply(id, CommandStatus::Rejected, &refused)?;
            live.reads("Move closer to the Forge.", window)?;
            // The next commands read the items and the price again; nothing is paid twice.
            let swords = vec![sword(RECEIVER, 0)?, sword(SOURCE, 0)?, sword(OTHER, 0)?];
            browse(&mut live, swords, resources(30_000, 100, 2))?;
            priced(&mut live, true, false)?;
            live.reads("Move closer to the Forge.", window)?;
        }
        Ok(())
    })
}
