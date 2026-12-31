use super::*;
use crate::bevy_shell::ui::window_layout::{self, WindowLayer, WindowStack};
use crate::combat_input::PlayCommand;
use bevy::input_focus::{FocusCause, InputFocus};
use bevy::picking::{
    backend::HitData,
    events::{Pointer, PointerClick},
    pointer::{Location, PointerButton, PointerId},
};
use oteryn_client_runtime::market::market_details as market;
use oteryn_session::{CommandStatus, GatedCommandResult};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn shortcut_app(link: crate::play::PlayLink) -> TestResult<App> {
    task_board_app_with(link, |app| {
        app.world_mut().non_send_mut::<HostOwner>().phase =
            crate::bevy_shell::owner::Phase::Playing;
        app.init_resource::<InputFocus>()
            .init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<bevy::input::mouse::AccumulatedMouseScroll>()
            .init_resource::<UiScale>()
            .configure_sets(
                PostUpdate,
                bevy::ui::UiSystems::Layout.before(bevy::ui::UiSystems::Stack),
            );
        window_layout::install(app);
        super::super::super::market::install(app);
        super::super::super::cyclopedia_map::install(app);
    })
}

fn click(app: &mut App, label: &str, button: PointerButton) -> TestResult {
    let entity = app
        .world_mut()
        .query::<(Entity, AnyOf<(&Text, &Name)>)>()
        .iter(app.world())
        .find_map(|(entity, (text, name))| {
            let row = text.map(|text| text.0.as_str()).or(name.map(Name::as_str));
            row.is_some_and(|row| row.starts_with(label))
                .then_some(entity)
        })
        .ok_or("Task Board row")?;
    app.world_mut().trigger(PointerClick {
        entity,
        pointer: Pointer::new(
            PointerId::Mouse,
            Location {
                target: bevy::camera::NormalizedRenderTarget::None {
                    width: 100,
                    height: 100,
                },
                position: Vec2::ZERO,
            },
        ),
        button,
        hit: HitData::new(Entity::PLACEHOLDER, 0., None, None),
        duration: std::time::Duration::ZERO,
        count: 1,
    });
    app.world_mut().flush();
    if button == PointerButton::Secondary && label.starts_with("Item") {
        assert!(
            window_menu(app).is_none(),
            "the menu of the window opened as well on {}",
            path(app, entity)
        );
        choose(app, "Show in Market")?;
        // The closed menu fences the window below until its frame ends.
        app.update();
    }
    Ok(())
}

/// The names from this node up to its window, to tell where a failed click went.
fn path(app: &App, entity: Entity) -> String {
    let world = app.world();
    let mut names = Vec::new();
    let mut at = Some(entity);
    while let Some(entity) = at {
        names.push(format!(
            "{:?}/{:?}/{}",
            world.get::<Name>(entity),
            world.get::<Text>(entity).map(|text| &text.0),
            world.get::<window_layout::ContentMenu>(entity).is_some()
        ));
        at = world.get::<ChildOf>(entity).map(ChildOf::parent);
    }
    names.join(" in ")
}

/// The layer with the menu of the window itself, which another part of the window opens.
fn window_menu(app: &mut App) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(&Name, &ChildOf)>()
        .iter(world)
        .find_map(|(name, parent)| (name.as_str() == "window.menu").then_some(parent.parent()))
}

/// Chooses a line of the row's menu.
fn choose(app: &mut App, caption: &str) -> TestResult {
    let world = app.world_mut();
    let text = world
        .query::<(Entity, &Text)>()
        .iter(world)
        .find_map(|(entity, text)| (text.0 == caption).then_some(entity))
        .ok_or("menu line")?;
    let mut line = Some(text);
    while let Some(entity) = line {
        if world.get::<bevy::ui_widgets::Button>(entity).is_some() {
            world.trigger(Activate { entity });
            world.flush();
            return Ok(());
        }
        line = world.get::<ChildOf>(entity).map(ChildOf::parent);
    }
    Err("menu button".into())
}

