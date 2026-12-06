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

fn link(app: &App) -> Result<&PlayLink, Box<dyn std::error::Error>> {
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

async fn refuse(app: &mut App, peer: &mut DuplexStream, request: u64) -> ResultTest {
    let frame = protocol::encode_command_result(1, request, request, CommandStatus::Rejected, b"")?;
    write_frame(peer, &frame).await?;
    until(|| link(app).is_ok_and(|link| !link.store_panel().pending)).await?;
    app.update();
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

fn first_page_query(category: &str, search: &str) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    browse::Query {
        category: category.into(),
        search: search.into(),
        sort: 0,
        cursor: String::new(),
    }
    .encode()
    .map_err(|error| format!("{error:?}").into())
}

async fn finish_home_banners(app: &mut App, peer: &mut DuplexStream) -> ResultTest {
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
    Ok(())
}

#[test]
fn cyclo5_store_rejected_home_keeps_displayed_catalogue_search() -> ResultTest {
    scenario(|| {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(async {
                let (mut app, mut peer) = fixture(&[154, 586]).await?;
                link(&app)?.store_browse("cosmetics", "", 0, 0);
                link(&app)?.store_set_open(true);
                let cosmetics = first_page_query("cosmetics", "")?;
                let request = receive(&mut peer, browse::COMMAND_TYPE, &cosmetics).await?;
                let page = page(250);
                respond(
                    &mut peer,
                    request,
                    &page.encode().map_err(|error| format!("{error:?}"))?,
                )
                .await?;
                until(|| link(&app).is_ok_and(|link| !link.store_panel().pending)).await?;
                app.update();

                click(&mut app, Kind::Home)?;
                let home = receive(&mut peer, browse::COMMAND_TYPE_RECENT, FEATURED_QUERY).await?;
                let refusal =
                    protocol::encode_command_result(1, home, home, CommandStatus::Rejected, b"")?;
                write_frame(&mut peer, &refusal).await?;
                finish_home_banners(&mut app, &mut peer).await?;
                let shown = link(&app)?.store_panel().browser;
                assert_eq!(shown.category, "cosmetics");
                assert_eq!(shown.page, Some(page));
                click(&mut app, Kind::Search)?;
                receive(&mut peer, browse::COMMAND_TYPE, &cosmetics).await?;
                Ok(())
            })
    })
}

#[test]
fn cyclo5_store_checkout_refresh_keeps_shortcut_retry() -> ResultTest {
    scenario(|| {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(async {
                for status in [CommandStatus::Rejected, CommandStatus::Accepted] {
                    let (mut app, mut peer) = fixture(&[63, 154, 586]).await?;
                    link(&app)?.store_set_open(true);
                    let home =
                        receive(&mut peer, browse::COMMAND_TYPE_RECENT, FEATURED_QUERY).await?;
                    let page = page(250).encode().map_err(|error| format!("{error:?}"))?;
                    respond(&mut peer, home, &page).await?;
                    finish_home_banners(&mut app, &mut peer).await?;
                    click(&mut app, Kind::Close)?;

                    let play = link(&app)?;
                    play.market_set_open(true);
                    assert!(play.market_open_potions());
                    let potions = first_page_query("consumables", "potion")?;
                    let request = receive(&mut peer, browse::COMMAND_TYPE, &potions).await?;
                    app.update();
                    refuse(&mut app, &mut peer, request).await?;
                    assert!(link(&app)?.store_panel().browser.recent);

                    let mut config = crate::NativeLoginConfig::from_env(|name| match name {
                        "OTERYN_PLATFORM_URL" | "OTERYN_GATEWAY_URL" | "OTERYN_OAUTH_CLIENT_ID" => {
                            Some("invalid".into())
                        }
                        _ => None,
                    })?
                    .ok_or("checkout config")?;
                    let (presenter, ready, release) =
                        crate::coin_shop::delivery_tests::store_worker_gate();
                    config.coin_shop = presenter;
                    link(&app)?.configure_coin_shop(Some(config), "character");
                    app.update();
                    click(&mut app, Kind::CoinCheckout)?;
                    ready.recv_timeout(DEADLINE)?;
                    release.send(())?;

                    let refresh = receive(&mut peer, browse::COMMAND_TYPE, FEATURED_QUERY).await?;
                    let payload = if status == CommandStatus::Accepted {
                        page.as_slice()
                    } else {
                        b""
                    };
                    let frame =
                        protocol::encode_command_result(1, refresh, refresh, status, payload)?;
                    write_frame(&mut peer, &frame).await?;
                    until(|| link(&app).is_ok_and(|link| !link.store_panel().pending)).await?;
                    app.update();
                    assert_eq!(app.world().resource::<State>().fields[3], "potion");
                    click(&mut app, Kind::Search)?;
                    receive(&mut peer, browse::COMMAND_TYPE, &potions).await?;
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
fn cyclo5_store_refused_market_shortcut_search_stays_in_requested_catalogue() -> ResultTest {
    scenario(|| {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(async {
                let (mut app, mut peer) = fixture(&[63, 154, 586]).await?;
                link(&app)?.store_set_open(true);
                let home = receive(&mut peer, browse::COMMAND_TYPE_RECENT, FEATURED_QUERY).await?;
                let mut home_page = page(250);
                home_page.next = "recent-next".into();
                let encoded = home_page.encode().map_err(|error| format!("{error:?}"))?;
                respond(&mut peer, home, &encoded).await?;
                let banners = receive(&mut peer, browse::COMMAND_TYPE_BANNERS, b"").await?;
                let banner_page = browse::Banners {
                    delay_seconds: 5,
                    images: vec!["home/banner_armouredarcher.png".into()],
                }
                .encode()
                .map_err(|error| format!("{error:?}"))?;
                respond(&mut peer, banners, &banner_page).await?;
                until(|| link(&app).is_ok_and(|link| !link.store_panel().pending)).await?;
                app.update();
                click(&mut app, Kind::Close)?;
                assert!(!link(&app)?.store_panel().open);

                let potions_query = browse::Query {
                    category: "consumables".into(),
                    search: "potion".into(),
                    sort: 0,
                    cursor: String::new(),
                };
                let potions = potions_query
                    .encode()
                    .map_err(|error| format!("{error:?}"))?;
                for page_home in [true, false] {
                    let play = link(&app)?;
                    play.market_set_open(true);
                    assert!(play.market_open_potions());
                    let request = receive(&mut peer, browse::COMMAND_TYPE, &potions).await?;
                    app.update();
                    refuse(&mut app, &mut peer, request).await?;
                    let shown = link(&app)?.store_panel().browser;
                    assert!(shown.recent);
                    assert_eq!(shown.page.as_ref(), Some(&home_page));
                    assert_eq!(app.world().resource::<State>().fields[3], "potion");

                    if page_home {
                        click(&mut app, Kind::Page(1))?;
                        let next = browse::Query {
                            category: "featured".into(),
                            search: String::new(),
                            sort: 0,
                            cursor: home_page.next.clone(),
                        }
                        .encode()
                        .map_err(|error| format!("{error:?}"))?;
                        let request =
                            receive(&mut peer, browse::COMMAND_TYPE_RECENT, &next).await?;
                        refuse(&mut app, &mut peer, request).await?;
                        assert_eq!(
                            link(&app)?.store_panel().browser.page.as_ref(),
                            Some(&home_page)
                        );
                        click(&mut app, Kind::Search)?;
                        let search = browse::Query {
                            category: "featured".into(),
                            search: "potion".into(),
                            sort: 0,
                            cursor: String::new(),
                        }
                        .encode()
                        .map_err(|error| format!("{error:?}"))?;
                        let request =
                            receive(&mut peer, browse::COMMAND_TYPE_RECENT, &search).await?;
                        respond(&mut peer, request, &encoded).await?;
                        until(|| link(&app).is_ok_and(|link| !link.store_panel().pending)).await?;
                        app.update();
                        click(&mut app, Kind::Close)?;
                    }
                }

                click(&mut app, Kind::Search)?;
                let retry = receive(&mut peer, browse::COMMAND_TYPE, &potions).await?;
                let mut potions_page = page(250);
                potions_page.categories.push(browse::Category {
                    key: potions_query.category.clone(),
                    parent: String::new(),
                    title: "Consumables".into(),
                });
                potions_page.products[0].category = potions_query.category.clone();
                potions_page.products[0].offer.title = "Potion from server".into();
                potions_page.next = "potions-next".into();
                let encoded = potions_page
                    .encode()
                    .map_err(|error| format!("Potions fixture page: {error:?}"))?;
                respond(&mut peer, retry, &encoded).await?;
                until(|| link(&app).is_ok_and(|link| !link.store_panel().pending)).await?;
                app.update();
                let shown = link(&app)?.store_panel().browser;
                let mut installed = store::Browser::default();
                installed.category.clone_from(&potions_query.category);
                installed.search.clone_from(&potions_query.search);
                installed.page = Some(potions_page.clone());
                assert_eq!(
                    shown, installed,
                    "the accepted retry leaves only the Potions page"
                );
                click(&mut app, Kind::Page(1))?;
                let next = browse::Query {
                    cursor: potions_page.next,
                    ..potions_query
                }
                .encode()
                .map_err(|error| format!("{error:?}"))?;
                receive(&mut peer, browse::COMMAND_TYPE, &next).await?;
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
