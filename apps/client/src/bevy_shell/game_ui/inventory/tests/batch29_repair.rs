//! Worn boots repaired by Aldo, from the item's menu to the shown price, over a real session.
use super::batch12_contents::{cell, choice, shown, window};
use crate::bevy_shell::{
    click_harness::{Client, SIZES, TestResult, player_keys::button_captioned, scenario},
    game_ui::{
        live_client_tests::{Live, Server, batch17_script::fault, texts},
        parts::Cell,
    },
};
use bevy::prelude::{App, Entity};
use oteryn_client_runtime::{
    container_tree::ContainerViews,
    timed_item::{
        COMMAND_TYPE_TIMED_ITEM_INTENT, TimedAction, TimedDisposition, TimedItemIntent,
        TimedItemResult, encode_timed_item_intent,
    },
};
use oteryn_session::{
    ActorPosition, EntityDetail, EntityDisplayName, EntityKind, EntityRef, ItemEntry,
    StepDirection, WorldSpatialEntity,
    test_support::wire::{
        CommandStatus, DomainSnapshot,
        container_tree::{self, STATE_DOMAIN_CONTAINER_VIEWS},
        entity_names::CAPABILITY_WORLD_SPATIAL_ENTITIES_V2,
        item_view,
        npc_service::{self, NpcConversation, NpcConversationState, NpcTradeWindow},
        timed_item::{
            CAPABILITY_TIMED_ITEM_REFUSAL_REVISION_V1, CAPABILITY_TIMED_ITEM_V1,
            encode_timed_item_result_with_refusal_revision,
        },
        world_spatial, world_spatial_entities as spatial,
    },
};

/// NPC service, item views, entities, worn items, container windows and timed items.
const CAPABILITIES: [u32; 8] = [
    npc_service::CAPABILITY_NPC_SERVICE_V1,
    4,
    6,
    12,
    14,
    CAPABILITY_TIMED_ITEM_V1,
    CAPABILITY_WORLD_SPATIAL_ENTITIES_V2,
    CAPABILITY_TIMED_ITEM_REFUSAL_REVISION_V1,
];
const BACKPACK: u64 = 100;
const RING: u64 = 11;
const BOOTS: u64 = 12;
/// The worn soft boots as the server names them: by their place in the catalogue.
fn worn_boots() -> TestResult<u32> {
    Ok(
        crate::play::PlayLink::key_definition("oteryn:item.tibia.i6530")
            .ok_or("worn soft boots")?,
    )
}
const ALDO: EntityRef = EntityRef {
    identity: [9, 9, 9, 9, 9, 9, 0x70, 9, 0x80, 9, 9, 9, 9, 9, 9, 9],
    generation: 17,
};

fn item(handle: u64, definition: u32) -> TestResult<ItemEntry> {
    Ok(ItemEntry {
        appearance_id: 0,
        handle: handle.try_into()?,
        item_definition_ref: definition.try_into()?,
        count: 1.try_into()?,
        sub_type: 0,
    })
}

/// The game with an open backpack that holds a ring and the worn boots after it.
fn join(size: [u32; 2]) -> TestResult<Live> {
    let entries = vec![item(RING, 42)?, item(BOOTS, worn_boots()?)?];
    let views = container_tree::encode_container_views(&ContainerViews {
        views: vec![window(4, BACKPACK, entries.clone())?],
    })
    .map_err(fault)?;
    let inventory = item_view::encode_character_inventory_with_equip_drop(
        &item_view::CharacterInventory {
            main_backpack: Some(item(BACKPACK, 1)?),
            entries,
            equipment: Vec::new(),
        },
        true,
    )
    .map_err(fault)?;
    let corpse =
        item_view::encode_open_container(&item_view::OpenContainer::default()).map_err(fault)?;
    let conversation =
        npc_service::encode_npc_conversation(&NpcConversation::default()).map_err(fault)?;
    let trade = npc_service::encode_npc_trade_window(&NpcTradeWindow::default()).map_err(fault)?;
    let domains = [
        (npc_service::STATE_DOMAIN_NPC_CONVERSATION, &conversation),
        (npc_service::STATE_DOMAIN_NPC_TRADE_WINDOW, &trade),
        (item_view::STATE_DOMAIN_CHARACTER_INVENTORY, &inventory),
        (item_view::STATE_DOMAIN_OPEN_CONTAINER, &corpse),
        (STATE_DOMAIN_CONTAINER_VIEWS, &views),
    ]
    .map(|(domain_id, payload)| DomainSnapshot {
        domain_id,
        revision: 0,
        snapshot_type: 1,
        payload,
    });
    let (play, server) = Server::admit(&CAPABILITIES, &domains)?;
    let client = Client::new(size, |owner, _| {
        owner.play = Some(play);
        // The battle list would share the height of the sidebar with the backpack.
        owner
            .settings
            .preferences
            .visible_panels
            .retain(|panel| panel != "battle");
        // The time on items asks the server by itself and would take command numbers.
        owner.settings.preferences.expiry_inventory = false;
        owner.settings.preferences.expiry_containers = false;
        Ok(())
    })?;
    Ok(Live { client, server })
}

