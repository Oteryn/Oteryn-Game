use super::*;
use crate::{
    bevy_shell::ui::{Control, toolbar::open_toolbar},
    play::{PlayLink, feature_0098_quick_loot::view::QuickLootControl},
};
use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};

#[path = "crv10_tests.rs"]
mod crv10_tests;

fn link(app: &App) -> Result<&PlayLink, Box<dyn std::error::Error>> {
    Ok(&app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link)
}

fn show_tab(app: &mut App, page: Page) {
    let mut state = app.world_mut().resource_mut::<State>();
    state.page = page;
    state.dirty = true;
    app.update();
}

fn accept(outbox: &Outbox, page: &browse::Page) -> ResultTest {
    reply(
        outbox,
        page.encode().map_err(|error| format!("{error:?}"))?,
        CommandStatus::Accepted,
    );
    Ok(())
}

fn query(rx: &mut Receiver) -> Result<browse::Query, Box<dyn std::error::Error>> {
    let request = command(rx)?;
    assert_eq!(request.command_type, browse::COMMAND_TYPE);
    browse::Query::decode(&request.payload).map_err(|error| format!("{error:?}").into())
}

#[test]
fn store_reopens_during_checkout_refresh_without_extra_load_or_clearing_products() -> ResultTest {
    for entry in ["toolbar", "hotkey", "Prey"] {
        let (play, mut rx, outbox) = play_channel();
        outbox.bevy_store_home_initialize();
        play.store_browse("featured", "", 0, 0);
        query(&mut rx)?;
        accept(&outbox, &page(250))?;
        let mut app = store_app(App::new(), play)?;
        let displayed = link(&app)?.store_panel().browser.page;
        start_checkout_refresh(link(&app)?, &mut rx)?;
        link(&app)?.store_set_open(false);
        app.update();
        match entry {
            "toolbar" => assert!(open_toolbar(
                &mut app.world_mut().non_send_mut::<HostOwner>(),
                Control::Shortcut("store"),
            )),
            "hotkey" => app.world_mut().non_send_mut::<HostOwner>().route_input(
                &[NormalizedInputEvent::Key {
                    code: KeyCode::new(22)?,
                    state: ButtonState::Pressed,
                    modifiers: Modifiers::one(Modifier::Control).with(Modifier::Shift),
                    repeat: false,
                }],
                false,
            ),
            _ => open_from_prey(&mut app, &mut rx, &outbox)?,
        }
        app.update();
        let panel = link(&app)?.store_panel();
        assert!(panel.pending, "{entry}");
        assert!(panel.open, "{entry}");
        assert_eq!(panel.browser.page, displayed, "{entry}");
        assert!(text(&mut app).contains("Test product"), "{entry}");
        assert!(rx.try_recv().is_err(), "{entry}");

        // A deferred reopen must not turn into a Home load when checkout finishes.
        reply(&outbox, Vec::new(), CommandStatus::Rejected);
        app.update();
        let panel = link(&app)?.store_panel();
        assert!(!panel.pending, "{entry}");
        assert_eq!(panel.browser.page, displayed, "{entry}");
        assert!(text(&mut app).contains("Test product"), "{entry}");
        assert!(rx.try_recv().is_err(), "{entry}");
    }
    Ok(())
}

