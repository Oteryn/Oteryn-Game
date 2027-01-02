//! The search, the three selectors and the pictures of the stash (`game_stash.lua`).
use super::*;
use bevy::time::TimeUpdateStrategy;
use oteryn_client_ui::stash::Sort;

type Commands = tokio::sync::mpsc::UnboundedReceiver<PlayCommand>;

/// The next request for the list; it must start at the first page.
fn browse(
    commands: &mut Commands,
    outbox: &Outbox,
) -> Result<stash::StashFilter, Box<dyn std::error::Error>> {
    let Some(command) = outbox.stash_fixture_request(commands.try_recv()?) else {
        return Err("stash browse command missing".into());
    };
    let (intent, filter) =
        stash::decode_stash_query(&command.payload).map_err(|error| format!("{error:?}"))?;
    assert_eq!(intent.page, 0);
    filter.ok_or_else(|| "filter missing".into())
}

fn field(app: &mut App) -> Result<Entity, Box<dyn std::error::Error>> {
    Ok(app
        .world_mut()
        .query_filtered::<Entity, With<Search>>()
        .single(app.world())?)
}

fn write(app: &mut App, text: &str) -> TestResult {
    let field = field(app)?;
    app.world_mut()
        .entity_mut(field)
        .insert(EditableText::new(text));
    Ok(())
}

fn pick(app: &mut App, combo: Combo, caption: &str) -> TestResult {
    click(app, Kind::Menu(combo))?;
    click_label(app, caption)?;
    app.update();
    assert_eq!(app.world().resource::<State>().selector, None);
    Ok(())
}

#[test]
fn stash_search_filters_rows() -> TestResult {
    let (mut app, mut commands, outbox) = fixture()?;
    while commands.try_recv().is_ok() {}
    app.insert_resource(TimeUpdateStrategy::ManualDuration(
        std::time::Duration::from_millis(100),
    ));
    write(&mut app, "app")?;
    app.update();
    app.update();
    // Another letter starts the 150 ms again.
    write(&mut app, "apple")?;
    app.update();
    app.update();
    assert!(commands.try_recv().is_err(), "the text still changes");
    app.update();
    assert_eq!(browse(&mut commands, &outbox)?.search, "apple");
    let typed = field(&mut app)?;
    let mut response = reply();
    response.reply.rows.truncate(1);
    outbox.bevy_stash_result(&response);
    for _ in 0..4 {
        app.update();
    }
    assert!(commands.try_recv().is_err(), "the search is asked once");
    assert_eq!(app.world_mut().query::<&Row>().iter(app.world()).count(), 1);
    assert_eq!(field(&mut app)?, typed, "the player types on in the field");

    pick(&mut app, Combo::Category, "Show Others")?;
    assert_eq!(browse(&mut commands, &outbox)?.category, "other");
    outbox.bevy_stash_result(&response);
    app.update();
    pick(&mut app, Combo::Trader, "Sell to Rashid")?;
    let filter = browse(&mut commands, &outbox)?;
    assert_eq!(
        (
            filter.search.as_str(),
            filter.category.as_str(),
            filter.trader.as_str()
        ),
        ("apple", "other", "Rashid")
    );
    outbox.bevy_stash_result(&response);
    app.update();
    pick(&mut app, Combo::Order, "Quantity (High to Low)")?;
    assert!(browse(&mut commands, &outbox)?.stock_order);
    Ok(())
}