#[test]
fn taskboard_secondary_click_opens_a_confirmed_delivery_market_book()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::bevy_shell::ui::{Control, toolbar::open_toolbar};

    let mut value = panel();
    value.open_weekly = true;
    value.daily_bounty_selected = true;
    value.weekly.as_mut().ok_or("weekly")?.weekly.deliveries = [7, 42]
        .map(|item| DeliveryTask {
            item,
            required: 2,
            current: 0,
            delivered: false,
        })
        .into();
    value.open = true;
    let (link, mut commands, outbox) = crate::play::play_channel();
    link.use_shared_frontend();
    outbox.bevy_task_board_fixture(value.clone());
    outbox.bevy_market_initialize(true);
    let mut app = shortcut_app(link)?;
    let market_panel = |app: &App| -> Result<_, Box<dyn std::error::Error>> {
        Ok(app
            .world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .market_panel())
    };

    let link_stash_close = |app: &App| -> Result<(), Box<dyn std::error::Error>> {
        let link = &app
            .world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link;
        assert!(link.stash_panel().open);
        link.stash_close();
        Ok(())
    };

    click(&mut app, "Item 42:", PointerButton::Primary)?;
    click(&mut app, "Kill XP:", PointerButton::Secondary)?;
    if let Some(menu) = window_menu(&mut app) {
        app.world_mut().despawn(menu);
        app.update();
    }
    assert!(commands.try_recv().is_err());

    let book = market::Reply::Book {
        definition: 42,
        page: 0,
        rows: vec![oteryn_client_runtime::market::market::MarketRow {
            offer: [1, 1, 1, 1, 1, 1, 0x70, 1, 0x80, 1, 1, 1, 1, 1, 1, 1],
            definition: 42,
            side: 2,
            amount: 3,
            price: 99,
            state: 1,
            anonymous: false,
        }],
        statistics: market::Statistics {
            definition: 42,
            as_of_us: 2_592_000_000_000,
            ..default()
        },
        has_next: false,
    };
    outbox.bevy_stash_initialize(true);
    enum Navigation {
        Stay,
        Stash,
        VisitStash,
        ReopenBoard,
        LeaveWeekly,
        ReplyBeforeBounty,
        ReplyBeforeStash,
        ReplyBeforeMap,
        ReplyBeforeReopenBoard,
        OtherWindow,
        ExplicitMarket,
    }
    for (definition, reply, navigation, expected_open, feedback) in [
        (
            7,
            market::Reply::Refused { code: 11 },
            Navigation::Stay,
            false,
            Some("Market refused: no depot locker"),
        ),
        (
            7,
            market::Reply::Refused { code: 14 },
            Navigation::Stay,
            false,
            Some("Market refused: item is not marketable"),
        ),
        (42, book.clone(), Navigation::Stash, false, None),
        (42, book.clone(), Navigation::VisitStash, false, None),
        (42, book.clone(), Navigation::ReopenBoard, false, None),
        (42, book.clone(), Navigation::LeaveWeekly, false, None),
        (42, book.clone(), Navigation::ReplyBeforeBounty, false, None),
        (42, book.clone(), Navigation::ReplyBeforeStash, false, None),
        (42, book.clone(), Navigation::ReplyBeforeMap, false, None),
        (
            42,
            book.clone(),
            Navigation::ReplyBeforeReopenBoard,
            false,
            None,
        ),
        (42, book.clone(), Navigation::OtherWindow, false, None),
        (42, book.clone(), Navigation::ExplicitMarket, false, None),
        (42, book, Navigation::Stay, true, None),
    ] {
        let front = app
            .world()
            .resource::<WindowStack>()
            .front()
            .ok_or("Task Board window")?;
        assert_eq!(
            app.world().get::<WindowLayer>(front).map(|layer| layer.0),
            Some("task_board")
        );
        click(
            &mut app,
            &format!("Item {definition}:"),
            PointerButton::Secondary,
        )?;
        let PlayCommand::Feature(command) = commands.try_recv()? else {
            return Err("expected a Market projection request".into());
        };
        assert_eq!(
            command.capability,
            oteryn_session::market::CAPABILITY_MARKET_V1
        );
        assert_eq!(command.kind, market::COMMAND_TYPE_MARKET_DETAILS);
        assert_eq!(
            market::decode_query(&command.payload).map_err(|error| format!("{error:?}"))?,
            market::Query::Book {
                definition,
                page: 0
            },
        );
        let before = market_panel(&app)?;
        assert!(!before.open);
        let reply_first = matches!(
            navigation,
            Navigation::ReplyBeforeBounty
                | Navigation::ReplyBeforeStash
                | Navigation::ReplyBeforeMap
                | Navigation::ReplyBeforeReopenBoard
        );
        let result = GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status: CommandStatus::Accepted,
            payload: market::encode_reply(&reply).map_err(|error| format!("{error:?}"))?,
        };
        let deliver_reply = || outbox.bevy_market_reply(&command, &result);
        if reply_first {
            deliver_reply();
            assert!(
                !market_panel(&app)?.open,
                "Book reply must await presentation"
            );
        }
        let link = &app
            .world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link;
        match navigation {
            Navigation::Stay => {}
            Navigation::Stash | Navigation::VisitStash | Navigation::ReplyBeforeStash => {
                let already_pending = link.stash_panel().pending;
                link.open_stash();
                if !already_pending {
                    assert!(outbox.stash_fixture_request(commands.try_recv()?).is_some());
                }
                if matches!(navigation, Navigation::VisitStash) {
                    link.stash_close();
                }
            }
            Navigation::ReplyBeforeReopenBoard => {
                link.task_board_set_open(false);
                link.open_task_board_tab(true);
                assert!(matches!(commands.try_recv()?, PlayCommand::Feature(_)));
                outbox.bevy_task_board_fixture(value.clone());
            }
            Navigation::ReplyBeforeMap => {
                assert!(open_toolbar(
                    &mut app.world_mut().non_send_mut::<HostOwner>(),
                    Control::CyclopediaMap,
                ));
            }
            Navigation::ReopenBoard => {
                link.task_board_set_open(false);
                app.update();
                let link = &app
                    .world()
                    .non_send::<HostOwner>()
                    .play
                    .as_ref()
                    .ok_or("play")?
                    .link;
                link.open_task_board_tab(true);
                assert!(matches!(commands.try_recv()?, PlayCommand::Feature(_)));
                outbox.bevy_task_board_fixture(value.clone());
                app.update();
            }
            Navigation::OtherWindow | Navigation::ExplicitMarket => {
                let other = app
                    .world_mut()
                    .spawn((WindowLayer("other"), GameModal, Node::default()))
                    .id();
                app.world_mut()
                    .resource_mut::<InputFocus>()
                    .set(other, FocusCause::Navigated);
                app.update();
                assert_eq!(app.world().resource::<WindowStack>().front(), Some(other));
                assert_eq!(app.world().resource::<InputFocus>().get(), Some(other));
            }
            Navigation::ReplyBeforeBounty => {
                let world = app.world_mut();
                let entity = world
                    .query::<(Entity, &Action)>()
                    .iter(world)
                    .find_map(|(entity, action)| {
                        matches!(action.kind, Kind::Tab(Tab::Bounty)).then_some(entity)
                    })
                    .ok_or("Bounty tab")?;
                world.trigger(Activate { entity });
            }
            Navigation::LeaveWeekly => {
                extra_click(&mut app, |kind| matches!(kind, Kind::Tab(Tab::Bounty)))?;
                extra_click(&mut app, |kind| matches!(kind, Kind::Tab(Tab::Weekly)))?;
            }
        }
        if matches!(
            navigation,
            Navigation::VisitStash | Navigation::ReopenBoard | Navigation::LeaveWeekly
        ) {
            click(&mut app, "Item 42:", PointerButton::Secondary)?;
            assert!(
                commands.try_recv().is_err(),
                "the abandoned request is still in flight"
            );
        }
        let focused = app.world().resource::<InputFocus>().get();
        let active = app.world().resource::<WindowStack>().front();
        let active_id = active
            .and_then(|entity| app.world().get::<WindowLayer>(entity))
            .map(|layer| layer.0);
        if !reply_first {
            deliver_reply();
        }
        let after = market_panel(&app)?;
        assert_eq!(
            after, before,
            "reply must leave Market intact before projection"
        );
        if matches!(navigation, Navigation::Stash) {
            link_stash_close(&app)?;
        }
        if matches!(navigation, Navigation::ExplicitMarket) {
            assert!(open_toolbar(
                &mut app.world_mut().non_send_mut::<HostOwner>(),
                Control::Market,
            ));
            app.update();
            assert!(market_panel(&app)?.open);
            let link = &app
                .world()
                .non_send::<HostOwner>()
                .play
                .as_ref()
                .ok_or("play")?
                .link;
            link.market_set_open(false);
            app.world_mut().despawn(active.ok_or("active window")?);
            app.update();
            let PlayCommand::Feature(catalogue) = commands.try_recv()? else {
                return Err("expected Market catalogue bootstrap".into());
            };
            assert!(matches!(
                market::decode_query(&catalogue.payload).map_err(|error| format!("{error:?}"))?,
                market::Query::Catalogue { .. }
            ));
            let reply = market::Reply::Catalogue {
                items: vec![],
                categories: vec![],
                page: 0,
                has_next: false,
            };
            outbox.bevy_market_reply(
                &catalogue,
                &GatedCommandResult {
                    command_id: 2,
                    server_sequence: 2,
                    status: CommandStatus::Accepted,
                    payload: market::encode_reply(&reply).map_err(|error| format!("{error:?}"))?,
                },
            );
            continue;
        }
        app.update();
        assert_eq!(market_panel(&app)?.open, expected_open);
        if matches!(navigation, Navigation::Stay) && expected_open {
            let focused = app
                .world()
                .resource::<InputFocus>()
                .get()
                .ok_or("Market focus")?;
            assert_eq!(
                app.world().get::<WindowLayer>(focused).map(|layer| layer.0),
                Some("market")
            );
            assert_eq!(app.world().resource::<WindowStack>().front(), Some(focused));
        } else if reply_first {
            let focused = app.world().resource::<InputFocus>().get();
            assert_ne!(
                focused
                    .and_then(|entity| app.world().get::<WindowLayer>(entity))
                    .map(|layer| layer.0),
                Some("market"),
                "navigation after reply must retain focus"
            );
            assert!(!market_panel(&app)?.open);
            match navigation {
                Navigation::ReplyBeforeBounty => {
                    let state = app.world().resource::<State>();
                    assert!(state.tab == Tab::Bounty);
                    extra_click(&mut app, |kind| matches!(kind, Kind::Tab(Tab::Weekly)))?;
                }
                Navigation::ReplyBeforeStash => link_stash_close(&app)?,
                Navigation::ReplyBeforeMap => {
                    let front = app
                        .world()
                        .resource::<WindowStack>()
                        .front()
                        .ok_or("Map window")?;
                    assert_eq!(
                        app.world().get::<WindowLayer>(front).map(|layer| layer.0),
                        Some("cyclopedia_map")
                    );
                    app.world()
                        .non_send::<HostOwner>()
                        .play
                        .as_ref()
                        .ok_or("play")?
                        .link
                        .cyclopedia_atlas_close();
                }
                _ => {}
            }
            app.update();
        } else {
            assert_eq!(app.world().resource::<InputFocus>().get(), focused);
            let front = app.world().resource::<WindowStack>().front();
            assert_eq!(
                front
                    .and_then(|entity| app.world().get::<WindowLayer>(entity))
                    .map(|layer| layer.0),
                active_id
            );
        }
        if matches!(navigation, Navigation::OtherWindow) {
            let retained = market_panel(&app)?;
            assert!(!retained.open);
            assert_eq!(retained, before);
            app.world_mut().despawn(active.ok_or("active window")?);
            app.update();
        }
        let texts = app
            .world_mut()
            .query::<&Text>()
            .iter(app.world())
            .map(|text| text.0.as_str())
            .collect::<Vec<_>>();
        for message in [
            "Market refused: no depot locker",
            "Market refused: item is not marketable",
        ] {
            assert_eq!(texts.contains(&message), feedback == Some(message));
        }
    }
    let market = market_panel(&app)?;
    assert_eq!(market.definition, 42);
    assert_eq!(market.rows.len(), 1);
    assert_eq!(market.rows[0].definition, 42);
    assert_eq!(market.view, oteryn_client_ui::market::MarketView::Browse);
    assert!(
        market.details.items.is_empty(),
        "opening works with a cold Market catalogue"
    );

    let PlayCommand::Feature(catalogue) = commands.try_recv()? else {
        return Err("expected Market catalogue bootstrap".into());
    };
    assert!(matches!(
        market::decode_query(&catalogue.payload).map_err(|error| format!("{error:?}"))?,
        market::Query::Catalogue { .. }
    ));

    value.daily_bounty_selected = false;
    outbox.bevy_task_board_fixture(value);
    app.update();
    assert!(
        click(&mut app, "Item 42:", PointerButton::Secondary)
            .is_err_and(|error| error.to_string() == "menu line"),
        "legacy donor IDs offer no menu"
    );
    assert!(
        commands.try_recv().is_err(),
        "legacy donor IDs cannot open Market books"
    );
    Ok(())
}