#[test]
fn store_shortcut_reply_before_open_does_not_trigger_default_load() -> ResultTest {
    let mut unexpected = Vec::new();
    for entry in ["Cyclopedia", "toolbar", "hotkey", "History", "Prey"] {
        let (play, mut rx, outbox) = play_channel();
        outbox.bevy_store_home_initialize();
        let mut app = store_app(App::new(), play)?;
        if entry != "Cyclopedia" {
            start_checkout_refresh(link(&app)?, &mut rx)?;
        }
        let received = page(321);
        // Cyclopedia issues its own Browse. The other entries reuse the
        // pending checkout refresh. Inject the reply before marking either open.
        outbox.bevy_store_open_reply(ServerMechanicResponse {
            command_id: 1,
            server_sequence: 1,
            status: CommandStatus::Accepted,
            payload: received.encode().map_err(|error| format!("{error:?}"))?,
        });
        match entry {
            "Cyclopedia" => {
                link(&app)?.store_open_cyclopedia_xp_boost();
                assert_eq!(query(&mut rx)?.search, "XP Boost");
            }
            "toolbar" => assert!(open_toolbar(
                &mut app.world_mut().non_send_mut::<HostOwner>(),
                Control::Shortcut("store"),
            )),
            "Prey" => open_from_prey(&mut app, &mut rx, &outbox)?,
            _ => {
                let (code, modifier) = if entry == "History" {
                    (11, Modifier::Alt)
                } else {
                    (22, Modifier::Shift)
                };
                app.world_mut().non_send_mut::<HostOwner>().route_input(
                    &[NormalizedInputEvent::Key {
                        code: KeyCode::new(code)?,
                        state: ButtonState::Pressed,
                        modifiers: Modifiers::one(Modifier::Control).with(modifier),
                        repeat: false,
                    }],
                    false,
                );
            }
        }
        app.update();
        let panel = link(&app)?.store_panel();
        assert!(panel.open, "{entry}");
        let expected_tab = if entry == "History" {
            Page::History
        } else {
            Page::Products
        };
        assert!(
            app.world().resource::<State>().page == expected_tab,
            "{entry}"
        );
        let commands: Vec<_> = std::iter::from_fn(|| rx.try_recv().ok()).collect();
        let expected = if entry == "History" { &[501][..] } else { &[] };
        let mut actual = Vec::new();
        for command in commands {
            let PlayCommand::ServerMechanic(command) = command else {
                return Err(format!("unexpected command: {command:?}").into());
            };
            actual.push(command.command_type);
        }
        if panel.pending || panel.browser.page.as_ref() != Some(&received) || actual != expected {
            unexpected.push((entry, actual, panel.pending, panel.browser.page.is_some()));
        }
    }
    assert!(
        unexpected.is_empty(),
        "unexpected Store loads: {unexpected:?}"
    );
    Ok(())
}

pub(super) fn start_checkout_refresh(link: &PlayLink, rx: &mut Receiver) -> ResultTest {
    assert_eq!(
        checkout_refresh(link, rx)?.command_type,
        browse::COMMAND_TYPE
    );
    Ok(())
}

fn checkout_refresh(
    link: &PlayLink,
    rx: &mut Receiver,
) -> Result<ServerMechanicCommand, Box<dyn std::error::Error>> {
    use std::time::{Duration, Instant};

    finish_checkout(link)?;
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        match rx.try_recv() {
            Ok(PlayCommand::ServerMechanic(command)) => return Ok(command),
            Err(tokio::sync::mpsc::error::TryRecvError::Empty) if Instant::now() < deadline => {
                std::thread::yield_now();
            }
            other => return Err(format!("expected checkout Store refresh, got {other:?}").into()),
        }
    }
}

/// Completes a coin checkout; its Store refresh follows from the worker thread.
fn finish_checkout(link: &PlayLink) -> ResultTest {
    use std::time::Duration;

    let mut config = crate::NativeLoginConfig::from_env(|name| match name {
        "OTERYN_PLATFORM_URL" | "OTERYN_GATEWAY_URL" | "OTERYN_OAUTH_CLIENT_ID" => {
            Some("invalid".into())
        }
        _ => None,
    })?
    .ok_or("checkout config")?;
    let (presenter, ready, release) = crate::coin_shop::delivery_tests::store_worker_gate();
    config.coin_shop = presenter;
    link.configure_coin_shop(Some(config), "character");
    assert!(link.open_coin_checkout());
    ready.recv_timeout(Duration::from_secs(5))?;
    release.send(())?;
    Ok(())
}