#[test]
fn stash_supply_controls_submit_filters_with_search_and_trader() -> TestResult {
    enum Step {
        Toggle(SupplySelection),
        Pick(&'static str),
    }
    let (mut app, mut commands, outbox) = fixture()?;
    commands.try_recv()?;
    // The search itself never becomes due here.
    app.insert_resource(TimeUpdateStrategy::ManualDuration(
        std::time::Duration::ZERO,
    ));
    write(&mut app, "apple")?;
    pick(&mut app, Combo::Trader, "Sell to Rashid")?;
    assert_eq!(browse(&mut commands, &outbox)?.search, "apple");
    outbox.bevy_stash_result(&reply());
    app.update();
    for (step, expected) in [
        (Step::Pick("Show Runes"), "rune"),
        (
            Step::Toggle(SupplySelection::ExcludeDelivery),
            "rune;!delivery",
        ),
        (
            Step::Toggle(SupplySelection::ExcludeImbuement),
            "rune;!delivery;!imbuement",
        ),
        (
            Step::Toggle(SupplySelection::ExcludeDelivery),
            "rune;!imbuement",
        ),
        (Step::Pick("Show Delivery Items"), "delivery;!imbuement"),
        (Step::Toggle(SupplySelection::ExcludeImbuement), "delivery"),
        (Step::Pick("Show Imbuement Items"), "imbuement"),
        (Step::Pick("Show All"), ""),
    ] {
        match step {
            Step::Toggle(selection) => click(&mut app, Kind::Supply(selection))?,
            Step::Pick(caption) => pick(&mut app, Combo::Category, caption)?,
        }
        let filter = browse(&mut commands, &outbox)?;
        assert_eq!(filter.category, expected);
        assert_eq!(filter.search, "apple");
        assert_eq!(filter.trader, "Rashid");
        outbox.bevy_stash_result(&reply());
        app.update();
    }
    Ok(())
}

#[test]
fn the_order_selector_requests_each_order_in_one_step() -> TestResult {
    let (mut app, mut commands, outbox) = fixture()?;
    commands.try_recv()?;
    for (caption, sort, reverse) in [
        ("Name (Z-A)", Sort::Name, true),
        ("Quantity (High to Low)", Sort::Stock, false),
        ("Quantity (Low to High)", Sort::Stock, true),
        ("Name (A-Z)", Sort::Name, false),
    ] {
        pick(&mut app, Combo::Order, caption)?;
        assert_eq!(
            browse(&mut commands, &outbox)?.stock_order,
            sort == Sort::Stock
        );
        assert!(commands.try_recv().is_err(), "{caption} is one request");
        let owner = app.world().non_send::<HostOwner>();
        let panel = owner.play.as_ref().ok_or("play")?.link.stash_panel();
        assert_eq!((panel.sort, panel.reverse), (sort, reverse));
        outbox.bevy_stash_result(&reply());
        app.update();
    }
    Ok(())
}

#[test]
fn stash_otui_filter_and_footer_geometry() -> TestResult {
    let (mut app, _, _) = fixture()?;
    let search = field(&mut app)?;
    let parent = |app: &App, entity: Entity| {
        app.world()
            .get::<ChildOf>(entity)
            .map(ChildOf::parent)
            .ok_or("parent")
    };
    let slot = parent(&app, search)?;
    let bar = parent(&app, slot)?;
    let node = app.world().get::<Node>(slot).ok_or("search slot")?;
    assert_eq!((node.width, node.height), (px(245.), px(20.)));
    for (kind, width) in [
        (Kind::Menu(Combo::Category), 245.),
        (Kind::Menu(Combo::Trader), 257.),
        (Kind::Menu(Combo::Order), 257.),
        (Kind::ManageContainers, 128.),
        (Kind::Close, 43.),
    ] {
        let (entity, actual) = app
            .world_mut()
            .query::<(Entity, &Control, &Node)>()
            .iter(app.world())
            .find_map(|(entity, control, node)| {
                let width = if node.width == auto() {
                    node.min_width
                } else {
                    node.width
                };
                (control.kind == kind).then_some((entity, width))
            })
            .ok_or("stash button")?;
        assert_eq!(actual, px(width));
        if matches!(kind, Kind::Menu(_)) {
            let anchor = parent(&app, entity)?;
            assert_eq!(parent(&app, anchor)?, bar);
        }
    }
    Ok(())
}

#[test]
fn a_stash_row_shows_the_picture_of_its_item() -> TestResult {
    let (mut app, _, outbox) = fixture()?;
    let key = "oteryn:item.tibia.i3031";
    let definition = crate::play::PlayLink::key_definition(key).ok_or("definition")?;
    let appearance =
        crate::play::PlayLink::definition_appearance(definition).ok_or("appearance")?;
    let mut response = reply();
    response.reply.rows[0].definition_key = key.into();
    refresh_key(&mut app)?;
    outbox.bevy_stash_result(&response);
    app.update();
    let row = app
        .world_mut()
        .query::<(Entity, &Row)>()
        .iter(app.world())
        .find_map(|(entity, row)| (row.0 == [7; 16]).then_some(entity))
        .ok_or("row")?;
    assert_eq!(item_facts::pictures_in(&app, row), [appearance]);
    Ok(())
}

fn held(app: &mut App, kind: Kind) -> Result<Entity, Box<dyn std::error::Error>> {
    let button = app
        .world_mut()
        .query::<(Entity, &Control)>()
        .iter(app.world())
        .find_map(|(entity, control)| (control.kind == kind).then_some(entity))
        .ok_or("stash button")?;
    app.world_mut().entity_mut(button).insert(Pressed);
    Ok(button)
}

/// Lets the held button go over the control that was pressed.
fn let_go(app: &mut App, button: Entity) -> TestResult {
    let mut pressed = app
        .world_mut()
        .get_entity_mut(button)
        .map_err(|_| "the window took the held button away")?;
    pressed.remove::<Pressed>();
    app.world_mut().trigger(Activate { entity: button });
    app.update();
    Ok(())
}

/// The window searches by itself 150 ms after the last letter; the click that the player has
/// begun by then still counts, and so does Close when the answer comes under it.
#[test]
fn a_click_held_while_the_search_goes_out_still_counts() -> TestResult {
    let (mut app, mut commands, outbox) = fixture()?;
    while commands.try_recv().is_ok() {}
    app.insert_resource(TimeUpdateStrategy::ManualDuration(
        std::time::Duration::from_millis(100),
    ));
    write(&mut app, "apple")?;
    app.update();
    let order = held(&mut app, Kind::Menu(Combo::Order))?;
    for _ in 0..4 {
        app.update();
    }
    assert!(commands.try_recv().is_err(), "the search waits");
    let_go(&mut app, order)?;
    assert_eq!(app.world().resource::<State>().selector, Some(Combo::Order));
    for _ in 0..3 {
        app.update();
    }
    assert_eq!(browse(&mut commands, &outbox)?.search, "apple");

    let close = held(&mut app, Kind::Close)?;
    outbox.bevy_stash_result(&reply());
    app.update();
    app.update();
    let_go(&mut app, close)?;
    let owner = app.world().non_send::<HostOwner>();
    assert!(!owner.play.as_ref().ok_or("play")?.link.stash_panel().open);
    assert!(app.world().resource::<State>().root.is_none());
    Ok(())
}

/// The list calls an item that the session has not named by its number. The server knows only
/// the key of that item.
#[test]
fn the_shown_number_of_an_unnamed_item_finds_it() -> TestResult {
    let (mut app, mut commands, outbox) = fixture()?;
    while commands.try_recv().is_ok() {}
    app.insert_resource(TimeUpdateStrategy::ManualDuration(
        std::time::Duration::from_millis(100),
    ));
    let key = "oteryn:item.tibia.i3028";
    write(&mut app, &item_facts::key_label(key))?;
    for _ in 0..4 {
        app.update();
    }
    let search = browse(&mut commands, &outbox)?.search;
    assert!(key.contains(&search), "{search} does not find {key}");
    let mut response = reply();
    response.reply.rows.truncate(1);
    response.reply.rows[0].definition_key = key.into();
    outbox.bevy_stash_result(&response);
    for _ in 0..4 {
        app.update();
    }
    assert!(commands.try_recv().is_err(), "the search is asked once");
    let field = field(&mut app)?;
    let text = app.world().get::<EditableText>(field).ok_or("field")?;
    assert_eq!(text.value().to_string(), "Item 3028");
    Ok(())
}
