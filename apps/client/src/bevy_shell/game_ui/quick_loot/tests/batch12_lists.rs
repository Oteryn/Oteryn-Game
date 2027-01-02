//! The skip list and the container of a category, set by clicks over a real session.
use super::*;
use crate::bevy_shell::{
    click_harness::{
        Client, SIZES, TestResult, options_page::named, player_keys::button_captioned, scenario,
    },
    game_ui::live_client_tests::{Live, Server},
    ui::toolbar::grid::ControlButton,
};
use crate::play::PlayLink;
use oteryn_client_runtime::container_tree::{ContainerView, ContainerViews};
use oteryn_session::{
    ItemEntry,
    quick_loot::{
        COMMAND_TYPE_QUICK_LOOT, COMMAND_TYPE_QUICK_LOOT_DESTINATIONS, QuickLootDestination,
        QuickLootDestinations, QuickLootFilterMode, QuickLootRequest,
        encode_quick_loot_destinations, encode_quick_loot_request, encode_quick_loot_view_request,
    },
    test_support::wire::{
        DomainSnapshot,
        container_tree::{self, STATE_DOMAIN_CONTAINER_VIEWS},
        item_view,
    },
};

const BACKPACK: u64 = 100;
const BAG: u64 = 200;

fn item(handle: u64, definition: u32) -> TestResult<ItemEntry> {
    Ok(ItemEntry {
        appearance_id: 0,
        handle: handle.try_into()?,
        item_definition_ref: definition.try_into()?,
        count: 1_u32.try_into()?,
        sub_type: 0,
    })
}

/// The client in the game with an open backpack that holds two items and an open bag.
fn join(size: [u32; 2]) -> TestResult<Live> {
    let backpack = vec![item(11, 2001)?, item(12, 2002)?, item(BAG, 2003)?];
    let inventory = item_view::encode_character_inventory_with_equip_drop(
        &item_view::CharacterInventory {
            main_backpack: Some(item(BACKPACK, 2000)?),
            entries: backpack.clone(),
            equipment: Vec::new(),
        },
        true,
    )
    .map_err(|error| format!("{error:?}"))?;
    let corpse = item_view::encode_open_container(&item_view::OpenContainer::default())
        .map_err(|error| format!("{error:?}"))?;
    let view = |view_id, handle: u64, entries| -> TestResult<ContainerView> {
        Ok(ContainerView {
            view_id,
            container_handle: handle.try_into()?,
            parent_handle: None,
            capacity: 20,
            entries,
            browse: None,
        })
    };
    let views = container_tree::encode_container_views(&ContainerViews {
        views: vec![view(4, BACKPACK, backpack)?, view(5, BAG, Vec::new())?],
    })
    .map_err(|error| format!("{error:?}"))?;
    let domains = [
        (item_view::STATE_DOMAIN_CHARACTER_INVENTORY, &inventory),
        (item_view::STATE_DOMAIN_OPEN_CONTAINER, &corpse),
        (STATE_DOMAIN_CONTAINER_VIEWS, &views),
    ]
    .map(|(domain_id, payload)| DomainSnapshot {
        domain_id,
        revision: 1,
        snapshot_type: 1,
        payload,
    });
    // Item views, moves, worn items, container windows, quick loot and its saved containers.
    let (play, server) = Server::admit(&[4, 6, 12, 14, 98, 607], &domains)?;
    let client = Client::new(size, |owner, _| {
        owner.play = Some(play);
        owner.settings.preferences.toolbar_order = Some(vec!["shell.loot".into()]);
        Ok(())
    })?;
    Ok(Live { client, server })
}

fn request(action: QuickLootAction) -> QuickLootRequest {
    QuickLootRequest {
        action,
        corpse: None,
        category: None,
        recipient: None,
        recipient_id: None,
        fallback_to_main: false,
        filter_mode: None,
        filter_definition_ref: None,
    }
}

fn waits_for_the_server(live: &mut Live) -> TestResult {
    live.client.wait("the request", |app| {
        Live::play(app).is_some_and(|play| play.link.quick_loot_panel().pending.is_some())
    })
}

