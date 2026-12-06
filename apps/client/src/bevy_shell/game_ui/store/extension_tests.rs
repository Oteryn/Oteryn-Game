use super::*;
use crate::play::{PlayLink, run_session};
use oteryn_session::test_support::wire as protocol;
use oteryn_session::{Admission, Session, read_frame, write_frame};
use std::time::Duration;
use tokio::io::DuplexStream;

const DEADLINE: Duration = Duration::from_secs(5);

fn id(marker: u8) -> [u8; 16] {
    let mut id = [marker; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    id
}

async fn accept(peer: &mut DuplexStream, caps: &[u32]) -> ResultTest {
    read_frame(peer).await?;
    let accepted = protocol::encode_server_accepted(&protocol::ServerAcceptedValue {
        game_session_id: protocol::GameSessionId::decode(&id(1))?,
        world_id: protocol::WorldId::decode(&id(2))?,
        channel_id: protocol::ChannelId::decode(&id(3))?,
        connection_generation: 1,
        current_server_sequence: 0,
        next_command_id: 1,
        schema_revision: 1,
        selected_capabilities: caps,
    })?;
    write_frame(peer, &accepted).await?;
    let spatial = protocol::world_spatial::encode_world_spatial(
        &protocol::world_spatial::WorldSpatialObservation {
            content_generation: [17; 32],
            actor_position: protocol::world_spatial::ActorPosition {
                x: 100,
                y: 100,
                floor: 7,
            },
        },
    );
    let overlay = protocol::world_object::encode_world_object_overlay_snapshot(&[])
        .map_err(|e| format!("{e:?}"))?;
    let domains = [
        protocol::DomainSnapshot {
            domain_id: 1,
            revision: 1,
            snapshot_type: 1,
            payload: &spatial,
        },
        protocol::DomainSnapshot {
            domain_id: 2,
            revision: 1,
            snapshot_type: 1,
            payload: &overlay,
        },
    ];
    for frame in protocol::encode_single_chunk_snapshot(1, 1, 0, &domains)? {
        write_frame(peer, &frame).await?;
    }
    Ok(())
}

async fn fixture(caps: &[u32]) -> Result<(App, DuplexStream), Box<dyn std::error::Error>> {
    let (client, mut peer) = tokio::io::duplex(128 * 1024);
    let admission = Admission {
        appearance_items: None,
        schema_revision: 1,
        character_id: protocol::CharacterId::decode(&id(4))?,
        admission_material: b"grant",
        client_build_id: "store-extension-test",
        supported_capabilities: caps,
        deadline: DEADLINE,
    };
    let (session, joined) =
        tokio::join!(Session::admit(client, admission), accept(&mut peer, caps));
    joined?;
    let (link, commands, outbox) = play_channel();
    tokio::spawn(run_session(session?, commands, outbox));
    until(|| link.store_panel().selected).await?;
    let mut app = App::new();
    app.init_resource::<Time<Real>>();
    if caps.contains(&browse::CAPABILITY_HOME_V1) {
        use bevy::{
            asset::{AssetApp, AssetPlugin},
            image::{CompressedImageFormats, ImageLoader},
        };
        app.add_plugins((
            TaskPoolPlugin::default(),
            AssetPlugin::default(),
            ImagePlugin::default(),
        ));
        app.register_asset_loader(ImageLoader::new(CompressedImageFormats::empty()));
    }
    Ok((store_app(app, link)?, peer))
}

async fn until(condition: impl Fn() -> bool) -> ResultTest {
    tokio::time::timeout(DEADLINE, async {
        while !condition() {
            tokio::task::yield_now().await;
        }
    })
    .await?;
    Ok(())
}

pub(super) fn link(app: &App) -> Result<&PlayLink, Box<dyn std::error::Error>> {
    Ok(&app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link)
}

async fn receive(
    peer: &mut DuplexStream,
    kind: u32,
    payload: &[u8],
) -> Result<u64, Box<dyn std::error::Error>> {
    let frame = tokio::time::timeout(DEADLINE, read_frame(peer)).await??;
    let envelope = protocol::decode_wire_envelope(&frame)?;
    let command = envelope.client_command(1)?;
    assert_eq!(command.command_type, kind);
    assert_eq!(command.payload, payload);
    Ok(command.command_id)
}

async fn respond(peer: &mut DuplexStream, command: u64, payload: &[u8]) -> ResultTest {
    let frame =
        protocol::encode_command_result(1, command, command, CommandStatus::Accepted, payload)?;
    write_frame(peer, &frame).await?;
    Ok(())
}

fn click_caption(app: &mut App, title: &str) -> ResultTest {
    let entity = app
        .world_mut()
        .query::<(Entity, &Action, &Children)>()
        .iter(app.world())
        .find_map(|(e, _, children)| {
            children
                .iter()
                .any(|child| {
                    app.world()
                        .get::<Text>(child)
                        .is_some_and(|text| text.0 == title)
                })
                .then_some(e)
        })
        .ok_or_else(|| format!("Missing Store action {title}"))?;
    app.world_mut().trigger(Activate { entity });
    app.update();
    Ok(())
}

fn banner_displayed(app: &mut App, top: f32) -> bool {
    app.world_mut()
        .query::<(&ImageNode, &Node)>()
        .iter(app.world())
        .any(|(image, node)| {
            node.display == Display::Flex
                && image.rect == Some(Rect::new(12., top, 1524., top + 504.))
        })
}

fn edit_name(app: &mut App, value: &str) -> ResultTest {
    let entity = app
        .world_mut()
        .query::<(Entity, &Field)>()
        .iter(app.world())
        .find_map(|(entity, field)| (field.0 == 4).then_some(entity))
        .ok_or("Character Name Change input")?;
    app.world_mut()
        .entity_mut(entity)
        .insert(EditableText::new(value));
    app.update();
    Ok(())
}

fn scenario(run: impl FnOnce() -> ResultTest + Send + 'static) -> ResultTest {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || run().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "Store scenario panicked")??;
    Ok(())
}

const FEATURED_QUERY: &[u8] = b"SBQ1\x08\0featured\0\0\0\0\0";

async fn load_home(app: &mut App, peer: &mut DuplexStream) -> ResultTest {
    let request = receive(peer, browse::COMMAND_TYPE_RECENT, FEATURED_QUERY).await?;
    let products = page(250).encode().map_err(|error| format!("{error:?}"))?;
    respond(peer, request, &products).await?;
    let banners = receive(peer, browse::COMMAND_TYPE_BANNERS, b"").await?;
    let payload = browse::Banners {
        delay_seconds: 5,
        images: vec!["home/banner_armouredarcher.png".into()],
    }
    .encode()
    .map_err(|error| format!("{error:?}"))?;
    respond(peer, banners, &payload).await?;
    until(|| link(app).is_ok_and(|link| !link.store_panel().pending)).await?;
    app.update();
    assert!(link(app)?.store_panel().browser.recent);
    Ok(())
}

async fn refuse_potions(
    app: &mut App,
    peer: &mut DuplexStream,
) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    link(app)?.store_set_open(true);
    load_home(app, peer).await?;
    click(app, Kind::Close)?;
    let play = link(app)?;
    play.market_set_open(true);
    assert!(play.market_open_potions());
    let potions = browse::Query {
        category: "consumables".into(),
        search: "potion".into(),
        sort: 0,
        cursor: String::new(),
    }
    .encode()
    .map_err(|error| format!("{error:?}"))?;
    let request = receive(peer, browse::COMMAND_TYPE, &potions).await?;
    refuse(app, peer, request).await?;
    Ok(potions)
}