fn open_from_prey(app: &mut App, rx: &mut Receiver, outbox: &Outbox) -> ResultTest {
    use oteryn_client_ui::prey::{CommandStatus, Intent, PreyResponse, prey};

    super::super::super::prey::install(app);
    outbox.bevy_prey_initialize(true);
    link(app)?.prey_set_open(true);
    link(app)?.prey_request(Intent::Refresh);
    assert!(matches!(
        rx.try_recv()?,
        PlayCommand::Prey(prey::Request::Query)
    ));
    let payload = prey::encode_reply(&prey::Reply {
        status: 0,
        wildcard_balance: 0,
        list_size: 9,
        expansion_owned: false,
        offered_today: vec![],
        offered_next: String::new(),
        slots: vec![],
    })
    .map_err(|error| format!("{error:?}"))?;
    outbox.bevy_prey_result(&PreyResponse {
        request: prey::Request::Query,
        status: CommandStatus::Accepted,
        payload,
        current: None,
    });
    app.update();
    let entity = app
        .world_mut()
        .query::<(&Text, &ChildOf)>()
        .iter(app.world())
        .find_map(|(text, parent)| (text.0 == "Get Wildcards in Store").then_some(parent.parent()))
        .ok_or("Prey Store control")?;
    app.world_mut().trigger(Activate { entity });
    assert!(!link(app)?.prey_panel().open);
    Ok(())
}

#[derive(Clone, Copy, Debug)]
enum Shortcut {
    Market,
    Reward,
    Task,
    Cyclopedia,
    Hud,
    QuickLoot,
}

impl Shortcut {
    fn open(self, link: &PlayLink) {
        match self {
            Self::Market => {
                link.market_set_open(true);
                assert!(link.market_open_potions());
            }
            Self::Reward => assert!(link.open_reward_store_offers("Premium")),
            Self::Task => {
                link.task_board_set_open(true);
                link.task_board_store(&link.task_board_panel());
            }
            Self::Cyclopedia => link.store_open_cyclopedia_xp_boost(),
            Self::Hud => link.store_open_xp_boost(),
            Self::QuickLoot => {
                link.discovery_open(98);
                assert!(
                    link.quick_loot_dispatch_bound(
                        &link.quick_loot_panel(),
                        QuickLootControl::Store
                    )
                );
            }
        }
    }
}

#[test]
fn store_refused_shortcut_preserves_active_tab_filter_quote_and_cursor_chain() -> ResultTest {
    for (shortcut, category, search, expected_tab) in [
        (Shortcut::Market, "consumables", "potion", Page::Ledger),
        (Shortcut::Reward, "featured", "Premium", Page::Products),
        (Shortcut::Task, "featured", "Task", Page::Ledger),
        (Shortcut::Cyclopedia, "featured", "XP Boost", Page::Ledger),
        (Shortcut::Hud, "featured", "", Page::Products),
        (Shortcut::QuickLoot, "featured", "", Page::Products),
    ] {
        let (mut app, mut rx, outbox) = fixture(250)?;
        outbox.bevy_quick_loot_selected(true);
        shortcut.open(link(&app)?);
        let shortcut_query = query(&mut rx)?;
        assert_eq!(
            (
                shortcut_query.category.as_str(),
                shortcut_query.search.as_str()
            ),
            (category, search)
        );
        accept(&outbox, &page(250))?;
        app.update();
        link(&app)?.store_browse("cosmetics", "outfit", 2, 0);
        let initial = query(&mut rx)?;
        let mut offers = page(250);
        offers.next = "shortcut-second".into();
        accept(&outbox, &offers)?;
        app.update();
        click(&mut app, Kind::Page(1))?;
        assert_eq!(query(&mut rx)?.cursor, "shortcut-second");
        offers.next = "shortcut-third".into();
        accept(&outbox, &offers)?;
        app.update();

        let displayed = link(&app)?.store_panel();
        show_tab(&mut app, Page::Ledger);
        shortcut.open(link(&app)?);
        let proposed = query(&mut rx)?;
        assert_eq!(proposed, shortcut_query);
        assert!(proposed.cursor.is_empty());
        assert_ne!(proposed, initial);
        reply(&outbox, Vec::new(), CommandStatus::Rejected);
        app.update();
        let refused = link(&app)?.store_panel();
        assert!(
            app.world().resource::<State>().page == expected_tab,
            "{shortcut:?}"
        );
        assert_eq!(refused.catalogue, displayed.catalogue, "{shortcut:?}");
        assert_eq!(refused.browser.page, displayed.browser.page, "{shortcut:?}");
        assert_eq!(refused.browser.search, search, "{shortcut:?}");

        show_tab(&mut app, Page::Products);
        for (step, cursor) in [(1, "shortcut-third"), (-1, "")] {
            click(&mut app, Kind::Page(step))?;
            assert_eq!(
                query(&mut rx)?,
                browse::Query {
                    cursor: cursor.into(),
                    ..initial.clone()
                }
            );
            reply(&outbox, Vec::new(), CommandStatus::Rejected);
            app.update();
        }
    }
    Ok(())
}

