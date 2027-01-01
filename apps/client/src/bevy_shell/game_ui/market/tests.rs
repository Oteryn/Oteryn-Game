use super::super::open::open_market as open;
use super::*;
use crate::{
    combat_input::PlayCommand,
    play::{Outbox, PlayView, play_channel},
};
use oteryn_client_runtime::{market::market_details as wire, raw_feature::FeatureCommand};
use oteryn_client_ui::market::details::Filter;
use oteryn_renderer::TileCoord;
use oteryn_session::{CommandStatus, GatedCommandResult};
type TestResult = Result<(), Box<dyn std::error::Error>>;
type CommandsReceiver = tokio::sync::mpsc::UnboundedReceiver<PlayCommand>;
fn result(reply: &wire::Reply) -> Result<GatedCommandResult, Box<dyn std::error::Error>> {
    Ok(GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status: CommandStatus::Accepted,
        payload: wire::encode_reply(reply).map_err(|e| format!("{e:?}"))?,
    })
}
fn feature(commands: &mut CommandsReceiver) -> Result<FeatureCommand, Box<dyn std::error::Error>> {
    match commands.try_recv()? {
        PlayCommand::Feature(command) => Ok(command),
        _ => Err("unexpected transaction command".into()),
    }
}
fn catalogue() -> wire::Reply {
    wire::Reply::Catalogue {
        items: vec![Ware {
            definition: 42,
            name: "Test blade".into(),
            categories: vec!["Swords".into()],
            vocations: None,
            level: Some(30),
            forge_class: None,
            depot_units: 4,
            appearance: None,
        }],
        categories: vec!["Swords".into()],
        page: 0,
        has_next: true,
    }
}
type Fixture = (App, CommandsReceiver, Outbox, Entity);
fn app() -> Result<Fixture, Box<dyn std::error::Error>> {
    app_with_catalogue(&catalogue())
}
fn app_with_catalogue(
    initial_catalogue: &wire::Reply,
) -> Result<Fixture, Box<dyn std::error::Error>> {
    let (link, mut commands, outbox) = play_channel();
    outbox.bevy_market_initialize(true);
    link.market_set_open(true);
    assert!(link.market_query(MarketQuery::Catalogue {
        filter: Filter::default(),
        page: 0
    }));
    let command = feature(&mut commands)?;
    outbox.bevy_market_reply(&command, &result(initial_catalogue)?);
    let mut host = HostOwner::new(None)?;
    host.play = Some(crate::bevy_shell::owner::ActivePlay {
        view: PlayView::new(TileCoord::new(100, 100), 7, &[])?,
        link,
    });
    let key = Key {
        generation: host.generation(),
        revision: 1,
    };
    let seen = host.play.as_ref().ok_or("play")?.link.market_panel();
    let mut state = State {
        key: Some(key),
        ..default()
    };
    state.collect(&seen);
    state.seen = Some(seen);
    let mut app = App::new();
    app.insert_non_send(host)
        .insert_resource(state)
        .add_systems(PostUpdate, actions::finish);
    let root = app
        .world_mut()
        .spawn((Overlay, GameModal, Node::default()))
        .id();
    Ok((app, commands, outbox, root))
}
fn button(app: &mut App, root: Entity, kind: Kind) -> Result<Entity, Box<dyn std::error::Error>> {
    let key = app.world().resource::<State>().key.ok_or("key")?;
    let entity = app
        .world_mut()
        .spawn((Action { key, kind }, Node::default()))
        .observe(activate)
        .id();
    app.world_mut().entity_mut(root).add_child(entity);
    Ok(entity)
}
fn sync(app: &mut App) -> TestResult {
    let panel = app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .market_panel();
    let mut state = app.world_mut().resource_mut::<State>();
    state.collect(&panel);
    state.seen = Some(panel);
    Ok(())
}
#[test]
fn closing_native_market_returns_to_open_stash() -> TestResult {
    let (mut app, mut commands, outbox, root) = app()?;
    outbox.bevy_stash_initialize(true);
    {
        let mut host = app.world_mut().non_send_mut::<HostOwner>();
        let play = host.play.as_ref().ok_or("play")?;
        play.link.market_set_open(false);
        play.link.open_stash();
        assert!(play.link.stash_panel().open);
        open(&mut host);
        let play = host.play.as_ref().ok_or("play")?;
        assert!(play.link.market_panel().open);
        assert!(!play.link.stash_panel().open);
    }
    assert!(outbox.stash_fixture_request(commands.try_recv()?).is_some());
    sync(&mut app)?;
    let close = button(&mut app, root, Kind::Close)?;
    app.world_mut().trigger(Activate { entity: close });
    let play = app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?;
    assert!(!play.link.market_panel().open);
    assert!(play.link.stash_panel().open);
    Ok(())
}
#[test]
fn native_catalogue_selection_queries_book_then_statistics_through_retained_owner() -> TestResult {
    let (mut app, mut commands, outbox, root) = app()?;
    let select = button(&mut app, root, Kind::Item(0))?;
    app.world_mut().trigger(Activate { entity: select });
    let book = feature(&mut commands)?;
    assert_eq!(
        wire::decode_query(&book.payload).map_err(|e| format!("{e:?}"))?,
        MarketQuery::Book {
            definition: 42,
            page: 0
        }
    );
    let stats = wire::Statistics {
        definition: 42,
        as_of_us: 2592000000000,
        ..default()
    };
    outbox.bevy_market_reply(
        &book,
        &result(&wire::Reply::Book {
            definition: 42,
            page: 0,
            rows: vec![],
            statistics: stats.clone(),
            has_next: false,
        })?,
    );
    sync(&mut app)?;
    assert_eq!(
        app.world()
            .resource::<State>()
            .selected
            .as_ref()
            .ok_or("selected named ware")?
            .name,
        "Test blade"
    );
    let statistics = button(&mut app, root, Kind::Statistics)?;
    app.world_mut().trigger(Activate { entity: statistics });
    let command = feature(&mut commands)?;
    assert_eq!(
        wire::decode_query(&command.payload).map_err(|e| format!("{e:?}"))?,
        MarketQuery::Statistics { definition: 42 }
    );
    outbox.bevy_market_reply(&command, &result(&wire::Reply::Statistics(stats))?);
    assert!(
        commands.try_recv().is_err(),
        "read-only UI must not create trade commands"
    );
    Ok(())
}
#[test]
fn native_market_rejects_stale_catalogue_generation_and_background_modal_events() -> TestResult {
    let (mut app, mut commands, outbox, root) = app()?;
    let select = button(&mut app, root, Kind::Item(0))?;
    let key = app.world().get::<Action>(select).ok_or("action")?.key;
    app.world_mut()
        .get_mut::<Action>(select)
        .ok_or("action")?
        .key
        .generation = key.generation + 1;
    app.world_mut().trigger(Activate { entity: select });
    assert!(commands.try_recv().is_err());
    app.world_mut()
        .get_mut::<Action>(select)
        .ok_or("action")?
        .key = key;
    let top = app
        .world_mut()
        .spawn((GameModal, GlobalZIndex(999), Node::default()))
        .id();
    app.world_mut().trigger(Activate { entity: select });
    assert!(commands.try_recv().is_err());
    app.world_mut().despawn(top);
    let link = &app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link;
    assert!(link.market_query(MarketQuery::Catalogue {
        filter: Filter {
            search: "other".into(),
            ..default()
        },
        page: 1
    }));
    let catalogue_query = feature(&mut commands)?;
    app.world_mut().trigger(Activate { entity: select });
    assert!(
        commands.try_recv().is_err(),
        "changed pending catalogue must reject cached row"
    );
    outbox.bevy_market_reply(
        &catalogue_query,
        &result(&wire::Reply::Catalogue {
            items: vec![],
            categories: vec!["Swords".into()],
            page: 1,
            has_next: false,
        })?,
    );
    sync(&mut app)?;
    app.world_mut().trigger(Activate { entity: select });
    assert!(
        commands.try_recv().is_err(),
        "a removed current ware must never be selected"
    );
    Ok(())
}
#[test]
fn closing_market_preserves_pending_result_without_reopening() -> TestResult {
    let (mut app, mut commands, outbox, root) = app()?;
    let select = button(&mut app, root, Kind::Item(0))?;
    app.world_mut().trigger(Activate { entity: select });
    let book = feature(&mut commands)?;
    sync(&mut app)?;
    let close = button(&mut app, root, Kind::Close)?;
    app.world_mut().trigger(Activate { entity: close });
    let link = &app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link;
    assert!(!link.market_panel().open);
    assert!(link.market_panel().details.pending.is_some());
    outbox.bevy_market_reply(
        &book,
        &result(&wire::Reply::Book {
            definition: 42,
            page: 0,
            rows: vec![],
            statistics: wire::Statistics {
                definition: 42,
                as_of_us: 2592000000000,
                ..default()
            },
            has_next: false,
        })?,
    );
    assert!(!link.market_panel().open);
    assert!(link.market_panel().details.pending.is_none());
    assert_eq!(link.market_panel().definition, 42);
    Ok(())
}
#[test]
fn native_search_defers_pending_paste_and_rechecks_field_and_owner() -> TestResult {
    use std::sync::{Arc, Mutex};
    let (mut app, mut commands, _, root) = app()?;
    let mut text = EditableText::new("old");
    text.pending_paste = Some(bevy::clipboard::ClipboardRead::Pending(Arc::new(
        Mutex::new(None),
    )));
    let field = app.world_mut().spawn((Search, text, Node::default())).id();
    app.world_mut().entity_mut(root).add_child(field);
    let search = button(&mut app, root, Kind::Search)?;
    app.world_mut().trigger(Activate { entity: search });
    app.update();
    assert!(commands.try_recv().is_err());
    app.world_mut()
        .entity_mut(field)
        .insert(EditableText::new("blade"));
    app.update();
    let command = feature(&mut commands)?;
    assert_eq!(
        wire::decode_query(&command.payload).map_err(|e| format!("{e:?}"))?,
        MarketQuery::Catalogue {
            filter: Filter {
                search: "blade".into(),
                ..default()
            },
            page: 0
        }
    );
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[test]
fn production_projection_builds_named_source_dialog_and_activates_current_ware() -> TestResult {
    let (mut app, mut commands, _, _) = app()?;
    app.init_resource::<InputFocus>()
        .insert_resource(Skins {
            buttons: source::ButtonImages {
                up: Handle::default(),
                down: Handle::default(),
            },
            checked: Handle::default(),
            unchecked: Handle::default(),
            frame: Handle::default(),
            inset: Handle::default(),
            font: Handle::default(),
        })
        .add_systems(Update, project);
    app.world_mut().resource_mut::<State>().seen = None;
    app.update();
    show_rows(&mut app, "market.items", 1)?;
    show_rows(&mut app, "market.categories", 2)?;
    let captions: Vec<String> = app
        .world_mut()
        .query::<&Text>()
        .iter(app.world())
        .map(|text| text.0.clone())
        .collect();
    assert!(captions.iter().any(|text| text == "Test blade"));
    let valued: Vec<u32> = app
        .world_mut()
        .query::<&super::super::projection::ItemValue>()
        .iter(app.world())
        .map(|item| item.0)
        .collect();
    assert!(valued.contains(&42), "the tile gets the frame of its value");
    assert!(captions.iter().any(|text| text == "Weapons: Swords"));
    assert!(!captions.iter().any(|text| text.contains("Item 42")));
    choose_row(&mut app, "market.items", 0)?;
    let command = feature(&mut commands)?;
    assert_eq!(
        wire::decode_query(&command.payload).map_err(|e| format!("{e:?}"))?,
        MarketQuery::Book {
            definition: 42,
            page: 0
        }
    );
    Ok(())
}

#[test]
fn pending_search_is_cancelled_when_its_original_editor_is_removed() -> TestResult {
    use std::sync::{Arc, Mutex};
    let (mut app, mut commands, _, root) = app()?;
    let mut text = EditableText::new("old");
    text.pending_paste = Some(bevy::clipboard::ClipboardRead::Pending(Arc::new(
        Mutex::new(None),
    )));
    let field = app.world_mut().spawn((Search, text, Node::default())).id();
    app.world_mut().entity_mut(root).add_child(field);
    let search = button(&mut app, root, Kind::Search)?;
    app.world_mut().trigger(Activate { entity: search });
    assert!(app.world().resource::<State>().pending.is_some());
    app.world_mut().despawn(field);
    app.update();
    assert!(app.world().resource::<State>().pending.is_none());
    assert!(commands.try_recv().is_err());
    Ok(())
}

/// Draws the first rows of a list as `parts` does once the window has its layout.
fn show_rows(app: &mut App, list: &str, count: usize) -> TestResult {
    let list = find_named(app, list)?;
    for index in 0..count {
        let cell = app.world_mut().spawn(Node::default()).id();
        app.world_mut()
            .trigger(super::super::parts::FillCell { list, index, cell });
    }
    app.world_mut().flush();
    Ok(())
}
/// The event `parts::list` sends for a press on a row.
fn choose_row(app: &mut App, list: &str, index: usize) -> TestResult {
    let source = find_named(app, list)?;
    app.world_mut()
        .trigger(bevy::ui_widgets::ValueChange::<usize> {
            source,
            value: index,
            is_final: true,
        });
    Ok(())
}
/// The event `parts::amount` sends when the slider, a button or the field changes the amount.
fn set_amount(app: &mut App, source: Entity, value: u32) {
    if let Some(mut amount) = app
        .world_mut()
        .get_mut::<super::super::parts::Amount>(source)
    {
        amount.limit(
            1,
            value.max(64_000),
            value,
            std::sync::Arc::new(|_| String::new()),
        );
    }
    app.world_mut()
        .trigger(bevy::ui_widgets::ValueChange::<u32> {
            source,
            value,
            is_final: true,
        });
}
/// The option of a combo box, as `parts::combo` reports the player's choice.
fn pick(app: &mut App, name: &str, option: usize) -> TestResult {
    let source = find_named(app, name)?;
    app.world_mut()
        .trigger(bevy::ui_widgets::ValueChange::<usize> {
            source,
            value: option,
            is_final: true,
        });
    app.update();
    Ok(())
}
/// Asks for something the window reaches in more than one way, as its own buttons do.
fn act(app: &mut App, kind: Kind) -> TestResult {
    let root = app
        .world_mut()
        .query_filtered::<Entity, With<Overlay>>()
        .single(app.world())?;
    let entity = button(app, root, kind)?;
    app.world_mut().trigger(Activate { entity });
    app.update();
    if let Ok(entity) = app.world_mut().get_entity_mut(entity) {
        entity.despawn();
    }
    Ok(())
}
/// Types into the search field and asks for the text, as Enter does.
fn search_for(app: &mut App, value: &str) -> TestResult {
    let search = find_named(app, "market.search")?;
    app.world_mut()
        .entity_mut(search)
        .insert(EditableText::new(value));
    app.update();
    act(app, Kind::Search)
}
fn find_named(app: &mut App, name: &str) -> Result<Entity, Box<dyn std::error::Error>> {
    app.world_mut()
        .query::<(Entity, &Name)>()
        .iter(app.world())
        .find_map(|(entity, candidate)| (candidate.as_str() == name).then_some(entity))
        .ok_or_else(|| format!("{name} absent").into())
}
/// A click on a control by its name. An offer is chosen by its place in the server's page, and a
/// step without a side goes to the table that has offers; sell offers come first.
fn click_control(app: &mut App, name: &str) -> TestResult {
    if let Some(index) = name.strip_prefix("market.offer.select.") {
        let index: usize = index.parse()?;
        let state = app.world().resource::<State>();
        let panel = state.seen.as_ref().ok_or("panel")?;
        let offer = panel.rows.get(index).ok_or("offer")?.offer;
        let (side, row) = (0..2)
            .find_map(|side| {
                let rows = state.rows(panel, side);
                let row = rows.iter().position(|row| row.offer == offer)?;
                Some((side, row))
            })
            .ok_or("shown offer")?;
        let list = ["market.offers.sell", "market.offers.buy"][side];
        choose_row(app, list, row)?;
    } else {
        let entity = match find_named(app, &with_side(app, name)) {
            // The history is a page of the own offers.
            Err(_) if name == "market.tab.history" => {
                return act(app, Kind::Intent(Intent::History));
            }
            found => found?,
        };
        app.world_mut().trigger(Activate { entity });
    }
    app.update();
    Ok(())
}
fn with_side(app: &App, name: &str) -> String {
    if !matches!(
        name,
        "market.offer.accept" | "market.offer.cancel" | "market.offer.quantity"
    ) {
        return name.into();
    }
    let state = app.world().resource::<State>();
    let sells = state
        .seen
        .as_ref()
        .is_some_and(|panel| !state.rows(panel, 0).is_empty());
    format!("{name}.{}", if sells { "sell" } else { "buy" })
}
/// Sets an amount through the event of its control, or types into a text field.
fn edit_control(app: &mut App, name: &str, value: &str) -> TestResult {
    let entity = find_named(app, &with_side(app, name))?;
    if name.starts_with("market.offer.quantity") || name == "market.create.amount" {
        // The control lets digits through only.
        if let Ok(value) = value.parse() {
            set_amount(app, entity, value);
        }
    } else {
        app.world_mut()
            .entity_mut(entity)
            .insert(EditableText::new(value));
    }
    app.update();
    Ok(())
}
/// The drawn row of a list, for a click by the pointer.
fn list_row(app: &mut App, list: &str, index: usize) -> Option<Entity> {
    let list = crate::bevy_shell::click_harness::options_page::named(app, list)?;
    let world = app.world_mut();
    world
        .query::<(Entity, &super::super::parts::Cell)>()
        .iter(world)
        .find_map(|(entity, cell)| {
            (cell.list() == list && cell.index() == Some(index)).then_some(entity)
        })
}
/// The field an amount control types into.
fn amount_field(app: &mut App, name: &str) -> Option<Entity> {
    let mut open = vec![crate::bevy_shell::click_harness::options_page::named(
        app, name,
    )?];
    let world = app.world();
    while let Some(entity) = open.pop() {
        if world.get::<EditableText>(entity).is_some() {
            return Some(entity);
        }
        open.extend(
            world
                .get::<Children>(entity)
                .into_iter()
                .flat_map(|c| c.iter()),
        );
    }
    None
}
/// Whether something in the window says this under the pointer.
fn hovers(app: &mut App, text: &str) -> bool {
    app.world_mut()
        .query::<&super::super::parts::HoverText>()
        .iter(app.world())
        .any(|hover| hover.0 == text)
}
fn shows_text(app: &mut App, text: &str) -> bool {
    app.world_mut()
        .query::<&Text>()
        .iter(app.world())
        .any(|shown| shown.0 == text)
}

/// The lines of the Details page from top to bottom: each one's name, without its colon, and value.
fn detail_lines(app: &App, page: Entity) -> Vec<(String, String)> {
    let world = app.world();
    let mut open = vec![page];
    let mut lines = Vec::new();
    while let Some(entity) = open.pop() {
        let Some(children) = world.get::<Children>(entity) else {
            continue;
        };
        let mut texts = children.iter().filter_map(|child| world.get::<Text>(child));
        if let (Some(name), Some(value)) = (texts.next(), texts.next())
            && let Some(name) = name.0.strip_suffix(':')
            && !value.0.ends_with(':')
        {
            lines.push((name.to_owned(), value.0.clone()));
        }
        open.extend(children.iter().rev());
    }
    lines
}

mod batch16_clicks;
mod batch23_details;
mod batch26_coins;
mod batch7_trading;
mod calm;
mod coins;
mod confirmed_values;
mod layout;
mod lifecycle;

mod offers;
mod purchase;
mod purse;

mod r59_navigation;
mod r59_refusals;
mod statistics;
pub(in crate::bevy_shell::game_ui) mod window_sizes;

#[test]
fn market_window_has_global_geometry_bottom_row_and_category_icon_slots() -> TestResult {
    let (mut app, _, _, _) = app()?;
    app.init_resource::<InputFocus>()
        .insert_resource(Skins {
            buttons: source::ButtonImages {
                up: Handle::default(),
                down: Handle::default(),
            },
            checked: Handle::default(),
            unchecked: Handle::default(),
            frame: Handle::default(),
            inset: Handle::default(),
            font: Handle::default(),
        })
        .add_systems(Update, project);
    app.world_mut().resource_mut::<State>().seen = None;
    app.update();
    let named = |app: &mut App, name: &str| {
        app.world_mut()
            .query::<(Entity, &Name, &Node)>()
            .iter(app.world())
            .find_map(|(entity, candidate, node)| {
                (candidate.as_str() == name).then(|| (entity, node.clone()))
            })
            .ok_or(format!("{name} absent"))
    };
    let (_, window) = named(&mut app, "market.window")?;
    assert_eq!((window.width, window.height), (px(1000.), px(645.)));
    let (footer, _) = named(&mut app, "market.footer")?;
    let world = app.world();
    let buttons: Vec<(String, Val)> = world
        .get::<Children>(footer)
        .ok_or("footer buttons")?
        .iter()
        .filter_map(|button| {
            let caption = world
                .get::<Children>(button)?
                .iter()
                .find_map(|child| world.get::<Text>(child))?;
            Some((caption.0.clone(), world.get::<Node>(button)?.min_width))
        })
        .collect();
    assert_eq!(
        buttons,
        [
            ("?", 130.),
            // The coins, unknown without a Store, and the way to more of them.
            ("?", 110.),
            ("Get Coins", 80.),
            ("Coin Market", 90.),
            // Tibia's own buttons of this row are 75 wide; a longer caption grows them.
            ("Offers", 75.),
            ("Details", 75.),
            ("My Offers", 75.),
            ("Close", 75.),
        ]
        .map(|(caption, width)| (caption.to_owned(), px(width)))
    );
    show_rows(&mut app, "market.categories", 2)?;
    let slots: Vec<_> = app
        .world_mut()
        .query::<&crate::bevy_shell::ui::ArtSlot>()
        .iter(app.world())
        .map(|slot| slot.path().to_string())
        .collect();
    assert_eq!(
        slots,
        ["images/market/category-swords.png"],
        "the Swords category loads its own icon"
    );
    assert!(
        app.world_mut()
            .query::<&Text>()
            .iter(app.world())
            .any(|text| text.0 == "Weapons: Swords"),
        "the name shows beside the icon"
    );
    Ok(())
}
