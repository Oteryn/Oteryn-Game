use super::*;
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
    let labels: Vec<_> = app
        .world_mut()
        .query::<&Text>()
        .iter(app.world())
        .map(|t| t.0.clone())
        .collect();
    assert!(
        labels
            .iter()
            .any(|t| t.contains("item.apple") && t.contains("32"))
    );
    assert!(
        labels
            .iter()
            .any(|t| t.contains("item.berry") && t.contains('4'))
    );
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
    assert!(quote(&mut app)?.contains("15 gold"));

    refresh_key(&mut app)?;
    let PlayCommand::Stash(command) = commands.try_recv().map_err(|_| "stash refresh missing")?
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
fn stash_search_filters_rows() -> TestResult {
    let (mut app, mut commands, outbox) = fixture()?;
    while commands.try_recv().is_ok() {}
    for (field, mut text) in app
        .world_mut()
        .query::<(&Field, &mut EditableText)>()
        .iter_mut(app.world_mut())
    {
        *text = EditableText::new(match field {
            Field::Search => "apple",
            Field::Category => "other",
            Field::Trader => "Sam",
        });
    }
    click(&mut app, Kind::Filter)?;
    let PlayCommand::Stash(command) = commands.try_recv()? else {
        return Err("stash command missing".into());
    };
    let (_, filter) = stash::decode_stash_query(&command.payload).map_err(|e| format!("{e:?}"))?;
    let filter = filter.ok_or("filter missing")?;
    assert_eq!(
        (
            filter.search.as_str(),
            filter.category.as_str(),
            filter.trader.as_str()
        ),
        ("apple", "other", "Sam")
    );
    let mut response = reply();
    response.reply.rows.truncate(1);
    outbox.bevy_stash_result(&response);
    app.update();
    assert_eq!(app.world_mut().query::<&Row>().iter(app.world()).count(), 1);
    click(&mut app, Kind::Sort)?;
    let PlayCommand::Stash(command) = commands.try_recv()? else {
        return Err("sort missing".into());
    };
    assert!(
        stash::decode_stash_query(&command.payload)
            .map_err(|e| format!("{e:?}"))?
            .1
            .ok_or("filter")?
            .stock_order
    );
    Ok(())
}
#[test]
fn stash_supply_controls_submit_filters_with_search_and_trader() -> TestResult {
    let (mut app, mut commands, outbox) = fixture()?;
    commands.try_recv()?;
    for (field, mut text) in app
        .world_mut()
        .query::<(&Field, &mut EditableText)>()
        .iter_mut(app.world_mut())
    {
        *text = EditableText::new(match field {
            Field::Search => "apple",
            Field::Category => "rune ",
            Field::Trader => "Sam",
        });
    }
    for (selection, expected) in [
        (SupplySelection::ExcludeDelivery, "rune;!delivery"),
        (
            SupplySelection::ExcludeImbuement,
            "rune;!delivery;!imbuement",
        ),
        (SupplySelection::ExcludeDelivery, "rune;!imbuement"),
        (SupplySelection::Delivery, "delivery;!imbuement"),
        (SupplySelection::ExcludeImbuement, "delivery"),
        (SupplySelection::Imbuement, "imbuement"),
        (SupplySelection::ShowAll, ""),
    ] {
        if matches!(
            selection,
            SupplySelection::ShowAll | SupplySelection::Delivery | SupplySelection::Imbuement
        ) {
            click(&mut app, Kind::SupplyMenu)?;
            let menu = app
                .world_mut()
                .query_filtered::<&Node, With<SupplyMenu>>()
                .single(app.world())?;
            assert_eq!(menu.display, Display::Flex);
        }
        click(&mut app, Kind::Supply(selection))?;
        let PlayCommand::Stash(command) = commands.try_recv()? else {
            return Err("stash browse command missing".into());
        };
        let (intent, filter) =
            stash::decode_stash_query(&command.payload).map_err(|error| format!("{error:?}"))?;
        let filter = filter.ok_or("filter missing")?;
        assert_eq!(intent.page, 0);
        assert_eq!(filter.category, expected);
        assert_eq!(filter.search, "apple");
        assert_eq!(filter.trader, "Sam");
        outbox.bevy_stash_result(&reply());
        app.update();
    }
    Ok(())
}