async fn refuse(app: &mut App, peer: &mut DuplexStream, request: u64) -> ResultTest {
    let frame = protocol::encode_command_result(1, request, request, CommandStatus::Rejected, b"")?;
    write_frame(peer, &frame).await?;
    until(|| link(app).is_ok_and(|link| !link.store_panel().pending)).await?;
    app.update();
    Ok(())
}

#[test]
fn cyclo5_store_refused_market_shortcut_search_stays_in_requested_catalogue() -> ResultTest {
    scenario(|| {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(async {
                let (mut app, mut peer) = fixture(&[63, 154, 586]).await?;
                let potions = refuse_potions(&mut app, &mut peer).await?;
                click(&mut app, Kind::Search)?;
                receive(&mut peer, browse::COMMAND_TYPE, &potions).await?;
                Ok(())
            })
    })
}

async fn checkout_refresh(
    app: &mut App,
    peer: &mut DuplexStream,
) -> Result<u64, Box<dyn std::error::Error>> {
    let mut config = crate::NativeLoginConfig::from_env(|name| match name {
        "OTERYN_PLATFORM_URL" | "OTERYN_GATEWAY_URL" | "OTERYN_OAUTH_CLIENT_ID" => {
            Some("invalid".into())
        }
        _ => None,
    })?
    .ok_or("checkout config")?;
    let (presenter, ready, release) = crate::coin_shop::delivery_tests::store_worker_gate();
    config.coin_shop = presenter;
    link(app)?.configure_coin_shop(Some(config), "character");
    app.update();
    click(app, Kind::CoinCheckout)?;
    ready.recv_timeout(DEADLINE)?;
    release.send(())?;
    let frame = tokio::time::timeout(DEADLINE, read_frame(peer)).await??;
    let envelope = protocol::decode_wire_envelope(&frame)?;
    let refresh = envelope.client_command(1)?;
    assert_eq!(refresh.command_type, browse::COMMAND_TYPE);
    assert!(link(app)?.store_panel().pending);
    app.update();
    Ok(refresh.command_id)
}