#[test]
fn taskboard_delivery_shortcut_cancellation_preserves_market() -> TestResult {
    use crate::bevy_shell::ui::{Control, toolbar::open_toolbar};
    use oteryn_client_runtime::market::{
        MarketResponse,
        market::{MarketReply, MarketRow},
    };
    use oteryn_client_ui::market::{Intent, MarketView};

    #[derive(Clone, Copy, Debug)]
    enum Cancel {
        Bounty,
        CloseBoard,
        ReopenBoard,
        Stash,
        Map,
        WindowFallback,
        Explicit,
    }
    fn link(app: &App) -> TestResult<&crate::play::PlayLink> {
        Ok(&app
            .world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link)
    }
    fn layer(app: &mut App, name: &str) -> TestResult<Entity> {
        let world = app.world_mut();
        world
            .query::<(Entity, &WindowLayer)>()
            .iter(world)
            .find_map(|(entity, layer)| (layer.0 == name).then_some(entity))
            .ok_or_else(|| format!("missing {name} window").into())
    }
    let row = MarketRow {
        offer: [1, 1, 1, 1, 1, 1, 0x70, 1, 0x80, 1, 1, 1, 1, 1, 1, 1],
        definition: 7,
        side: 2,
        amount: 3,
        price: 99,
        state: 1,
        anonymous: false,
    };
    let result = |reply| -> TestResult<GatedCommandResult> {
        Ok(GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status: CommandStatus::Accepted,
            payload: market::encode_reply(&reply).map_err(|error| format!("{error:?}"))?,
        })
    };
    let book = result(market::Reply::Book {
        definition: 42,
        page: 0,
        rows: vec![MarketRow {
            definition: 42,
            ..row.clone()
        }],
        statistics: market::Statistics {
            definition: 42,
            as_of_us: 2_592_000_000_000,
            ..default()
        },
        has_next: true,
    })?;
    let catalogue = result(market::Reply::Catalogue {
        items: vec![],
        categories: vec![],
        page: 0,
        has_next: false,
    })?;
    for open in [false, true] {
        for reply_first in [true, false] {
            for cancel in [
                Cancel::Bounty,
                Cancel::CloseBoard,
                Cancel::ReopenBoard,
                Cancel::Stash,
                Cancel::Map,
                Cancel::WindowFallback,
                Cancel::Explicit,
            ] {
                let case = format!("{cancel:?}, open={open}, reply_first={reply_first}");
                let (play, mut commands, outbox) = crate::play::play_channel();
                play.use_shared_frontend();
                let mut board = panel();
                board.open = true;
                board.open_weekly = true;
                board.daily_bounty_selected = true;
                board
                    .weekly
                    .as_mut()
                    .ok_or("weekly board")?
                    .weekly
                    .deliveries = vec![DeliveryTask {
                    item: 42,
                    required: 2,
                    current: 0,
                    delivered: false,
                }];
                outbox.bevy_task_board_fixture(board);
                outbox.bevy_stash_initialize(true);
                outbox.bevy_market_initialize(true);
                let mut app = shortcut_app(play)?;
                link(&app)?.market_request(Intent::OwnOffers);
                let PlayCommand::Market(own) = commands.try_recv()? else {
                    return Err("expected My Offers request".into());
                };
                let reply_own = |action| {
                    outbox.bevy_market_response(&MarketResponse {
                        status: CommandStatus::Accepted,
                        reply: Some(MarketReply {
                            action,
                            code: 1,
                            offer: [0; 16],
                            rows: vec![row.clone()],
                        }),
                    })
                };
                reply_own(own.0.action);
                if open {
                    link(&app)?.market_set_open(true);
                    app.update();
                    while let Ok(command) = commands.try_recv() {
                        match command {
                            PlayCommand::Market(own) => reply_own(own.0.action),
                            PlayCommand::Feature(query)
                                if query.kind == market::COMMAND_TYPE_MARKET_DETAILS =>
                            {
                                outbox.bevy_market_reply(&query, &catalogue);
                            }
                            other => {
                                return Err(
                                    format!("unexpected Market setup command {other:?}").into()
                                );
                            }
                        }
                    }
                }
                link(&app)?.market_select_offer(0);
                let board_window = layer(&mut app, "task_board")?;
                app.world_mut()
                    .resource_mut::<InputFocus>()
                    .set(board_window, FocusCause::Navigated);
                app.update();

                let before = link(&app)?.market_panel();
                assert_eq!(before.open, open, "{case}");
                assert_eq!(before.view, MarketView::Own, "{case}");
                assert_eq!(before.rows.as_slice(), std::slice::from_ref(&row), "{case}");
                assert_eq!(before.selected_offer, Some(row.offer), "{case}");
                assert_eq!(
                    app.world().resource::<WindowStack>().front(),
                    Some(board_window),
                    "{case}"
                );
                click(&mut app, "Item 42:", PointerButton::Secondary)?;
                let PlayCommand::Feature(command) = commands.try_recv()? else {
                    return Err("expected delivery Book query".into());
                };
                assert_eq!(
                    market::decode_query(&command.payload).map_err(|error| format!("{error:?}"))?,
                    market::Query::Book {
                        definition: 42,
                        page: 0
                    }
                );
                assert_eq!(link(&app)?.market_panel(), before, "{case}");
                if reply_first {
                    outbox.bevy_market_reply(&command, &book);
                    assert_eq!(link(&app)?.market_panel(), before, "{case}");
                    assert_eq!(
                        app.world().resource::<InputFocus>().get(),
                        Some(board_window),
                        "{case}"
                    );
                }

                match cancel {
                    Cancel::Bounty => {
                        extra_click(&mut app, |kind| matches!(kind, Kind::Tab(Tab::Bounty)))?
                    }
                    Cancel::CloseBoard => link(&app)?.task_board_set_open(false),
                    Cancel::ReopenBoard => link(&app)?.open_task_board_tab(true),
                    Cancel::Stash => link(&app)?.open_stash(),
                    Cancel::Map => assert!(open_toolbar(
                        &mut app.world_mut().non_send_mut::<HostOwner>(),
                        Control::CyclopediaMap,
                    )),
                    Cancel::WindowFallback => {
                        let other = app
                            .world_mut()
                            .spawn((WindowLayer("other"), GameModal, Node::default()))
                            .id();
                        app.world_mut()
                            .resource_mut::<InputFocus>()
                            .set(other, FocusCause::Navigated);
                    }
                    Cancel::Explicit => link(&app)?.market_cancel_open_book(),
                }
                app.update();
                assert_eq!(link(&app)?.market_panel(), before, "{case}");
                let market_window = layer(&mut app, "market")?;
                assert_ne!(
                    app.world().resource::<InputFocus>().get(),
                    Some(market_window),
                    "{case}"
                );
                if matches!(cancel, Cancel::Map) {
                    let map = layer(&mut app, "cyclopedia_map")?;
                    assert_ne!(
                        app.world().get::<Node>(map).ok_or("Map node")?.display,
                        Display::None
                    );
                    app.world_mut()
                        .resource_mut::<InputFocus>()
                        .set(map, FocusCause::Navigated);
                    app.update();
                }
                let focus = app.world().resource::<InputFocus>().get();
                let front = app.world().resource::<WindowStack>().front();
                if !reply_first {
                    outbox.bevy_market_reply(&command, &book);
                }
                app.update();
                assert_eq!(link(&app)?.market_panel(), before, "{case}");
                assert_eq!(app.world().resource::<InputFocus>().get(), focus, "{case}");
                assert_eq!(
                    app.world().resource::<WindowStack>().front(),
                    front,
                    "{case}"
                );
                if matches!(cancel, Cancel::Map) {
                    assert_eq!(front, Some(layer(&mut app, "cyclopedia_map")?), "{case}");
                } else if matches!(cancel, Cancel::WindowFallback) {
                    assert_eq!(focus, Some(layer(&mut app, "other")?), "{case}");
                }
            }
        }
    }
    Ok(())
}

pub(in crate::bevy_shell::game_ui) fn click_delivery_market_fixture(
    app: &mut App,
    outbox: &crate::play::Outbox,
) -> TestResult {
    let panel = TaskBoardPanel {
        selected: true,
        open: true,
        open_weekly: true,
        ..default()
    };
    outbox.bevy_task_board_fixture(panel.clone());
    let generation = app.world().non_send::<HostOwner>().generation();
    let state = State {
        generation,
        seen: Some(panel.clone()),
        tab: Tab::Weekly,
        ..default()
    };
    app.init_resource::<super::super::super::market::shortcut::ShortcutFocus>();
    let world = app.world_mut();
    let row = world.spawn(Text::new("Item 42:")).id();
    super::super::delivery_market::attach(&mut world.commands(), row, &state, Some(42), &panel);
    world.flush();
    world.insert_resource(state);
    click(app, "Item 42:", PointerButton::Secondary)
}