fn recent_fixture() -> Result<(App, Receiver, Outbox), Box<dyn std::error::Error>> {
    let (play, mut rx, outbox) = play_channel();
    outbox.bevy_store_home_initialize();
    play.store_set_open(true);
    assert_eq!(command(&mut rx)?.command_type, browse::COMMAND_TYPE_RECENT);
    assert_eq!(command(&mut rx)?.command_type, browse::COMMAND_TYPE_BANNERS);
    let mut first = page(250);
    first.next = "recent-second".into();
    accept(&outbox, &first)?;
    reply(&outbox, Vec::new(), CommandStatus::Rejected);
    let mut app = store_app(App::new(), play)?;
    click(&mut app, Kind::Page(1))?;
    assert_eq!(command(&mut rx)?.command_type, browse::COMMAND_TYPE_RECENT);
    first.next = "recent-third".into();
    accept(&outbox, &first)?;
    app.update();
    Ok((app, rx, outbox))
}

fn refuse(app: &mut App, outbox: &Outbox) {
    reply(outbox, Vec::new(), CommandStatus::Rejected);
    app.update();
}

#[test]
fn store_refused_shortcut_from_recent_then_products_clears_recent_rows() -> ResultTest {
    for shortcut in [
        Shortcut::Market,
        Shortcut::Reward,
        Shortcut::Task,
        Shortcut::Cyclopedia,
        Shortcut::Hud,
        Shortcut::QuickLoot,
    ] {
        let (mut app, mut rx, outbox) = recent_fixture()?;
        outbox.bevy_quick_loot_selected(true);
        shortcut.open(link(&app)?);
        query(&mut rx)?;
        refuse(&mut app, &outbox);
        click(&mut app, Kind::Products)?;
        query(&mut rx)?;
        refuse(&mut app, &outbox);
        let panel = link(&app)?.store_panel();
        assert!(panel.browser.page.is_none(), "{shortcut:?}");
        assert!(panel.catalogue.is_none(), "{shortcut:?}");
        assert_eq!(panel.browser.cursors, vec![String::new()]);
        assert!(!link(&app)?.store_browse_page(&panel, 1));
        assert!(!link(&app)?.store_browse_page(&panel, -1));
        assert!(rx.try_recv().is_err());
    }
    Ok(())
}

#[test]
fn store_refused_shortcut_from_recent_then_blessings_sends_browse_6118() -> ResultTest {
    let (mut app, mut rx, outbox) = recent_fixture()?;
    Shortcut::Cyclopedia.open(link(&app)?);
    query(&mut rx)?;
    refuse(&mut app, &outbox);
    link(&app)?.store_open_blessings();
    assert_eq!(query(&mut rx)?.category, "consumables.blessings");
    Ok(())
}

#[test]
fn store_search_after_refused_cyclopedia_xp_boost_from_recent_uses_browse() -> ResultTest {
    let (mut app, mut rx, outbox) = recent_fixture()?;
    Shortcut::Cyclopedia.open(link(&app)?);
    assert_eq!(query(&mut rx)?.search, "XP Boost");
    refuse(&mut app, &outbox);
    let panel = link(&app)?.store_panel();
    assert!(panel.browser.page.is_none());
    assert!(panel.catalogue.is_none());
    assert!(!link(&app)?.store_browse_page(&panel, 1));
    assert!(!link(&app)?.store_browse_page(&panel, -1));
    assert!(rx.try_recv().is_err());
    search(&mut app, "XP Boost")?;
    assert_eq!(query(&mut rx)?.search, "XP Boost");
    Ok(())
}

