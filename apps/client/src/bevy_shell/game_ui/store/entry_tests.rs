use super::*;
use crate::{
    bevy_shell::ui::{Control, toolbar::open_toolbar},
    play::{PlayLink, feature_0098_quick_loot::view::QuickLootControl},
};
use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};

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

pub(super) fn start_checkout_refresh(link: &PlayLink, rx: &mut Receiver) -> ResultTest {
    use std::time::{Duration, Instant};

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
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        match rx.try_recv() {
            Ok(PlayCommand::ServerMechanic(command)) => {
                assert_eq!(command.command_type, browse::COMMAND_TYPE);
                return Ok(());
            }
            Err(tokio::sync::mpsc::error::TryRecvError::Empty) if Instant::now() < deadline => {
                std::thread::yield_now();
            }
            other => return Err(format!("expected checkout Store refresh, got {other:?}").into()),
        }
    }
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
        let initial = query(&mut rx)?;
        assert_eq!(
            (initial.category.as_str(), initial.search.as_str()),
            (category, search)
        );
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
        assert_eq!(query(&mut rx)?, initial);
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

#[test]
fn store_search_after_refused_cyclopedia_xp_boost_from_recent_uses_browse() -> ResultTest {
    let (play, mut rx, outbox) = play_channel();
    outbox.bevy_store_home_initialize();
    play.store_set_open(true);
    assert_eq!(command(&mut rx)?.command_type, browse::COMMAND_TYPE_RECENT);
    assert_eq!(command(&mut rx)?.command_type, browse::COMMAND_TYPE_BANNERS);
    accept(&outbox, &page(250))?;
    reply(&outbox, Vec::new(), CommandStatus::Rejected);
    let mut app = store_app(App::new(), play)?;
    let displayed = link(&app)?.store_panel();
    Shortcut::Cyclopedia.open(link(&app)?);
    assert_eq!(query(&mut rx)?.search, "XP Boost");
    reply(&outbox, Vec::new(), CommandStatus::Rejected);
    app.update();
    assert_eq!(
        link(&app)?.store_panel().browser.page,
        displayed.browser.page
    );
    assert_eq!(link(&app)?.store_panel().catalogue, displayed.catalogue);
    click(&mut app, Kind::Search)?;
    query(&mut rx)?;
    Ok(())
}