/// Aldo comes into view and answers the player's greeting.
fn talk_to_aldo(live: &mut Live) -> TestResult {
    let position = ActorPosition {
        x: 100,
        y: 100,
        floor: 7,
    };
    let aldo = WorldSpatialEntity {
        motion: None,
        entity: ALDO,
        kind: EntityKind::Npc,
        display_name: Some(EntityDisplayName::new("Aldo").map_err(fault)?),
        position: ActorPosition { y: 101, ..position },
        detail: EntityDetail::Actor {
            direction: StepDirection::South,
            appearance_ref: 1,
            health_percent: 100,
        },
    };
    let enter = spatial::encode_world_spatial_entities_delta_with_fields(
        &spatial::WorldSpatialEntitiesDelta {
            content_generation: [17; 32],
            actor_position: position,
            enter: vec![aldo],
            update: Vec::new(),
            leave: Vec::new(),
        },
        spatial::EntityFields {
            display_names: true,
            ..spatial::EntityFields::selected(&[])
        },
        &spatial::EntityLights::new(),
    )
    .map_err(fault)?;
    live.server.push(
        world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
        1,
        spatial::DELTA_TYPE_WORLD_SPATIAL_ENTITIES_V2,
        &enter,
    )?;
    let hello = npc_service::encode_npc_conversation(&NpcConversation {
        open: Some((ALDO, NpcConversationState::Open)),
        lines: vec!["Hello, how may I help you?".into()],
    })
    .map_err(fault)?;
    live.server.push(
        npc_service::STATE_DOMAIN_NPC_CONVERSATION,
        0,
        npc_service::DELTA_TYPE_NPC_CONVERSATION_V1,
        &hello,
    )
}

fn press(live: &mut Live, caption: &str) -> TestResult {
    live.client
        .option_press(caption, |app| button_captioned(app, caption))
}

/// The next command is this one for the boots; returns its number.
fn heard(live: &mut Live, action: TimedAction, expected_revision: u64) -> TestResult<u64> {
    let (id, payload) = live.request(COMMAND_TYPE_TIMED_ITEM_INTENT)?;
    let expected = TimedItemIntent {
        action,
        target: BOOTS.try_into()?,
        expected_revision,
        npc: (action == TimedAction::Repair).then_some(ALDO),
    };
    assert_eq!(
        payload,
        encode_timed_item_intent(expected).map_err(fault)?,
        "{expected:?}"
    );
    Ok(id)
}

/// `timed_item.rs` of `dispatch-items` refuses with the revision it found.
fn refuse(live: &mut Live, id: u64, disposition: TimedDisposition, revision: u64) -> TestResult {
    let refused = encode_timed_item_result_with_refusal_revision(TimedItemResult {
        revision,
        ..TimedItemResult::refused(disposition)
    })
    .map_err(fault)?;
    live.reply(id, CommandStatus::Rejected, &refused)
}