#[test]
fn store_refused_category_from_recent_then_search_sends_browse_6118() -> ResultTest {
    let (mut app, mut rx, outbox) = recent_fixture()?;
    click(&mut app, Kind::Category(1))?;
    assert_eq!(query(&mut rx)?.category, "cosmetics");
    refuse(&mut app, &outbox);
    search(&mut app, "Sword")?;
    let found = query(&mut rx)?;
    assert_eq!(
        (found.category.as_str(), found.search.as_str()),
        ("featured", "Sword")
    );
    Ok(())
}

fn search(app: &mut App, value: &str) -> ResultTest {
    let world = app.world_mut();
    for (field, mut text) in world.query::<(&Field, &mut EditableText)>().iter_mut(world) {
        if field.0 == SEARCH {
            *text = EditableText::new(value);
        }
    }
    click(app, Kind::Search)
}

fn refused_search() -> Result<(App, Receiver, Outbox), Box<dyn std::error::Error>> {
    let (mut app, mut rx, outbox) = fixture(250)?;
    search(&mut app, "Sword")?;
    assert_eq!(query(&mut rx)?.search, "Sword");
    accept(&outbox, &page(250))?;
    app.update();
    search(&mut app, "Shield")?;
    assert_eq!(query(&mut rx)?.search, "Shield");
    refuse(&mut app, &outbox);
    Ok((app, rx, outbox))
}

#[test]
fn store_category_after_a_refused_search_shows_all_of_its_products() -> ResultTest {
    let (mut app, mut rx, _) = refused_search()?;
    click(&mut app, Kind::Category(1))?;
    let proposed = query(&mut rx)?;
    assert_eq!(proposed.category, "cosmetics");
    assert_eq!(proposed.search, "");
    assert_eq!(app.world().resource::<State>().fields[SEARCH], "");
    Ok(())
}

#[test]
fn store_products_and_checkout_refresh_use_attempted_filter_after_refusal() -> ResultTest {
    for checkout in [false, true] {
        let (mut app, mut rx, _) = refused_search()?;
        let request = if checkout {
            checkout_refresh(link(&app)?, &mut rx)?
        } else {
            click(&mut app, Kind::Products)?;
            command(&mut rx)?
        };
        assert_eq!(request.command_type, browse::COMMAND_TYPE);
        let proposed =
            browse::Query::decode(&request.payload).map_err(|error| format!("{error:?}"))?;
        assert_eq!(proposed.search, "Shield", "checkout={checkout}");
    }
    Ok(())
}

#[test]
fn store_abandoned_browse_drops_pending_query() -> ResultTest {
    let (control, mut rx, outbox) = play_channel();
    outbox.bevy_store_initialize();
    control.store_browse("featured", "Shield", 0, 0);
    query(&mut rx)?;
    reply(&outbox, Vec::new(), CommandStatus::Rejected);
    let expected = control.store_panel().browser;
    for closed in [false, true] {
        let (play, rx, outbox) = play_channel();
        outbox.bevy_store_initialize();
        let open_rx = if closed {
            drop(rx);
            None
        } else {
            Some(rx)
        };
        play.store_browse("featured", "Shield", 0, 0);
        if open_rx.is_some() {
            outbox.bevy_store_cancel_activity();
        }
        let panel = play.store_panel();
        assert!(!panel.pending);
        assert_eq!(panel.browser, expected, "closed={closed}");
    }
    Ok(())
}

#[test]
fn products_asked_for_again_say_nothing_below_the_list() -> ResultTest {
    let (mut app, mut rx, _) = fixture(250)?;
    click(&mut app, Kind::Sort(1))?;
    assert_eq!(command(&mut rx)?.command_type, browse::COMMAND_TYPE);
    app.update();
    assert!(link(&app)?.store_panel().pending);
    let shown = text(&mut app);
    assert!(shown.contains("Test product"), "{shown}");
    assert!(!shown.contains("Waiting for the server"), "{shown}");
    Ok(())
}
