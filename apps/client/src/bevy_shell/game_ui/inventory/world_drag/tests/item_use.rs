use super::picking_tests::route;
use super::*;
use crate::play::{feature_0011_world_interaction::protocol::use_receipts as peer, run_session};
use oteryn_client_ui::world_interaction::menu::Action;
use oteryn_protocol_oteryn::{CommandStatus, world_object};
use oteryn_session::world_map::*;
use std::time::Duration;
use world_object::UseDisposition as D;

#[test]
fn native_fishing_use_with_shows_catch_miss_and_refusals() -> Result<(), peer::Error> {
    native_item_use(true)
}

#[test]
fn native_coin_stack_use_shows_both_conversions_and_refusals() -> Result<(), peer::Error> {
    native_item_use(false)
}

fn native_item_use(fishing: bool) -> Result<(), peer::Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), peer::Error> {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async {
                    tokio::time::timeout(Duration::from_secs(10), play_item_use(fishing)).await?
                })
        })?
        .join()
        .map_err(|_| "native item use test panicked")??;
    Ok(())
}

fn play_link(app: &App) -> Result<&crate::play::PlayLink, peer::Error> {
    Ok(&app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("active play")?
        .link)
}

async fn play_item_use(fishing: bool) -> Result<(), peer::Error> {
    let mut rod = super::super::super::tests::entry(8, 1).map_err(|e| e.to_string())?;
    rod.appearance_id = 3483;
    let mut gold = super::super::super::tests::entry(9, 100).map_err(|e| e.to_string())?;
    gold.appearance_id = 3031;
    let mut platinum = super::super::super::tests::entry(10, 100).map_err(|e| e.to_string())?;
    platinum.appearance_id = 3035;
    let bag = super::super::super::tests::entry(11, 1).map_err(|e| e.to_string())?;
    let items = CharacterInventory {
        main_backpack: Some(bag),
        entries: vec![rod, gold, platinum],
        equipment: vec![],
    };
    let position = ActorPosition {
        x: 101,
        y: 100,
        floor: 7,
    };
    let map = WorldMapViewSnapshot {
        header: MapViewHeader {
            content_generation: [1; 32],
            bundle_digest: [2; 32],
            reset_epoch: 1,
            origin: ActorPosition { x: 100, ..position },
            first_visible_floor: 7,
        },
        tiles: vec![MapTile {
            position,
            items: vec![MapItem {
                definition: MapDefinition::Item(629.try_into()?),
                count: 1,
                sub_type: 0,
                origin: MapOrigin::BaseOrdinal {
                    ordinal: 0,
                    object_revision: 3,
                },
                appearance_id: 629,
            }],
            more: false,
            ground_speed: 0,
        }],
    };
    let cases: &[(ItemEntry, D, &str)] = if fishing {
        &[
            (rod, D::Committed, "Fishing: you caught a fish"),
            (rod, D::NothingToUse, "Fishing: nothing caught"),
            (rod, D::TooFar, "Fishing: move closer"),
            (rod, D::StaleState, "Fishing: target changed"),
            (rod, D::Rejected, "Fishing: refused"),
            (rod, D::NotPossible, "Fishing: not possible"),
            (rod, D::NoRoom, "Fishing: no room"),
        ]
    } else {
        &[
            (
                gold,
                D::Committed,
                "Coin conversion: 100 gold coins became 1 platinum coin",
            ),
            (
                platinum,
                D::Committed,
                "Coin conversion: 100 platinum coins became 1 crystal coin",
            ),
            (gold, D::NotPossible, "Coin conversion: not possible"),
            (platinum, D::StaleState, "Coin conversion: target changed"),
            (gold, D::Rejected, "Coin conversion: refused"),
        ]
    };
    let caps = [4, 6, 11, 15, 18, 164, 171, 499];
    let (client, mut server) = tokio::io::duplex(4096);
    let map_bytes = encode_world_map_snapshot(&map).map_err(|e| format!("{e:?}"))?;
    let exchanges = cases.to_vec();
    let server = tokio::spawn(async move {
        peer::admit_item_peer(&mut server, &caps, &items, Some(&map_bytes)).await?;
        for (index, (item, disposition, _)) in exchanges.iter().enumerate() {
            let payload = if fishing {
                let mut placement = vec![2; 32];
                placement.extend(0x0065_0064_0700_u64.to_be_bytes());
                world_object::encode_item_use_intent(&world_object::UseIntent {
                    target: world_object::UseTarget::Item(item.handle),
                    use_with_map_item: Some(world_object::MapUseTarget::Object(
                        world_object::WorldObjectTarget {
                            placement,
                            expected_revision: 3,
                        },
                    )),
                    use_with: None,
                    use_with_position: None,
                })
                .map_err(|e| format!("{e:?}"))?
            } else {
                world_object::encode_use_item_intent(item.handle)
            };
            let reply =
                world_object::encode_use_result(*disposition).map_err(|e| format!("{e:?}"))?;
            let status = if *disposition == D::Rejected {
                CommandStatus::Rejected
            } else {
                CommandStatus::Accepted
            };
            peer::exchange(
                &mut server,
                index.try_into()?,
                world_object::COMMAND_TYPE_USE_INTENT,
                &payload,
                status,
                &reply,
            )
            .await?;
        }
        let mut extra = [0];
        assert_eq!(
            tokio::io::AsyncReadExt::read(&mut server, &mut extra).await?,
            0
        );
        Ok::<_, peer::Error>(())
    });
    let session = peer::admit(client, &caps).await?;
    let (link, commands, outbox) = play_channel();
    let mut owner = super::super::super::tests::host(link).map_err(|e| e.to_string())?;
    let play = owner.play.as_mut().ok_or("play")?;
    play.view.set_live_map(&map).map_err(|e| format!("{e:?}"))?;
    let [x, y] = play
        .view
        .scene()
        .view()
        .tile_to_screen(TileCoord::new(position.x, position.y));
    let (w, h) = play.view.scene().view().viewport_px();
    let viewport = WorldViewport {
        origin: UVec2::ZERO,
        size: UVec2::new(w, h),
    };
    let point = Vec2::new(x + 10., y + 10.);
    let generation = owner.generation();
    let mut app = App::new();
    super::super::super::initialize_item_pointer_test_state(&mut app);
    app.insert_non_send(owner);
    let task = tokio::spawn(run_session(session, commands, outbox));
    while play_link(&app)?.inventory_panel().inventory.is_none() {
        tokio::task::yield_now().await;
    }
    for (item, _, expected) in cases {
        let slot = Slot {
            generation,
            location: Location::Inventory,
            item: Some(*item),
            destination: None,
        };
        let action = if fishing {
            Action::UseWith
        } else {
            Action::Use
        };
        let control = app
            .world_mut()
            .spawn(super::super::super::Control::Context(slot, action))
            .observe(super::super::super::activate)
            .id();
        app.world_mut()
            .trigger(super::super::super::Activate { entity: control });
        if fishing {
            assert!(play_link(&app)?.use_with_armed());
            route(&mut app, viewport, point, motion(point)?).map_err(|e| e.to_string())?;
            route(&mut app, viewport, point, button(ButtonState::Pressed))
                .map_err(|e| e.to_string())?;
            route(&mut app, viewport, point, button(ButtonState::Released))
                .map_err(|e| e.to_string())?;
            assert!(!play_link(&app)?.use_with_armed());
        }
        {
            // The wait itself is not written over the game.
            let mut owner = app.world_mut().non_send_mut::<HostOwner>();
            let play = owner.play.as_mut().ok_or("active play")?;
            play.view.tick(&play.link).map_err(|e| format!("{e:?}"))?;
            let status = play.view.hud_status();
            assert!(!status.contains("waiting for server"), "{status}");
        }
        while play_link(&app)?
            .world_context_feedback()
            .as_deref()
            .is_none_or(|text| text.to_ascii_lowercase().contains("waiting for server"))
        {
            assert!(
                !task.is_finished(),
                "session ended before the USE reply: {expected}"
            );
            tokio::task::yield_now().await;
        }
        assert_eq!(
            play_link(&app)?.world_context_feedback().as_deref(),
            Some(*expected)
        );
        let mut owner = app.world_mut().non_send_mut::<HostOwner>();
        let play = owner.play.as_mut().ok_or("active play")?;
        play.view.tick(&play.link).map_err(|e| format!("{e:?}"))?;
        assert!(play.view.hud_status().contains(*expected));
    }
    task.abort();
    assert!(task.await.is_err_and(|error| error.is_cancelled()));
    server.await??;
    Ok(())
}