#[test]
fn cyclo5_store_reopen_after_refused_shortcut_navigates_normally() -> ResultTest {
    scenario(|| {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(async {
                let (mut app, mut peer) = fixture(&[63, 154, 586]).await?;
                let _ = refuse_potions(&mut app, &mut peer).await?;
                let refresh = checkout_refresh(&mut app, &mut peer).await?;
                click(&mut app, Kind::Close)?;
                assert!(!link(&app)?.store_panel().open);
                // The toolbar opens Store through this entry point.
                link(&app)?.store_set_open(true);
                app.update();
                refuse(&mut app, &mut peer, refresh).await?;
                load_home(&mut app, &mut peer).await?;
                click(&mut app, Kind::Search)?;
                receive(&mut peer, browse::COMMAND_TYPE_RECENT, FEATURED_QUERY).await?;
                Ok(())
            })
    })
}

#[test]
fn cyclo5_store_history_hotkey_reopen_during_checkout_stays_on_history() -> ResultTest {
    use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};

    scenario(|| {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(async {
                let (mut app, mut peer) = fixture(&[154, 285, 586]).await?;
                link(&app)?.store_set_open(true);
                load_home(&mut app, &mut peer).await?;
                let refresh = checkout_refresh(&mut app, &mut peer).await?;
                click(&mut app, Kind::Close)?;
                assert!(!link(&app)?.store_panel().open);
                app.world_mut().non_send_mut::<HostOwner>().route_input(
                    &[NormalizedInputEvent::Key {
                        code: KeyCode::new(11)?,
                        state: ButtonState::Pressed,
                        modifiers: Modifiers::one(Modifier::Control).with(Modifier::Alt),
                        repeat: false,
                    }],
                    false,
                );
                let history = oteryn_client_ui::purchase_history::encode_history_request(
                    &oteryn_client_ui::purchase_history::StoreHistoryRequest {
                        page_cursor: String::new(),
                    },
                )
                .map_err(|error| format!("{error:?}"))?;
                app.update();
                assert!(link(&app)?.store_panel().open);
                assert!(app.world().resource::<State>().page == Page::History);
                refuse(&mut app, &mut peer, refresh).await?;
                assert_eq!(link(&app)?.store_panel().page, store::StorePage::History);
                assert!(app.world().resource::<State>().page == Page::History);
                assert!(!link(&app)?.store_panel().pending);
                receive(&mut peer, 501, &history).await?;
                Ok(())
            })
    })
}

#[test]
fn cyclo5_store_refused_xp_boost_products_search_uses_browse() -> ResultTest {
    use crate::play::feature_0098_quick_loot::view::QuickLootControl;

    scenario(|| {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(async {
                for source in ["XP Boost", "Quick Loot", "Products"] {
                    let (mut app, mut peer) = fixture(&[98, 154, 586]).await?;
                    link(&app)?.store_set_open(true);
                    load_home(&mut app, &mut peer).await?;
                    if source == "Products" {
                        click(&mut app, Kind::Products)?;
                    } else {
                        click(&mut app, Kind::Close)?;
                        let play = link(&app)?;
                        if source == "XP Boost" {
                            play.store_open_xp_boost();
                        } else {
                            play.discovery_open(98);
                            assert!(play.quick_loot_dispatch_bound(
                                &play.quick_loot_panel(),
                                QuickLootControl::Store
                            ));
                        }
                    }
                    let products = receive(&mut peer, browse::COMMAND_TYPE, FEATURED_QUERY).await?;
                    refuse(&mut app, &mut peer, products).await?;
                    click(&mut app, Kind::Search)?;
                    receive(&mut peer, browse::COMMAND_TYPE, FEATURED_QUERY).await?;
                    assert!(link(&app)?.store_panel().browser.page.is_none(), "{source}");
                }
                Ok(())
            })
    })
}

