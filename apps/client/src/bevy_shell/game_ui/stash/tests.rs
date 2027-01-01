use super::{super::parts, *};
mod batch17_withdraw;
mod batch25_bags;
mod batch32_row_menu;
mod batch40_one_list;
mod calm;
mod carried;
mod filters;
use crate::{
    combat_input::PlayCommand,
    play::{Outbox, PlayView, play_channel},
};
use bevy::{asset::AssetPlugin, input_focus::InputFocus};
use oteryn_client_runtime::stash::{StashResponse, stash};
use oteryn_session::CommandStatus;
type TestResult = Result<(), Box<dyn std::error::Error>>;
type Fixture = (
    App,
    tokio::sync::mpsc::UnboundedReceiver<PlayCommand>,
    Outbox,
);
fn reply() -> StashResponse {
    StashResponse {
        status: CommandStatus::Accepted,
        reply: stash::StashReply {
            outcome: stash::StashOutcome::Opened,
            stowed_quantity: 0,
            transaction: None,
            page: 0,
            has_more: true,
            rows: [("item.apple", 32, 7), ("item.berry", 4, 8)]
                .into_iter()
                .map(|(name, quantity, id)| stash::StashRow {
                    handle: [id; 16],
                    definition_key: name.into(),
                    definition_revision: "r1".into(),
                    quantity,
                    migration_required: false,
                    stack_maximum: None,
                })
                .collect(),
        },
    }
}
fn fixture() -> Result<Fixture, Box<dyn std::error::Error>> {
    fixture_with_market(false)
}
fn fixture_with_market(market: bool) -> Result<Fixture, Box<dyn std::error::Error>> {
    let (link, commands, outbox) = play_channel();
    link.use_shared_frontend();
    outbox.bevy_stash_initialize(true);
    let mut owner = HostOwner::new(None)?;
    let mut view = PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?;
    view.use_shared_frontend();
    owner.play = Some(crate::bevy_shell::owner::ActivePlay { view, link });
    owner.phase = crate::bevy_shell::owner::Phase::Playing;
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, AssetPlugin::default()))
        .init_asset::<Font>()
        .init_asset::<Image>()
        .init_resource::<InputFocus>()
        .insert_non_send(owner)
        .add_systems(Startup, crate::bevy_shell::ui::setup);
    super::super::modal::install(&mut app);
    install(&mut app);
    if market {
        app.add_message::<bevy::input::keyboard::KeyboardInput>();
        super::super::market::install(&mut app);
    }
    app.update();
    refresh_key(&mut app)?;
    outbox.bevy_stash_result(&reply());
    app.update();
    Ok((app, commands, outbox))
}
fn refresh_key(app: &mut App) -> TestResult {
    let event = oteryn_input_actions::NormalizedInputEvent::Key {
        code: oteryn_input_actions::KeyCode::new(22)?,
        state: oteryn_input_actions::ButtonState::Pressed,
        modifiers: oteryn_input_actions::Modifiers::one(oteryn_input_actions::Modifier::Control),
        repeat: false,
    };
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .route_input(&[event], false);
    Ok(())
}
fn click(app: &mut App, kind: Kind) -> TestResult {
    let entity = app
        .world_mut()
        .query::<(Entity, &Control)>()
        .iter(app.world())
        .find_map(|(e, c)| (c.kind == kind).then_some(e))
        .ok_or("control missing")?;
    app.world_mut().trigger(Activate { entity });
    app.update();
    Ok(())
}
#[test]
fn stash_window_lists_visible_rows() -> TestResult {
    let (mut app, _, _) = fixture()?;
    // A picture with the number on it; the name stands in the hover text.
    for (row, name, quantity) in [([7; 16], "apple", "32"), ([8; 16], "berry", "4")] {
        let world = app.world_mut();
        let (hover, children) = world
            .query::<(&Row, &parts::HoverText, &Children)>()
            .iter(world)
            .find_map(|(shown, hover, children)| (shown.0 == row).then_some((hover, children)))
            .ok_or(name)?;
        assert_eq!(hover.0, name);
        assert!(children.iter().any(|child| {
            world
                .get::<Text>(child)
                .is_some_and(|text| text.0 == quantity)
        }));
    }
    assert_eq!(app.world_mut().query::<&Row>().iter(app.world()).count(), 2);
    Ok(())
}
#[test]
fn hovering_stash_rows_inspects_the_displayed_handle_once() -> TestResult {
    use bevy::picking::hover::Hovered;
    let (mut app, mut commands, _) = fixture()?;
    while commands.try_recv().is_ok() {}
    let row = app
        .world_mut()
        .query::<(Entity, &Row)>()
        .iter(app.world())
        .find_map(|(entity, row)| (row.0 == [8; 16]).then_some(entity))
        .ok_or("row")?;
    let owner = &mut *app.world_mut().non_send_mut::<HostOwner>();
    owner.settings.preferences.tooltips_enabled = false;
    owner.settings.preferences.tooltip_delay_ms = 0;
    app.world_mut().entity_mut(row).insert(Hovered(true));
    app.update();
    assert!(commands.try_recv().is_err());
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .settings
        .preferences
        .tooltips_enabled = true;
    app.update();
    assert_eq!(
        commands.try_recv()?,
        PlayCommand::StashPrices {
            row: [8; 16],
            serial: 1
        }
    );
    app.update();
    assert!(commands.try_recv().is_err());
    Ok(())
}
#[test]
fn a_stash_with_rows_stays_as_tall_while_it_is_read_again() -> TestResult {
    let (mut app, _commands, _outbox) = fixture()?;
    let texts = |app: &mut App| {
        let world = app.world_mut();
        world.query::<&Text>().iter(world).count()
    };
    let before = texts(&mut app);
    refresh_key(&mut app)?;
    app.update();
    let play = app.world().non_send::<HostOwner>().play.as_ref();
    assert!(play.ok_or("play")?.link.stash_panel().pending);
    assert_eq!(texts(&mut app), before);
    Ok(())
}
#[test]
fn stash_keyboard_refresh_restores_quote_on_the_same_hovered_row() -> TestResult {
    use bevy::picking::hover::Hovered;
    let (mut app, mut commands, outbox) = fixture()?;
    commands.try_recv()?;
    let row = app
        .world_mut()
        .query::<(Entity, &Row)>()
        .iter(app.world())
        .find_map(|(entity, row)| (row.0 == [7; 16]).then_some(entity))
        .ok_or("row")?;
    let prefs = &mut app
        .world_mut()
        .non_send_mut::<HostOwner>()
        .settings
        .preferences;
    prefs.tooltips_enabled = true;
    prefs.tooltip_delay_ms = 0;
    app.world_mut().entity_mut(row).insert(Hovered(true));
    app.update();
    let first = commands
        .try_recv()
        .map_err(|_| "initial price request missing")?;
    assert_eq!(
        first,
        PlayCommand::StashPrices {
            row: [7; 16],
            serial: 1
        }
    );
    let quote = |app: &mut App| -> Result<String, Box<dyn std::error::Error>> {
        let (node, text) = app
            .world_mut()
            .query_filtered::<(&Node, &Text), With<prices::Label>>()
            .single(app.world())?;
        assert_eq!(node.display, Display::Flex);
        Ok(text.0.clone())
    };
    outbox.bevy_stash_price_fixture([7; 16], 1, "item.apple\nNPC buyback average: 15 gold");
    app.update();
    assert_eq!(quote(&mut app)?, "apple\nNPC buyback average: 15 gold");

    refresh_key(&mut app)?;
    let Some(command) =
        outbox.stash_fixture_request(commands.try_recv().map_err(|_| "stash refresh missing")?)
    else {
        return Err("expected a stash refresh command".into());
    };
    assert_eq!(command.intent.action, stash::StashAction::Browse);
    assert_eq!(command.intent.page, 0);
    outbox.bevy_stash_result(&reply());
    app.update();
    assert!(app.world().get::<Hovered>(row).is_some_and(Hovered::get));
    assert_eq!(
        commands
            .try_recv()
            .map_err(|_| "fresh quote request missing after refresh")?,
        PlayCommand::StashPrices {
            row: [7; 16],
            serial: 2
        }
    );
    app.update();
    assert!(commands.try_recv().is_err(), "quote already in flight");

    outbox.bevy_stash_price_fixture([7; 16], 2, "item.apple\nNPC buyback average: 16 gold");
    app.update();
    assert!(quote(&mut app)?.contains("16 gold"));
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[test]
fn stash_amount_dialog_keys() -> TestResult {
    let (mut app, mut commands, outbox) = fixture()?;
    while commands.try_recv().is_ok() {}
    click(&mut app, Kind::Row(0))?;
    for (key, expected) in [
        (KeyCode::ArrowDown, 22),
        (KeyCode::ArrowDown, 12),
        (KeyCode::ArrowUp, 22),
        (KeyCode::PageUp, 32),
        (KeyCode::ArrowUp, 32),
        (KeyCode::ArrowDown, 22),
        (KeyCode::PageDown, 1),
        (KeyCode::ArrowDown, 1),
    ] {
        press(&mut app, key);
        assert_eq!(
            app.world()
                .resource::<State>()
                .amount
                .as_ref()
                .ok_or("amount")?
                .value,
            expected
        );
    }
    press(&mut app, KeyCode::Escape);
    assert!(app.world().resource::<State>().amount.is_none());
    assert!(commands.try_recv().is_err());
    click(&mut app, Kind::Row(0))?;
    press(&mut app, KeyCode::Enter);
    let Some(command) = outbox.stash_fixture_request(commands.try_recv()?) else {
        return Err("withdraw missing".into());
    };
    assert_eq!(
        command.intent.action,
        stash::StashAction::Withdraw {
            row: [7; 16],
            amount: 32
        }
    );
    Ok(())
}

#[test]
fn the_slider_of_the_amount_window_chooses_the_amount() -> TestResult {
    let (mut app, mut commands, outbox) = fixture()?;
    while commands.try_recv().is_ok() {}
    click(&mut app, Kind::Row(0))?;
    let slider = app
        .world_mut()
        .query::<(Entity, &Name)>()
        .iter(app.world())
        .find_map(|(entity, name)| (name.as_str() == "stash.amount-slider").then_some(entity))
        .ok_or("slider")?;
    app.world_mut().trigger(bevy::ui_widgets::ValueChange {
        source: slider,
        value: 8.6_f32,
        is_final: false,
    });
    press(&mut app, KeyCode::ArrowLeft);
    app.update();
    assert_eq!(
        app.world()
            .get::<bevy::ui_widgets::SliderValue>(slider)
            .map(|value| value.0),
        Some(8.)
    );
    press(&mut app, KeyCode::Enter);
    let Some(command) = outbox.stash_fixture_request(commands.try_recv()?) else {
        return Err("withdraw missing".into());
    };
    assert_eq!(
        command.intent.action,
        stash::StashAction::Withdraw {
            row: [7; 16],
            amount: 8
        }
    );
    Ok(())
}

fn press(app: &mut App, key_code: KeyCode) {
    app.world_mut()
        .write_message(bevy::input::keyboard::KeyboardInput {
            key_code,
            logical_key: bevy::input::keyboard::Key::Unidentified(
                bevy::input::keyboard::NativeKey::Unidentified,
            ),
            state: bevy::input::ButtonState::Pressed,
            text: None,
            repeat: false,
            window: Entity::PLACEHOLDER,
        });
    app.update();
}
#[test]
fn stash_open_market_button_switches_panels() -> TestResult {
    let (mut app, _, outbox) = fixture()?;
    outbox.bevy_market_initialize(true);
    app.update();
    click(&mut app, Kind::Market)?;
    let owner = app.world().non_send::<HostOwner>();
    let play = owner.play.as_ref().ok_or("play")?;
    assert!(!play.link.stash_panel().open);
    assert!(play.link.market_panel().open);
    Ok(())
}
#[test]
fn stash_stale_row_cannot_withdraw() -> TestResult {
    let (mut app, mut commands, outbox) = fixture()?;
    while commands.try_recv().is_ok() {}
    click(&mut app, Kind::Row(0))?;
    let mut response = reply();
    response.reply.rows.reverse();
    outbox.bevy_stash_result(&response);
    // Receipt before projection must invalidate the old consent.
    press(&mut app, KeyCode::Enter);
    assert!(commands.try_recv().is_err());
    assert!(app.world().resource::<State>().amount.is_none());
    Ok(())
}
#[test]
fn stash_modal_and_session_end_fence_withdraw() -> TestResult {
    let (mut app, mut commands, _) = fixture()?;
    while commands.try_recv().is_ok() {}
    click(&mut app, Kind::Row(0))?;
    let higher = app
        .world_mut()
        .spawn((GameModal, GlobalZIndex(250), Node::default()))
        .id();
    press(&mut app, KeyCode::Enter);
    assert!(commands.try_recv().is_err());
    assert!(app.world().resource::<State>().amount.is_some());
    app.world_mut().entity_mut(higher).despawn();
    app.update();
    app.update();
    app.world_mut().non_send_mut::<HostOwner>().play = None;
    press(&mut app, KeyCode::Enter);
    assert!(commands.try_recv().is_err());
    assert!(app.world().resource::<State>().root.is_none());
    Ok(())
}

#[test]
fn stash_amount_text_is_clamped_through_confirm_caller() -> TestResult {
    let (mut app, mut commands, outbox) = fixture()?;
    while commands.try_recv().is_ok() {}
    click(&mut app, Kind::Row(0))?;
    let mut query = app
        .world_mut()
        .query_filtered::<&mut EditableText, With<Quantity>>();
    for mut text in query.iter_mut(app.world_mut()) {
        *text = EditableText::new("999");
    }
    click(&mut app, Kind::Confirm)?;
    let Some(command) = outbox.stash_fixture_request(commands.try_recv()?) else {
        return Err("withdraw missing".into());
    };
    assert_eq!(
        command.intent.action,
        stash::StashAction::Withdraw {
            row: [7; 16],
            amount: 32
        }
    );
    Ok(())
}
/// Neither nothing nor a zero is an amount: the field shows the one a second Enter sends.
#[test]
fn stash_sends_no_amount_that_the_field_did_not_show() -> TestResult {
    for typed in ["0", ""] {
        let (mut app, mut commands, outbox) = fixture()?;
        while commands.try_recv().is_ok() {}
        click(&mut app, Kind::Row(1))?;
        let mut query = app
            .world_mut()
            .query_filtered::<&mut EditableText, With<Quantity>>();
        for mut text in query.iter_mut(app.world_mut()) {
            text.editor_mut().set_text(typed);
        }
        press(&mut app, KeyCode::Enter);
        assert!(commands.try_recv().is_err(), "{typed:?} was sent");
        let shown = query.single(app.world())?.value().to_string();
        press(&mut app, KeyCode::Enter);
        let Some(command) = outbox.stash_fixture_request(commands.try_recv()?) else {
            return Err("withdraw missing".into());
        };
        assert_eq!(
            command.intent.action,
            stash::StashAction::Withdraw {
                row: [8; 16],
                amount: shown.parse()?,
            }
        );
    }
    Ok(())
}
/// The server gives no such row back, so the window does not offer it.
#[test]
fn a_stash_row_that_waits_for_migration_is_not_offered() -> TestResult {
    let (mut app, mut commands, outbox) = fixture()?;
    let mut old = reply();
    old.reply.rows[0].migration_required = true;
    outbox.bevy_stash_result(&old);
    app.update();
    while commands.try_recv().is_ok() {}
    click(&mut app, Kind::Row(0))?;
    assert!(app.world().resource::<State>().amount.is_none());
    assert!(commands.try_recv().is_err());
    Ok(())
}
#[test]
fn stash_picker_uses_server_stack_maximum() -> TestResult {
    let (mut app, mut commands, outbox) = fixture()?;
    while commands.try_recv().is_ok() {}
    let mut opened = reply();
    let row = &mut opened.reply.rows[0];
    row.stack_maximum = Some(1);
    row.quantity = stash::MAX_STASH_OUTPUTS + 1;
    outbox.bevy_stash_result(&opened);
    app.update();

    click(&mut app, Kind::Row(0))?;
    let mut query = app
        .world_mut()
        .query_filtered::<&mut EditableText, With<Quantity>>();
    for mut text in query.iter_mut(app.world_mut()) {
        *text = EditableText::new("999");
    }
    click(&mut app, Kind::Confirm)?;
    let Some(command) = outbox.stash_fixture_request(commands.try_recv()?) else {
        return Err("withdraw missing".into());
    };
    assert_eq!(
        command.intent.action,
        stash::StashAction::Withdraw {
            row: [7; 16],
            amount: stash::MAX_STASH_OUTPUTS,
        }
    );
    Ok(())
}

#[test]
fn stash_shortcut_requests_data_and_escape_closes() -> TestResult {
    let (mut app, mut commands, outbox) = fixture()?;
    let Some(command) = outbox.stash_fixture_request(commands.try_recv()?) else {
        return Err("browse missing".into());
    };
    assert_eq!(command.intent.action, stash::StashAction::Browse);
    assert!(app.world().resource::<State>().root.is_some());
    press(&mut app, KeyCode::Escape);
    app.update();
    assert!(app.world().resource::<State>().root.is_none());
    Ok(())
}

#[test]
fn stash_amount_keys_in_one_frame_confirm_accumulated_amount() -> TestResult {
    let (mut app, mut commands, outbox) = fixture()?;
    while commands.try_recv().is_ok() {}
    click(&mut app, Kind::Row(0))?;
    for key_code in [KeyCode::ArrowDown, KeyCode::ArrowDown, KeyCode::Enter] {
        app.world_mut()
            .write_message(bevy::input::keyboard::KeyboardInput {
                key_code,
                logical_key: bevy::input::keyboard::Key::Unidentified(
                    bevy::input::keyboard::NativeKey::Unidentified,
                ),
                state: bevy::input::ButtonState::Pressed,
                text: None,
                repeat: false,
                window: Entity::PLACEHOLDER,
            });
    }
    app.update();
    let Some(command) = outbox.stash_fixture_request(commands.try_recv()?) else {
        return Err("withdraw missing".into());
    };
    assert_eq!(
        command.intent.action,
        stash::StashAction::Withdraw {
            row: [7; 16],
            amount: 12
        }
    );
    Ok(())
}

#[test]
fn stash_numeric_correction_preserves_editor_configuration() -> TestResult {
    let (mut app, _commands, _) = fixture()?;
    click(&mut app, Kind::Row(0))?;
    for mut text in app
        .world_mut()
        .query_filtered::<&mut EditableText, With<Quantity>>()
        .iter_mut(app.world_mut())
    {
        text.cursor_width = 0.7;
        text.max_characters = Some(7);
        text.visible_lines = Some(3.);
    }
    press(&mut app, KeyCode::ArrowDown);
    let text = app
        .world_mut()
        .query_filtered::<&EditableText, With<Quantity>>()
        .single(app.world())?;
    assert_eq!(text.value().to_string(), "22");
    assert_eq!(text.cursor_width, 0.7);
    assert_eq!(text.max_characters, Some(7));
    assert_eq!(text.visible_lines, Some(3.));
    Ok(())
}

#[test]
fn stash_stow_controls_are_disabled_while_request_pending() -> TestResult {
    let (mut app, _, _) = fixture()?;
    let mut panel = app
        .world()
        .resource::<State>()
        .panel
        .clone()
        .ok_or("panel")?;
    panel.carried.push(oteryn_client_runtime::depot::ItemEntry {
        appearance_id: 0,
        handle: std::num::NonZeroU64::MIN,
        item_definition_ref: std::num::NonZeroU32::MIN,
        count: std::num::NonZeroU32::MIN,
        sub_type: 0,
    });
    panel.pending = true;

    let mut queue = bevy::ecs::world::CommandQueue::default();
    let mut commands = Commands::new(&mut queue, app.world());
    let skins = app.world().resource::<Skins>();
    let window = widgets::shell(&mut commands, skins);
    widgets::build(
        &mut commands,
        skins,
        window,
        (&State::default(), &panel),
        &mut InputFocus::default(),
        &mut widgets::Kept::default(),
    );
    queue.apply(app.world_mut());
    assert!(
        app.world_mut()
            .query::<(&Control, &bevy::ui::InteractionDisabled)>()
            .iter(app.world())
            .any(|(c, _)| c.kind == Kind::Stow(0))
    );
    Ok(())
}

#[test]
fn stash_left_right_adjust_and_confirm_through_keyboard() -> TestResult {
    let (mut app, mut commands, outbox) = fixture()?;
    while commands.try_recv().is_ok() {}
    click(&mut app, Kind::Row(0))?;
    for (key, expected) in [
        (KeyCode::ArrowRight, 32),
        (KeyCode::ArrowLeft, 31),
        (KeyCode::PageDown, 1),
        (KeyCode::ArrowLeft, 1),
        (KeyCode::ArrowRight, 2),
        (KeyCode::ArrowRight, 3),
        (KeyCode::ArrowLeft, 2),
        (KeyCode::PageUp, 32),
        (KeyCode::ArrowRight, 32),
    ] {
        press(&mut app, key);
        let text = app
            .world_mut()
            .query_filtered::<&EditableText, With<Quantity>>()
            .single(app.world())?;
        assert_eq!(text.value().to_string(), expected.to_string());
    }
    press(&mut app, KeyCode::Enter);
    let Some(command) = outbox.stash_fixture_request(commands.try_recv()?) else {
        return Err("withdraw missing".into());
    };
    assert_eq!(
        command.intent.action,
        stash::StashAction::Withdraw {
            row: [7; 16],
            amount: 32
        }
    );
    Ok(())
}

#[test]
fn manage_containers_opens_quick_loot_from_the_stash() -> TestResult {
    let (mut app, _commands, outbox) = fixture()?;
    let disabled = |app: &mut App| {
        app.world_mut()
            .query_filtered::<&Control, With<bevy::ui::InteractionDisabled>>()
            .iter(app.world())
            .any(|control| control.kind == Kind::ManageContainers)
    };
    assert!(disabled(&mut app), "nothing opens without quick loot");
    click(&mut app, Kind::ManageContainers)?;
    assert!(
        app.world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .stash_panel()
            .open
    );
    outbox.bevy_quick_loot_selected(true);
    app.update();
    assert!(!disabled(&mut app));
    click(&mut app, Kind::ManageContainers)?;
    let play = app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?;
    assert!(!play.link.stash_panel().open);
    assert!(play.link.quick_loot_panel().open);
    Ok(())
}

/// The row with this item and number, such as `apple × 32`.
fn listed(app: &mut App, name: &str) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query_filtered::<(Entity, &Name), With<Row>>()
        .iter(world)
        .find_map(|(entity, shown)| (shown.as_str() == name).then_some(entity))
}