#[test]
fn the_worn_boots_are_repaired_for_the_shown_price_and_an_old_revision_is_sent_once() -> TestResult
{
    scenario(|| {
        for size in SIZES {
            let mut live = join(size)?;
            live.client
                .wait("the boots", |app| shown(app, 4) == [RING, BOOTS])?;
            let boots = |app: &mut App| cell(app, BOOTS);
            live.client.scroll_sidebar_to("the boots", boots)?;
            live.client.player_right_click("the boots", boots)?;
            press(&mut live, "Timed item ...")?;
            // Worn boots have no time left, so the server has nothing to tell about them.
            let id = heard(&mut live, TimedAction::Inspect, 0)?;
            refuse(&mut live, id, TimedDisposition::Rejected, 0)?;
            live.client
                .option_reads("The server refused the timed item request")?;
            // The backpack behind the form has a Close as well.
            live.client
                .option_press("the form's Close", |app| choice(app, "Close"))?;

            talk_to_aldo(&mut live)?;
            press(&mut live, "Repair…")?;
            live.client
                .option_reads("Repair worn soft boots with Aldo for 10,000 gold.")?;
            press(&mut live, "Repair")?;
            // The client repeats the repair once with the revision the server names, and a
            // second stale answer goes to the player.
            let id = heard(&mut live, TimedAction::Repair, 0)?;
            refuse(&mut live, id, TimedDisposition::Stale, 4)?;
            let id = heard(&mut live, TimedAction::Repair, 4)?;
            refuse(&mut live, id, TimedDisposition::Stale, 5)?;
            live.client
                .option_reads("The item revision is stale; inspect the item again")?;

            press(&mut live, "Repair")?;
            let id = heard(&mut live, TimedAction::Repair, 5)?;
            refuse(&mut live, id, TimedDisposition::InsufficientFunds, 0)?;
            live.client.option_reads("Insufficient funds for repair")?;

            press(&mut live, "Repair")?;
            let id = heard(&mut live, TimedAction::Repair, 5)?;
            let repaired = encode_timed_item_result_with_refusal_revision(TimedItemResult {
                disposition: TimedDisposition::Ok,
                revision: 6,
                charges: None,
                remaining_ms: Some(14_400_000),
                retired: false,
                fee_gold: 10_000,
            })
            .map_err(fault)?;
            live.reply(id, CommandStatus::Accepted, &repaired)?;
            live.client.option_reads("Repair fee: 10000 gold")?;
            live.client.option_reads("Timed item updated")?;
        }
        Ok(())
    })
}

/// The window opened by itself lists the carried items; the server's answer gives the revision
/// that the use of the picked one names.
#[test]
fn an_item_picked_from_the_list_is_inspected_and_then_used() -> TestResult {
    let worn = worn_boots()?;
    let row = move |app: &mut App| {
        let world = app.world_mut();
        let cells: Vec<Entity> = world
            .query::<(Entity, &Cell)>()
            .iter(world)
            .map(|(entity, _)| entity)
            .collect();
        let name = format!("Item {worn}");
        cells
            .into_iter()
            .find(|cell| texts(world, *cell).contains(&name))
    };
    scenario(move || {
        for size in SIZES {
            let mut live = join(size)?;
            live.client
                .wait("the boots", |app| shown(app, 4) == [RING, BOOTS])?;
            let play = Live::play(&live.client.app).ok_or("play")?;
            play.link.timed_item_open();
            live.client.option_press("the boots in the list", row)?;
            press(&mut live, "Inspect")?;
            let id = heard(&mut live, TimedAction::Inspect, 0)?;
            let facts = encode_timed_item_result_with_refusal_revision(TimedItemResult {
                disposition: TimedDisposition::Ok,
                revision: 5,
                charges: Some(8),
                remaining_ms: Some(90_000),
                retired: false,
                fee_gold: 0,
            })
            .map_err(fault)?;
            live.reply(id, CommandStatus::Accepted, &facts)?;
            live.client.option_reads("Charges: 8")?;
            live.client.option_reads("Time left: 1min 30s")?;
            press(&mut live, "Use")?;
            heard(&mut live, TimedAction::Use, 5)?;
        }
        Ok(())
    })
}