#[test]
fn cyclo5_store_refused_blessings_from_recent_resets_catalogue() -> ResultTest {
    scenario(|| {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(async {
                let (mut app, mut peer) = fixture(&[154, 586]).await?;
                link(&app)?.store_set_open(true);
                load_home(&mut app, &mut peer).await?;
                link(&app)?.store_open_blessings();
                let blessings = browse::Query {
                    category: "consumables.blessings".into(),
                    search: String::new(),
                    sort: 0,
                    cursor: String::new(),
                }
                .encode()
                .map_err(|error| format!("{error:?}"))?;
                let request = receive(&mut peer, browse::COMMAND_TYPE, &blessings).await?;
                refuse(&mut app, &mut peer, request).await?;
                assert!(link(&app)?.store_panel().browser.page.is_none());
                click(&mut app, Kind::Search)?;
                receive(&mut peer, browse::COMMAND_TYPE, &blessings).await?;
                Ok(())
            })
    })
}

#[test]
fn cyclo5_store_recent_page_two_refusals_keep_both_directions() -> ResultTest {
    scenario(|| {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(async {
                let (mut app, mut peer) = fixture(&[154, 586]).await?;
                link(&app)?.store_set_open(true);
                load_home(&mut app, &mut peer).await?;
                let query = |cursor: &str| {
                    browse::Query {
                        category: "featured".into(),
                        search: "mount".into(),
                        sort: 1,
                        cursor: cursor.into(),
                    }
                    .encode()
                    .map_err(|error| format!("{error:?}"))
                };
                link(&app)?.store_browse_recent("mount", 1, 0);
                let first = receive(&mut peer, browse::COMMAND_TYPE_RECENT, &query("")?).await?;
                let mut result = page(250);
                result.next = "recent-two".into();
                respond(
                    &mut peer,
                    first,
                    &result.encode().map_err(|error| format!("{error:?}"))?,
                )
                .await?;
                until(|| link(&app).is_ok_and(|play| !play.store_panel().pending)).await?;
                app.update();
                click(&mut app, Kind::Page(1))?;
                let second = receive(
                    &mut peer,
                    browse::COMMAND_TYPE_RECENT,
                    &query("recent-two")?,
                )
                .await?;
                result.next = "recent-three".into();
                result.products[0].offer.title = "Second page mount".into();
                respond(
                    &mut peer,
                    second,
                    &result.encode().map_err(|error| format!("{error:?}"))?,
                )
                .await?;
                until(|| link(&app).is_ok_and(|play| !play.store_panel().pending)).await?;
                app.update();
                for (step, cursor) in [(1, "recent-three"), (-1, ""), (1, "recent-three")] {
                    click(&mut app, Kind::Page(step))?;
                    let request =
                        receive(&mut peer, browse::COMMAND_TYPE_RECENT, &query(cursor)?).await?;
                    refuse(&mut app, &mut peer, request).await?;
                    assert!(text(&mut app).contains("Second page mount"));
                    let browser = link(&app)?.store_panel().browser;
                    assert!(browser.recent);
                    assert_eq!(
                        (
                            browser.category.as_str(),
                            browser.search.as_str(),
                            browser.sort
                        ),
                        ("featured", "mount", 1)
                    );
                    assert_eq!(browser.cursors, ["", "recent-two"]);
                }
                Ok(())
            })
    })
}

#[test]
fn store_gap_0586_home() -> ResultTest {
    scenario(|| {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(async {
                let (mut app, mut peer) = fixture(&[154, 586]).await?;
                let link = link(&app)?;
                link.store_set_open(true);
                let recent =
                    receive(&mut peer, browse::COMMAND_TYPE_RECENT, FEATURED_QUERY).await?;
                let mut result = page(250);
                result.products[0].offer.title = "Recently added mount".into();
                respond(
                    &mut peer,
                    recent,
                    &result.encode().map_err(|e| format!("{e:?}"))?,
                )
                .await?;
                let banners = receive(&mut peer, browse::COMMAND_TYPE_BANNERS, b"").await?;
                respond(
                    &mut peer,
                    banners,
                    &browse::Banners {
                        delay_seconds: 5,
                        images: vec![
                            "home/banner_armouredarcher.png".into(),
                            "home/banner_podiumoftenacity.png".into(),
                        ],
                    }
                    .encode()
                    .map_err(|e| format!("{e:?}"))?,
                )
                .await?;
                until(|| !link.store_panel().pending).await?;
                app.update();
                assert!(text(&mut app).contains("Recently added mount"));
                assert!(text(&mut app).contains("Armoured Archer"));
                tokio::time::timeout(DEADLINE, async {
                    loop {
                        app.update();
                        if banner_displayed(&mut app, 0.) {
                            break;
                        }
                        tokio::task::yield_now().await;
                    }
                })
                .await?;

                app.world_mut()
                    .resource_mut::<Time<Real>>()
                    .advance_by(Duration::from_secs(5));
                app.update();
                assert!(text(&mut app).contains("Podium of Tenacity"));
                assert!(banner_displayed(&mut app, 512.));
                app.world_mut()
                    .resource_mut::<Time<Real>>()
                    .advance_by(Duration::from_secs(5));
                app.update();
                assert!(text(&mut app).contains("Armoured Archer"));
                click(&mut app, Kind::Buy)?;
                assert!(text(&mut app).contains("Buy Recently added mount"));
                Ok(())
            })
    })
}