fn click_label(app: &mut App, caption: &str) -> TestResult {
    let entity = app
        .world_mut()
        .query::<(&Text, &ChildOf)>()
        .iter(app.world())
        .find_map(|(text, parent)| {
            let entity = parent.parent();
            let at = app.world().entity(entity);
            (text.0 == caption && (at.contains::<Control>() || at.contains::<menu::Choice>()))
                .then_some(entity)
        })
        .ok_or_else(|| format!("missing button {caption}"))?;
    app.world_mut().trigger(Activate { entity });
    app.update();
    Ok(())
}

#[test]
fn stash_row_context_sends_market_and_loot_actions() -> TestResult {
    use bevy::picking::{
        events::{Pointer, PointerClick},
        pointer::{Location, PointerButton, PointerId},
    };
    use stash::StashRowAction::{LootAdd, LootRemove, Market};
    for (caption, action, cached_market) in [
        ("Show in Market", Market, false),
        ("Show in Market", Market, true),
        ("Add to Loot List", LootAdd, false),
        ("Remove from Loot List", LootRemove, false),
    ] {
        let (mut app, mut commands, outbox) = fixture_with_market(action == Market)?;
        outbox.bevy_stash_actions_selected();
        outbox.bevy_market_initialize(true);
        outbox.bevy_quick_loot_selected(true);
        app.update();
        while commands.try_recv().is_ok() {}
        if cached_market {
            use oteryn_session::market_details::{self as wire, Filter, Query, Reply, Ware};
            let owner = app.world().non_send::<HostOwner>();
            let play = owner.play.as_ref().ok_or("play")?;
            play.link.market_set_open(true);
            let book = |definition| Reply::Book {
                definition,
                page: 0,
                rows: Vec::new(),
                has_next: false,
                statistics: wire::Statistics {
                    definition,
                    as_of_us: 2_592_000_000_000,
                    ..Default::default()
                },
            };
            for (query, reply) in [
                (
                    Query::Catalogue {
                        filter: Filter::default(),
                        page: 0,
                    },
                    Reply::Catalogue {
                        items: [(41, "Berry"), (42, "Apple")]
                            .into_iter()
                            .map(|(definition, name)| Ware {
                                definition,
                                name: name.into(),
                                categories: Vec::new(),
                                vocations: None,
                                level: None,
                                forge_class: None,
                                depot_units: 1,
                                appearance: None,
                            })
                            .collect(),
                        categories: Vec::new(),
                        page: 0,
                        has_next: false,
                    },
                ),
                (
                    Query::Book {
                        definition: 41,
                        page: 0,
                    },
                    book(41),
                ),
            ] {
                assert!(play.link.market_query(query));
                let PlayCommand::Feature(command) = commands
                    .try_recv()
                    .map_err(|error| format!("seed Market details query: {error}"))?
                else {
                    return Err("expected a Market details query".into());
                };
                outbox.bevy_market_reply(
                    &command,
                    &oteryn_session::GatedCommandResult {
                        command_id: 1,
                        status: CommandStatus::Accepted,
                        server_sequence: 1,
                        payload: wire::encode_reply(&reply)
                            .map_err(|error| format!("{error:?}"))?,
                    },
                );
            }
            assert_eq!(play.link.market_panel().definition, 41);
            play.link.market_set_open(false);
            if !play.link.stash_panel().open {
                play.link.open_stash();
            }
            assert!(
                outbox
                    .stash_fixture_request(
                        commands
                            .try_recv()
                            .map_err(|error| format!("reopen Stash: {error}"))?
                    )
                    .is_some()
            );
            outbox.bevy_stash_result(&reply());
            app.update();
        }
        let entity = app
            .world_mut()
            .query::<(Entity, &Row)>()
            .iter(app.world())
            .find_map(|(entity, row)| (row.0 == [7; 16]).then_some(entity))
            .ok_or("apple row missing")?;
        app.world_mut().trigger(PointerClick {
            entity,
            pointer: Pointer::new(
                PointerId::Mouse,
                Location {
                    target: bevy::camera::NormalizedRenderTarget::None {
                        width: 620,
                        height: 400,
                    },
                    position: Vec2::ZERO,
                },
            ),
            button: PointerButton::Secondary,
            hit: bevy::picking::backend::HitData::new(Entity::PLACEHOLDER, 0., None, None),
            duration: std::time::Duration::ZERO,
            count: 1,
        });
        app.update();
        click_label(&mut app, caption)?;
        let PlayCommand::Feature(command) = commands
            .try_recv()
            .map_err(|error| format!("{caption} row action: {error}"))?
        else {
            return Err("expected a stash row command".into());
        };
        assert_eq!(command.capability, stash::CAPABILITY_STASH_ACTIONS_V1);
        assert_eq!(command.kind, stash::COMMAND_TYPE_STASH_ROW_ACTION);
        assert_eq!(
            stash::decode_stash_row_intent(&command.payload)
                .map_err(|error| format!("{error:?}"))?,
            stash::StashRowIntent {
                row: [7; 16],
                action
            },
        );
        let definition = std::num::NonZeroU32::new(42).ok_or("definition")?;
        outbox.bevy_stash_row_reply(
            &command,
            &oteryn_session::GatedCommandResult {
                command_id: 40,
                status: CommandStatus::Accepted,
                server_sequence: 1,
                payload: stash::encode_stash_row_result(definition),
            },
        );
        app.update();
        if action == Market {
            let PlayCommand::Feature(book) = commands
                .try_recv()
                .map_err(|error| format!("item Market query: {error}"))?
            else {
                return Err("expected an item-specific Market query".into());
            };
            use oteryn_session::market_details::{self, Query};
            assert_eq!(book.kind, market_details::COMMAND_TYPE_MARKET_DETAILS);
            assert_eq!(
                market_details::decode_query(&book.payload)
                    .map_err(|error| format!("{error:?}"))?,
                Query::Book {
                    definition: definition.get(),
                    page: 0
                },
            );
            let mut offer = [1; 16];
            offer[6] = 0x70;
            offer[8] = 0x80;
            if cached_market {
                app.update();
            }
            outbox.bevy_market_reply(
                &book,
                &oteryn_session::GatedCommandResult {
                    command_id: 41,
                    status: CommandStatus::Accepted,
                    server_sequence: 2,
                    payload: market_details::encode_reply(&market_details::Reply::Book {
                        definition: definition.get(),
                        page: 0,
                        rows: vec![oteryn_session::market::MarketRow {
                            offer,
                            definition: definition.get(),
                            side: 2,
                            amount: 5,
                            price: 100,
                            state: 1,
                            anonymous: true,
                        }],
                        has_next: false,
                        statistics: market_details::Statistics {
                            definition: definition.get(),
                            as_of_us: 2_592_000_000_000,
                            ..default()
                        },
                    })
                    .map_err(|error| format!("{error:?}"))?,
                },
            );
            let owner = app.world().non_send::<HostOwner>();
            let play = owner.play.as_ref().ok_or("play")?;
            let market = play.link.market_panel();
            assert!(market.open);
            assert_eq!(market.details.items.is_empty(), !cached_market);
            if !cached_market {
                assert_eq!(
                    oteryn_client_ui::market::details::shortcut_book(&market),
                    Some(definition.get())
                );
            }
            assert_eq!(market.rows[0].offer, offer);
            app.update();
            // Draws the first row of the list, as `parts` does once the window has its layout.
            let list = app
                .world_mut()
                .query::<(Entity, &Name)>()
                .iter(app.world())
                .find_map(|(entity, name)| {
                    (name.as_str() == "market.offers.sell").then_some(entity)
                })
                .ok_or("sell offers")?;
            let cell = app.world_mut().spawn(Node::default()).id();
            app.world_mut().trigger(super::super::parts::FillCell {
                list,
                index: 0,
                cell,
            });
            app.world_mut().flush();
            let labels: Vec<_> = app
                .world_mut()
                .query::<&Text>()
                .iter(app.world())
                .map(|text| text.0.as_str())
                .collect();
            assert!(
                labels.contains(&"Sell Offers:"),
                "cached Market: {cached_market}"
            );
            assert!(labels.contains(&"500"), "cached Market: {cached_market}");
            let PlayCommand::Feature(catalogue) = commands
                .try_recv()
                .map_err(|error| format!("Market catalogue query: {error}"))?
            else {
                return Err("expected Market catalogue query".into());
            };
            assert_eq!(catalogue.kind, market_details::COMMAND_TYPE_MARKET_DETAILS);
            assert!(matches!(
                market_details::decode_query(&catalogue.payload),
                Ok(Query::Catalogue { .. })
            ));
        }
        assert!(commands.try_recv().is_err());
    }
    Ok(())
}