/// The client asks for the saved containers and gets gold with this one and all else in the
/// main backpack.
fn review(live: &mut Live, id: u64, gold: Recipient) -> TestResult {
    waits_for_the_server(live)?;
    let asked = encode_quick_loot_request(&request(QuickLootAction::ReviewDestinations))
        .map_err(|error| format!("{error:?}"))?;
    live.server
        .command(id, COMMAND_TYPE_QUICK_LOOT_DESTINATIONS, &asked)?;
    let saved = encode_quick_loot_destinations(&QuickLootDestinations {
        loot: vec![
            QuickLootDestination {
                category: None,
                recipient: Recipient::MainContainer,
                recipient_id: None,
            },
            QuickLootDestination {
                category: Some(Category::Gold),
                recipient: gold,
                recipient_id: (gold == Recipient::Container).then_some([7; 16]),
            },
        ],
        obtain: Vec::new(),
        fallback_to_main: true,
    })
    .map_err(|error| format!("{error:?}"))?;
    live.server.accept(id, &saved)?;
    live.client.wait("the saved containers", |app| {
        Live::play(app).is_some_and(|play| {
            let panel = play.link.quick_loot_panel();
            panel.pending.is_none() && panel.saved_destinations.is_some()
        })
    })
}

fn children(app: &App, entity: Entity) -> Vec<Entity> {
    app.world()
        .get::<Children>(entity)
        .map(|children| children.iter().collect())
        .unwrap_or_default()
}

fn reads(app: &App, entity: Entity) -> Option<&str> {
    app.world().get::<Text>(entity).map(|text| text.0.as_str())
}

/// The two cells of the line with this caption, for looted and for obtained items.
fn cells(app: &mut App, caption: &str) -> Option<[Entity; 2]> {
    let world = app.world_mut();
    let captions: Vec<Entity> = world
        .query::<(Entity, &Text)>()
        .iter(world)
        .filter_map(|(entity, text)| (text.0 == caption).then_some(entity))
        .collect();
    captions.into_iter().find_map(|text| {
        let name = app.world().get::<ChildOf>(text)?.parent();
        let line = app.world().get::<ChildOf>(name)?.parent();
        let &[first, loot, obtain] = children(app, line).as_slice() else {
            return None;
        };
        (first == name).then_some([loot, obtain])
    })
}

/// What the two cells of this line say.
fn line(app: &mut App, caption: &str) -> Option<[String; 2]> {
    let [loot, obtain] = cells(app, caption)?;
    let said = |cell| {
        let text = *children(app, cell).first()?;
        reads(app, text).map(str::to_owned)
    };
    Some([said(loot)?, said(obtain)?])
}

/// The button that sets the container for looted gold.
fn set_gold(app: &mut App) -> Option<Entity> {
    let [loot, _] = cells(app, "Gold")?;
    let buttons = *children(app, loot).get(1)?;
    children(app, buttons).into_iter().find(|button| {
        children(app, *button)
            .into_iter()
            .any(|caption| reads(app, caption) == Some("Set"))
    })
}

fn shows(app: &mut App, caption: &str) -> bool {
    let world = app.world_mut();
    world
        .query::<(&Text, &InheritedVisibility)>()
        .iter(world)
        .any(|(text, visible)| visible.get() && text.0 == caption)
}

/// Clicks an item of the open windows while the loot window waits hidden behind the crosshair.
fn point_at(live: &mut Live, handle: u64) -> TestResult {
    use crate::bevy_shell::game_ui::{LootPick, inventory::slot_showing};
    let handle = handle.try_into()?;
    live.client.wait("the crosshair", |app| {
        let picking = app
            .world()
            .get_resource::<LootPick>()
            .is_some_and(LootPick::active);
        picking && !shows(app, "Distribute items")
    })?;
    let point = slot_showing(&mut live.client.app, handle)
        .and_then(|slot| {
            live.client
                .app
                .world()
                .get::<bevy::ui::UiGlobalTransform>(slot)
        })
        .ok_or("the slot of the item")?
        .translation;
    live.client.player_click_at(point)
}

fn says(app: &mut App, caption: &str, expected: [&str; 2]) -> bool {
    line(app, caption).is_some_and(|said| said == expected)
}