#[test]
fn store_gap_0587_name_input() -> ResultTest {
    scenario(|| {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(async {
                let (mut app, mut peer) = fixture(&[154, 587]).await?;
                let link = link(&app)?;
                link.store_open_products();
                let browse = receive(&mut peer, browse::COMMAND_TYPE, FEATURED_QUERY).await?;
                let mut result = page(250);
                result.products[0].offer.title = "Character Name Change".into();
                result.products[0].offer.offer_key = wire::CHARACTER_NAME_CHANGE_OFFER.into();
                respond(
                    &mut peer,
                    browse,
                    &result.encode().map_err(|e| format!("{e:?}"))?,
                )
                .await?;
                until(|| !link.store_panel().pending).await?;
                app.update();
                assert!(text(&mut app).contains("New character name"));
                click_caption(&mut app, "Check name")?;
                let invalid = receive(&mut peer, wire::COMMAND_TYPE_NAME_INPUT, b"").await?;
                respond(&mut peer, invalid, &[0]).await?;
                until(|| self::link(&app).is_ok_and(|link| !link.store_panel().pending)).await?;
                app.update();
                assert!(text(&mut app).contains("Name has invalid syntax"));

                edit_name(&mut app, "Al Dric")?;
                assert!(!text(&mut app).contains("Name has invalid syntax"));
                click_caption(&mut app, "Check name")?;
                let stale = receive(&mut peer, wire::COMMAND_TYPE_NAME_INPUT, b"Al Dric").await?;
                edit_name(&mut app, "Al  Dric")?;
                respond(&mut peer, stale, &[1]).await?;
                until(|| self::link(&app).is_ok_and(|link| !link.store_panel().pending)).await?;
                app.update();
                assert!(!text(&mut app).contains("Name syntax is valid"));

                click_caption(&mut app, "Check name")?;
                let current =
                    receive(&mut peer, wire::COMMAND_TYPE_NAME_INPUT, b"Al  Dric").await?;
                respond(&mut peer, current, &[0]).await?;
                until(|| self::link(&app).is_ok_and(|link| !link.store_panel().pending)).await?;
                app.update();
                assert!(text(&mut app).contains("Name has invalid syntax"));

                edit_name(&mut app, "Al Dric")?;
                click_caption(&mut app, "Check name")?;
                let valid = receive(&mut peer, wire::COMMAND_TYPE_NAME_INPUT, b"Al Dric").await?;
                respond(&mut peer, valid, &[1]).await?;
                until(|| self::link(&app).is_ok_and(|link| !link.store_panel().pending)).await?;
                app.update();
                assert!(text(&mut app).contains("Name syntax is valid"));
                click(&mut app, Kind::Buy)?;
                assert!(text(&mut app).contains("New character name: Al Dric"));
                click(&mut app, Kind::Confirm)?;

                let frame = tokio::time::timeout(DEADLINE, read_frame(&mut peer)).await??;
                let envelope = protocol::decode_wire_envelope(&frame)?;
                let command = envelope.client_command(1)?;
                assert_eq!(command.command_type, wire::COMMAND_TYPE_STORE_PURCHASE);
                let request = wire::decode_purchase_request(command.payload)
                    .map_err(|error| format!("{error:?}"))?;
                assert_eq!(request.offer_key, wire::CHARACTER_NAME_CHANGE_OFFER);
                assert_eq!(request.requested_name.as_deref(), Some("Al Dric"));
                Ok(())
            })
    })
}

#[test]
fn store_legacy_open_keeps_catalogue_bytes() -> ResultTest {
    let (link, mut commands, outbox) = play_channel();
    outbox.bevy_store_initialize();
    link.store_set_open(true);
    let request = command(&mut commands)?;
    assert_eq!((request.capability, request.command_type), (154, 6118));
    assert_eq!(request.payload, FEATURED_QUERY);
    assert!(commands.try_recv().is_err());
    Ok(())
}