#[test]
fn stash_amount_dialog_keys() -> TestResult {
    let (mut app, mut commands, _) = fixture()?;
    while commands.try_recv().is_ok() {}
    click(&mut app, Kind::Row(0))?;
    for (key, expected) in [
        (KeyCode::ArrowUp, 11),
        (KeyCode::ArrowUp, 21),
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
    let PlayCommand::Stash(command) = commands.try_recv()? else {
        return Err("withdraw missing".into());
    };
    assert_eq!(
        command.intent.action,
        stash::StashAction::Withdraw {
            row: [7; 16],
            amount: 1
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
    let (mut app, mut commands, _) = fixture()?;
    while commands.try_recv().is_ok() {}
    click(&mut app, Kind::Row(0))?;
    let mut query = app
        .world_mut()
        .query_filtered::<&mut EditableText, With<Quantity>>();
    for mut text in query.iter_mut(app.world_mut()) {
        *text = EditableText::new("999");
    }
    click(&mut app, Kind::Confirm)?;
    let PlayCommand::Stash(command) = commands.try_recv()? else {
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
fn stash_shortcut_requests_data_and_escape_closes() -> TestResult {
    let (mut app, mut commands, _) = fixture()?;
    let PlayCommand::Stash(command) = commands.try_recv()? else {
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
    let (mut app, mut commands, _) = fixture()?;
    while commands.try_recv().is_ok() {}
    click(&mut app, Kind::Row(0))?;
    for key_code in [KeyCode::ArrowUp, KeyCode::ArrowUp, KeyCode::Enter] {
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
    let PlayCommand::Stash(command) = commands.try_recv()? else {
        return Err("withdraw missing".into());
    };
    assert_eq!(
        command.intent.action,
        stash::StashAction::Withdraw {
            row: [7; 16],
            amount: 21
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
    press(&mut app, KeyCode::ArrowUp);
    let text = app
        .world_mut()
        .query_filtered::<&EditableText, With<Quantity>>()
        .single(app.world())?;
    assert_eq!(text.value().to_string(), "11");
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
    widgets::build(
        &mut commands,
        app.world().resource::<Skins>(),
        &State::default(),
        &panel,
        &mut InputFocus::default(),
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
    let (mut app, mut commands, _) = fixture()?;
    while commands.try_recv().is_ok() {}
    click(&mut app, Kind::Row(0))?;
    for (key, expected) in [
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
    let PlayCommand::Stash(command) = commands.try_recv()? else {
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

#[test]
fn reverse_button_requests_opposite_name_and_quantity_orders() -> TestResult {
    let (mut app, mut commands, outbox) = fixture()?;
    commands.try_recv()?;
    for stock in [false, true] {
        if stock {
            click(&mut app, Kind::Sort)?;
            commands.try_recv()?;
            outbox.bevy_stash_result(&reply());
            app.update();
        }
        click(&mut app, Kind::Reverse)?;
        let PlayCommand::Stash(command) = commands.try_recv()? else {
            return Err("browse".into());
        };
        assert_eq!(command.intent.page, 0);
        let panel = app
            .world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .stash_panel();
        assert!(panel.reverse);
        assert_eq!(panel.sort == oteryn_client_ui::stash::Sort::Stock, stock);
        outbox.bevy_stash_result(&reply());
        app.update();
        click(&mut app, Kind::Reverse)?;
        commands.try_recv()?;
        outbox.bevy_stash_result(&reply());
        app.update();
    }
    Ok(())
}

fn click_label(app: &mut App, caption: &str) -> TestResult {
    let entity = app
        .world_mut()
        .query::<(&Text, &ChildOf)>()
        .iter(app.world())
        .find_map(|(text, parent)| {
            let entity = parent.parent();
            (text.0 == caption && app.world().get::<Control>(entity).is_some()).then_some(entity)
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
    for (caption, action, cached_market) in [
        ("Market", stash::StashRowAction::Market, false),
        ("Market", stash::StashRowAction::Market, true),
        ("Loot add", stash::StashRowAction::LootAdd, false),
        ("Loot remove", stash::StashRowAction::LootRemove, false),
    ] {
        let (mut app, mut commands, outbox) =
            fixture_with_market(action == stash::StashRowAction::Market)?;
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
            assert!(matches!(
                commands
                    .try_recv()
                    .map_err(|error| format!("reopen Stash: {error}"))?,
                PlayCommand::Stash(_)
            ));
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
        assert_eq!(app.world().resource::<State>().row_menu, Some([7; 16]));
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
        if action == stash::StashRowAction::Market {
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
            let labels: Vec<_> = app
                .world_mut()
                .query::<&Text>()
                .iter(app.world())
                .map(|text| text.0.as_str())
                .collect();
            assert!(
                labels.contains(&"Sell Offers"),
                "cached Market: {cached_market}"
            );
            assert!(labels.contains(&"500"), "cached Market: {cached_market}");
            if cached_market {
                assert!(commands.try_recv().is_err());
                continue;
            }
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

#[test]
fn stash_carried_controls_send_quantity_matching_and_contents() -> TestResult {
    let source = std::num::NonZeroU64::MIN;
    for (button, backpack, expected) in [
        (
            "Stow quantity",
            false,
            stash::StashAction::StowQuantity {
                handle: source,
                amount: 2,
            },
        ),
        (
            "Stow all matching",
            false,
            stash::StashAction::StowMatching(source),
        ),
        (
            "Stow contents",
            true,
            stash::StashAction::StowContents(source),
        ),
    ] {
        let (mut app, mut commands, outbox) = fixture()?;
        outbox.bevy_stash_actions_selected();
        outbox.bevy_stash_carried(source, backpack);
        app.update();
        while commands.try_recv().is_ok() {}
        click(&mut app, Kind::Stow(0))?;
        assert!(commands.try_recv().is_err());
        click_label(&mut app, button)?;
        if !backpack && button == "Stow quantity" {
            press(&mut app, KeyCode::ArrowRight);
            click(&mut app, Kind::Confirm)?;
        }
        let PlayCommand::Stash(command) = commands.try_recv()? else {
            return Err("expected a command 79 stash request".into());
        };
        assert_eq!(command.intent.action, expected);
    }
    Ok(())
}

#[test]
fn stash_previews_whole_container_and_confirms_the_displayed_quote() -> TestResult {
    use oteryn_protocol_oteryn::container_batch::{self, Reply, Request};

    let source = std::num::NonZeroU64::MIN;
    let preview = std::num::NonZeroU64::new(97).ok_or("preview id")?;
    let (mut app, mut commands, outbox) = fixture()?;
    outbox.bevy_stash_container_selected();
    outbox.bevy_stash_carried(source, true);
    app.update();
    while commands.try_recv().is_ok() {}

    click(&mut app, Kind::Stow(0))?;
    click_label(&mut app, "Preview whole container")?;
    let PlayCommand::Feature(command) = commands.try_recv()? else {
        return Err("expected a container preview request".into());
    };
    assert_eq!(
        command.capability,
        container_batch::CAPABILITY_STASH_CONTAINER_V1
    );
    assert_eq!(command.kind, container_batch::COMMAND_TYPE_STASH_CONTAINER);
    assert_eq!(
        Request::decode(&command.payload),
        Some(Request::Preview {
            source,
            recursive: true
        })
    );
    assert!(commands.try_recv().is_err());
    outbox.bevy_stash_container_reply(
        &command,
        &oteryn_session::GatedCommandResult {
            command_id: preview.get(),
            status: CommandStatus::Accepted,
            server_sequence: 1,
            payload: Reply::Preview(23).encode().to_vec(),
        },
    );
    app.update();
    assert!(
        app.world_mut()
            .query::<&Text>()
            .iter(app.world())
            .any(|text| text.0 == "Stow 23 objects from this container?")
    );
    assert!(commands.try_recv().is_err());
    click_label(&mut app, "Confirm stow")?;
    let PlayCommand::Feature(command) = commands.try_recv()? else {
        return Err("expected a container confirmation request".into());
    };
    assert_eq!(
        Request::decode(&command.payload),
        Some(Request::Confirm { preview })
    );
    outbox.bevy_stash_container_reply(
        &command,
        &oteryn_session::GatedCommandResult {
            command_id: preview.get() + 1,
            status: CommandStatus::Accepted,
            server_sequence: 2,
            payload: Reply::Committed(23).encode().to_vec(),
        },
    );
    app.update();
    let PlayCommand::Stash(command) = commands.try_recv()? else {
        return Err("expected to refresh the stash after commit".into());
    };
    assert_eq!(command.intent.action, stash::StashAction::Browse);
    assert!(commands.try_recv().is_err());
    Ok(())
}