/// What the window lists after each reply is what the server was asked to save.
#[test]
fn the_skip_list_and_the_gold_container_are_set_by_clicks() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = join(size)?;
            live.client.click("Loot Containers", |app| {
                let world = app.world_mut();
                world
                    .query::<(Entity, &ControlButton)>()
                    .iter(world)
                    .find_map(|(entity, button)| {
                        matches!(button, ControlButton::Grid(control)
                            if control.id() == "shell.loot")
                        .then_some(entity)
                    })
            })?;
            review(&mut live, 1, Recipient::MainContainer)?;

            let skipped = item_facts::label(&item_facts::Names::default(), 2002);
            live.client.option_click("quick_loot.add.skip")?;
            live.client.option_click("quick_loot.pick.12")?;
            waits_for_the_server(&mut live)?;
            let skip = encode_quick_loot_request(&QuickLootRequest {
                filter_mode: Some(QuickLootFilterMode::Skip),
                filter_definition_ref: Some(2002),
                ..request(QuickLootAction::FilterAdd)
            })
            .map_err(|error| format!("{error:?}"))?;
            live.server.command(2, COMMAND_TYPE_QUICK_LOOT, &skip)?;
            let saved = encode_quick_loot_result(&QuickLootResult {
                items: Vec::new(),
                committed_corpse_count: None,
            })
            .map_err(|error| format!("{error:?}"))?;
            live.server.accept(2, &saved)?;
            live.client.wait("the skipped item", |app| {
                button_captioned(app, &skipped).is_some()
            })?;
            for words in [
                "Skipped loot: 1",
                "Everything is looted except the items on this list.",
                "Accepted loot: 0",
                "Only the items on this list are looted.",
            ] {
                live.shows(words)?;
            }
            let row = named(&mut live.client.app, "quick_loot.remove.skip.2002").ok_or("row")?;
            assert_eq!(
                item_facts::pictures_in(&live.client.app, row),
                PlayLink::definition_appearance(2002)
                    .into_iter()
                    .collect::<Vec<_>>(),
                "the row shows the picture of the item"
            );
            // The list is searched by the name as well.
            for (typed, display) in [
                ("no such item", Display::None),
                (skipped.as_str(), Display::Flex),
            ] {
                live.client.option_type(
                    "the search",
                    |app| named(app, "quick_loot.search"),
                    typed,
                )?;
                live.client.wait("the searched list", |app| {
                    named(app, "quick_loot.remove.skip.2002")
                        .and_then(|row| app.world().get::<Node>(row))
                        .is_some_and(|node| node.display == display)
                })?;
            }
            for other in [
                "quick_loot.remove.skip.2001",
                "quick_loot.remove.accept.2002",
            ] {
                if named(&mut live.client.app, other).is_some() {
                    return Err(format!("{other} is listed").into());
                }
            }

            live.client.wait("gold in the backpack", |app| {
                says(app, "Gold", ["Main", "—"])
            })?;
            live.client.option_press("Set for gold", set_gold)?;
            // What is no container is refused, and the window comes back to say so.
            point_at(&mut live, 11)?;
            live.client.wait("the refusal", |app| {
                shows(
                    app,
                    "You can only select containers you carry in your inventory.",
                )
            })?;
            assert!(
                Live::play(&live.client.app).is_some_and(|play| play
                    .link
                    .quick_loot_panel()
                    .pending
                    .is_none())
            );
            live.client.option_press("Set for gold", set_gold)?;
            point_at(&mut live, BAG)?;
            waits_for_the_server(&mut live)?;
            // The fallback stays as it is saved.
            let assign = encode_quick_loot_view_request(
                &QuickLootRequest {
                    category: Some(Category::Gold),
                    recipient: Some(Recipient::Container),
                    fallback_to_main: true,
                    ..request(QuickLootAction::AssignLoot)
                },
                BAG.try_into()?,
            )
            .map_err(|error| format!("{error:?}"))?;
            live.server
                .command(3, COMMAND_TYPE_QUICK_LOOT_DESTINATIONS, &assign)?;
            live.server.accept(3, &[])?;
            // The client reads the saved containers again instead of guessing them.
            live.client.wait("the answer", |app| {
                Live::play(app)
                    .is_some_and(|play| play.link.quick_loot_panel().saved_destinations.is_none())
            })?;
            review(&mut live, 4, Recipient::Container)?;
            live.client.wait("gold in the bag", |app| {
                says(app, "Gold", ["Bag", "—"]) && says(app, "Default", ["Main", "—"])
            })?;
        }
        Ok(())
    })
}
