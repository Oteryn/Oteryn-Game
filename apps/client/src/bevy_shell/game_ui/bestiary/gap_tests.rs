use super::tests::{charm_reply, click, control, enabled, hints, labels};
use super::*;
use crate::play::{PlayView, play_channel, run_session};
use oteryn_client_ui::quick_loot as loot;
use oteryn_input_actions::{ButtonState, Modifier, Modifiers, NormalizedInputEvent};
use oteryn_session::test_support::wire::{
    self, animus_mastery as animus, charm_progression::catalogue,
};
use oteryn_session::{Admission, CommandStatus, Session, read_frame, write_frame};
use std::{num::NonZeroU32, time::Duration};

#[path = "batch19_pages.rs"]
mod batch19_pages;

type Error = Box<dyn std::error::Error + Send + Sync>;
type Exchange = (u32, Vec<u8>, Vec<u8>);

fn id(marker: u8) -> [u8; 16] {
    [1, 0, 0, 0, 0, 0, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, marker]
}

fn scenario(
    selected: &'static [u32],
    exchanges: Vec<Exchange>,
    actions: impl FnOnce(&mut App) -> Result<(), Error> + Send + 'static,
) -> Result<(), Error> {
    scenario_with_loot_snapshot(selected, exchanges, None, actions)
}

fn scenario_with_loot_snapshot(
    selected: &'static [u32],
    exchanges: Vec<Exchange>,
    loot_snapshot: Option<&'static [u8]>,
    actions: impl FnOnce(&mut App) -> Result<(), Error> + Send + 'static,
) -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), Error> {
            let runtime = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .thread_stack_size(64 << 20)
                .enable_all()
                .build()?;
            let (client, mut server) = tokio::io::duplex(64 * 1024);
            let peer = runtime.spawn(async move {
                let bootstrap = read_frame(&mut server).await?;
                let envelope = wire::decode_wire_envelope(&bootstrap)?;
                let hello = envelope.client_bootstrap()?;
                for id in selected {
                    assert!(
                        hello.supported_capabilities.contains(id),
                        "client did not advertise {id}"
                    );
                }
                write_frame(
                    &mut server,
                    &wire::encode_server_accepted(&wire::ServerAcceptedValue {
                        game_session_id: wire::GameSessionId::decode(&id(1))?,
                        world_id: wire::WorldId::decode(&id(2))?,
                        channel_id: wire::ChannelId::decode(&id(3))?,
                        connection_generation: 1,
                        current_server_sequence: 0,
                        next_command_id: 1,
                        schema_revision: 1,
                        selected_capabilities: selected,
                    })?,
                )
                .await?;
                let position = wire::world_spatial::ActorPosition {
                    x: 100,
                    y: 100,
                    floor: 7,
                };
                let (spatial_type, spatial) = if selected
                    .contains(&wire::world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES)
                {
                    use wire::world_spatial_entities as entities;
                    let own_identity = id(5);
                    let snapshot = entities::WorldSpatialEntitiesSnapshot {
                        content_generation: [1; 32],
                        actor_position: position,
                        own_identity,
                        entities: vec![entities::WorldSpatialEntity {
                            entity: entities::EntityRef {
                                identity: own_identity,
                                generation: 1,
                            },
                            kind: entities::EntityKind::Player,
                            display_name: None,
                            motion: None,
                            position,
                            detail: entities::EntityDetail::Actor {
                                direction: wire::world_spatial::StepDirection::South,
                                appearance_ref: 1,
                                health_percent: 100,
                            },
                        }],
                    };
                    (
                        entities::SNAPSHOT_TYPE_WORLD_SPATIAL_ENTITIES_V2,
                        entities::encode_world_spatial_entities_snapshot(&snapshot)
                            .map_err(|error| format!("{error:?}"))?,
                    )
                } else {
                    (
                        wire::world_spatial::SNAPSHOT_TYPE_WORLD_SPATIAL_V1,
                        wire::world_spatial::encode_world_spatial(
                            &wire::world_spatial::WorldSpatialObservation {
                                content_generation: [1; 32],
                                actor_position: position,
                            },
                        ),
                    )
                };
                let overlay = wire::world_object::encode_world_object_overlay_snapshot(&[])
                    .map_err(|e| format!("{e:?}"))?;
                let mut domains = vec![
                    wire::DomainSnapshot {
                        domain_id: wire::world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
                        revision: 1,
                        snapshot_type: spatial_type,
                        payload: &spatial,
                    },
                    wire::DomainSnapshot {
                        domain_id: wire::world_object::STATE_DOMAIN_WORLD_OBJECT_OVERLAY,
                        revision: 1,
                        snapshot_type: wire::world_object::SNAPSHOT_TYPE_WORLD_OBJECT_OVERLAY_V1,
                        payload: &overlay,
                    },
                ];
                if let Some(payload) = loot_snapshot {
                    domains.push(wire::DomainSnapshot {
                        domain_id: loot::STATE_DOMAIN_QUICK_LOOT,
                        revision: 1,
                        snapshot_type: loot::SNAPSHOT_TYPE_QUICK_LOOT_FILTERS_V1,
                        payload,
                    });
                }
                for frame in wire::encode_single_chunk_snapshot(1, 1, 1, &domains)? {
                    write_frame(&mut server, &frame).await?;
                }
                for (index, (kind, request, reply)) in exchanges.into_iter().enumerate() {
                    let frame = read_frame(&mut server).await?;
                    let command = wire::decode_wire_envelope(&frame)?.client_command(1)?;
                    assert_eq!(
                        (command.command_type, command.payload),
                        (kind, request.as_slice())
                    );
                    let reply = wire::encode_command_result(
                        1,
                        index as u64 + 2,
                        command.command_id,
                        CommandStatus::Accepted,
                        &reply,
                    )?;
                    write_frame(&mut server, &reply).await?;
                }
                // Keep the transport live until the client has displayed the last reply.
                assert!(
                    read_frame(&mut server).await.is_err(),
                    "unexpected extra command"
                );
                Ok::<_, Error>(())
            });
            let session = runtime.block_on(Session::admit(
                client,
                Admission {
                    appearance_items: None,
                    schema_revision: 1,
                    character_id: oteryn_session::CharacterId::decode(&id(4))?,
                    admission_material: b"grant",
                    supported_capabilities: selected,
                    client_build_id: "bestiary-gap-test",
                    deadline: Duration::from_secs(5),
                },
            ));
            let session = match session {
                Ok(session) => session,
                Err(error) => {
                    runtime.block_on(peer)??;
                    return Err(error.into());
                }
            };
            let (link, incoming, outbox) = play_channel();
            link.use_shared_frontend();
            let session_task = runtime.spawn(run_session(session, incoming, outbox));
            let mut owner = HostOwner::new(None).map_err(|error| error.to_string())?;
            let mut view = PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?;
            view.use_shared_frontend();
            owner.play = Some(crate::bevy_shell::owner::ActivePlay { view, link });
            owner.phase = Phase::Playing;
            let mut app = App::new();
            app.add_plugins((
                MinimalPlugins,
                bevy::asset::AssetPlugin::default(),
                oteryn_client_ui_bevy::GlobalUiPlugin,
            ))
            .init_asset::<Image>()
            .init_asset::<Font>()
            .init_resource::<InputFocus>()
            .insert_non_send(owner)
            .add_systems(Startup, crate::bevy_shell::ui::setup);
            super::super::modal::install(&mut app);
            super::super::feature_forms::install(&mut app);
            parts::install(&mut app);
            install(&mut app);
            let result = actions(&mut app);
            session_task.abort();
            runtime
                .block_on(async { tokio::time::timeout(Duration::from_secs(5), peer).await })???;
            result
        })?
        .join()
        .map_err(|_| "Bestiary gap scenario panicked")?
}

fn ready(app: &mut App, mut condition: impl FnMut(&mut App) -> bool) -> Result<(), Error> {
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while std::time::Instant::now() < deadline {
        app.update();
        if condition(app) {
            return Ok(());
        }
        std::thread::yield_now();
    }
    Err(format!("native panel did not reach expected state: {}", labels(app)).into())
}

fn link(app: &App) -> Result<&crate::play::PlayLink, Error> {
    app.world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .map(|play| &play.link)
        .ok_or_else(|| "missing active play".into())
}

fn open_bestiary(app: &mut App) -> Result<(), Error> {
    ready(app, |app| {
        link(app).is_ok_and(|link| link.charm_progression_panel().selected)
    })?;
    link(app)?.charm_progression_open();
    for act in [Act::Category("Amphibic".into()), Act::Creature(9)] {
        ready(app, |app| enabled(app, &act))?;
        click(app, &act).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Clicks the picture of the drop and then the entry of its menu with this caption.
fn choose_loot(app: &mut App, definition: u32, caption: &str) -> Result<(), Error> {
    use bevy::picking::{
        backend::HitData,
        events::{Pointer, PointerClick},
        pointer::{Location, PointerButton, PointerId},
    };
    let find = |app: &mut App| {
        let world = app.world_mut();
        world
            .query::<(Entity, &LootTile)>()
            .iter(world)
            .find_map(|(entity, tile)| (tile.0 == definition).then_some(entity))
    };
    ready(app, |app| find(app).is_some())?;
    let entity = find(app).ok_or("loot picture")?;
    app.world_mut().trigger(PointerClick {
        entity,
        pointer: Pointer::new(
            PointerId::Mouse,
            Location {
                target: bevy::camera::NormalizedRenderTarget::None {
                    width: 1280,
                    height: 720,
                },
                position: Vec2::new(400., 300.),
            },
        ),
        button: PointerButton::Primary,
        hit: HitData::new(Entity::PLACEHOLDER, 0., None, None),
        duration: Duration::ZERO,
        count: 1,
    });
    app.update();
    let world = app.world_mut();
    let entry = world
        .query::<(&Text, &ChildOf)>()
        .iter(world)
        .find_map(|(text, parent)| (text.0 == caption).then_some(parent.parent()))
        .ok_or_else(|| format!("no entry {caption}"))?;
    world.trigger(Activate { entity: entry });
    app.update();
    assert!(!labels(app).contains(caption), "the menu closes");
    Ok(())
}

fn catalogue(detail: &str) -> catalogue::Page {
    catalogue::Page {
        next: None,
        categories: vec!["Amphibic".into()],
        cards: vec![catalogue::Card {
            race: 9,
            name: "Toad".into(),
            category: "Amphibic".into(),
            detail: detail.into(),
            ..Default::default()
        }],
    }
}

fn bestiary_opening() -> Result<Vec<Exchange>, Error> {
    Ok(vec![
        (
            84,
            wire::charm_progression::encode_charm_progression_with_totals(
                &wire::charm_progression::CharmProgressionAction::Query,
            )
            .map_err(|e| format!("{e:?}"))?,
            charm_reply(
                wire::charm_progression::CharmProgressionOutcome::Query,
                0,
                (1, None, 10),
                None,
            )
            .map_err(|e| e.to_string())?,
        ),
        (
            84,
            vec![255, 1, 0, 0, 0, 0, 0, 1],
            catalogue::encode_page(&catalogue("")).map_err(|e| format!("{e:?}"))?,
        ),
        (
            84,
            vec![254, 1, 0],
            catalogue::encode_page(&catalogue::Page::default()).map_err(|e| format!("{e:?}"))?,
        ),
    ])
}

#[test]
fn gap_0609_bestiary_quick_loot() -> Result<(), Error> {
    let mut exchanges = bestiary_opening()?;
    exchanges.extend([
        (84, vec![255, 4, 0, 0, 9, 0], catalogue::quick_loot::Page {
            catalogue: catalogue("Health: 20\r\nLoot (base content chances, before session modifiers):\r\nGold coin: 1-2, 10000 ppm\r\n  Toad leg: 1-1, table selection (conditional on parent)\r\n"),
            references: vec![None, NonZeroU32::new(42)],
        }.encode().map_err(|e| format!("{e:?}"))?),
        (114, loot::encode_quick_loot_request(&loot::QuickLootRequest {
            action: loot::QuickLootAction::FilterAdd,
            corpse: None,
            category: None,
            recipient: None,
            recipient_id: None,
            fallback_to_main: false,
            filter_mode: Some(loot::QuickLootFilterMode::Skip),
            filter_definition_ref: Some(42),
        }).map_err(|e| format!("{e:?}"))?, loot::encode_quick_loot_result(&loot::QuickLootResult { items: vec![], committed_corpse_count: None }).map_err(|e| format!("{e:?}"))?),
    ]);
    scenario(&[4, 6, 67, 98, 609], exchanges, |app| {
        open_bestiary(app)?;
        ready(app, |app| hints(app).contains("Toad leg (1)"))?;
        assert!(hints(app).contains("Gold coin (1-2)"));
        choose_loot(app, 42, "Add to Loot List (skipped loot)")?;
        ready(app, |app| {
            link(app).is_ok_and(|link| link.discovery_panel().loot.pending.is_none())
        })?;
        assert!(link(app)?.discovery_panel().loot.skipped.contains(&42));
        Ok(())
    })
}

#[test]
fn gap_0613_animus_mastery_xp() -> Result<(), Error> {
    let mut exchanges = vec![(
        6388,
        vec![0, 0, 0, animus::MAX_ANIMUS_PAGE_KEYS],
        animus::encode_xp_page(230, 1, &["oteryn:creature.toad".into()]).ok_or("Animus XP page")?,
    )];
    exchanges.extend(bestiary_opening()?);
    let detail = catalogue("Health: 20");
    exchanges.extend([
        // The masteries of the opened category.
        (
            6389,
            vec![255, 1, 0, 0, 0, 0, 1],
            catalogue::encode_animus_xp_page(&catalogue(""), &[230])
                .map_err(|e| format!("{e:?}"))?,
        ),
        (
            84,
            vec![255, 1, 0, 0, 9, 0, 0, 1],
            catalogue::encode_page(&detail).map_err(|e| format!("{e:?}"))?,
        ),
        (
            6389,
            vec![255, 1, 0, 0, 9, 0, 0],
            catalogue::encode_animus_xp_page(&detail, &[230]).map_err(|e| format!("{e:?}"))?,
        ),
    ]);
    scenario(&[67, 168, 613], exchanges, |app| {
        open_animus(app)?;
        ready(app, |app| {
            let text = animus_window(app);
            text.contains("animus mastery") && text.contains("toad") && text.contains("+2.30% xp")
        })?;
        close_animus(app)?;
        link(app)?.charm_progression_open();
        let category = Act::Category("Amphibic".into());
        ready(app, |app| enabled(app, &category))?;
        click(app, &category).map_err(|e| e.to_string())?;
        // The grid marks the creature, and the mark says what it yields and how many there are.
        let explained = |app: &mut App| {
            let hints = hints(app);
            hints.contains("You currently benefit from 2.3% bonus experience points.")
                && hints.contains("Animus Masteries unlocked: 1")
        };
        let mark = |app: &mut App| {
            crate::bevy_shell::click_harness::options_page::named(app, "bestiary.mastery")
        };
        ready(app, |app| mark(app).is_some() && explained(app))?;
        click(app, &Act::Creature(9)).map_err(|e| e.to_string())?;
        ready(app, |app| labels(app).contains("Animus Mastery: +2.30% XP"))?;
        assert!(mark(app).is_none() && explained(app));
        Ok(())
    })
}

/// The texts and rows of the open window; without a layout its list draws no rows.
fn animus_window(app: &App) -> String {
    let lines = super::super::feature_forms::shown_lines(app.world());
    lines.join("\n").to_lowercase()
}

fn open_animus(app: &mut App) -> Result<(), Error> {
    ready(app, |app| {
        link(app).is_ok_and(|link| link.animus_panel().selected)
    })?;
    let event = NormalizedInputEvent::Key {
        code: oteryn_input_actions::KeyCode::new(4)?,
        state: ButtonState::Pressed,
        modifiers: Modifiers::one(Modifier::Control)
            .with(Modifier::Alt)
            .with(Modifier::Shift),
        repeat: false,
    };
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .route_input(&[event], false);
    Ok(())
}

fn close_animus(app: &App) -> Result<(), Error> {
    let link = link(app)?;
    let form = crate::play::FeatureForm::all()
        .iter()
        .find(|form| form.title(link).starts_with("Animus Mastery"))
        .ok_or("Animus form")?;
    link.feature_form_close(*form);
    Ok(())
}

#[test]
fn bestiary_animus_legacy_request_bytes() -> Result<(), Error> {
    let mut exchanges = vec![(
        232,
        vec![0, 0, 0, 50],
        vec![1, 0, 1, 4, b't', b'o', b'a', b'd'],
    )];
    exchanges.extend(bestiary_opening()?);
    exchanges.push((
        84,
        vec![255, 1, 0, 0, 9, 0, 0, 1],
        catalogue::encode_page(&catalogue("Health: 20")).map_err(|e| format!("{e:?}"))?,
    ));
    scenario(&[67, 168], exchanges, |app| {
        open_animus(app)?;
        ready(app, |app| animus_window(app).contains("toad"))?;
        assert!(!animus_window(app).contains("+2.30% xp"));
        close_animus(app)?;
        open_bestiary(app)?;
        // The page has its captions before the answer; the answer brings the value.
        ready(app, |app| labels(app).lines().any(|line| line == "20"))?;
        assert!(!labels(app).contains("Animus Mastery:"));
        Ok(())
    })
}

#[test]
fn bestiary_shows_reported_echo_warden_first_defeat() -> Result<(), Error> {
    for (completed, expected) in [
        (None, "Health:"),
        (Some(false), "Echo Warden: not defeated"),
        (Some(true), "Echo Warden: defeated"),
    ] {
        let mut detail = catalogue("Health: 20");
        detail.cards[0].echo_warden_completed = completed;
        let mut exchanges = bestiary_opening()?;
        exchanges.push((
            84,
            vec![255, 1, 0, 0, 9, 0, 0, 1],
            catalogue::encode_page(&detail).map_err(|e| format!("{e:?}"))?,
        ));
        scenario(&[67], exchanges, move |app| {
            open_bestiary(app)?;
            // The page has its captions before the answer; the answer brings the value.
            ready(app, |app| labels(app).lines().any(|line| line == "20"))?;
            let text = labels(app);
            assert!(text.contains(expected), "Missing {expected} in {text}");
            if completed.is_none() {
                assert!(!text.contains("Echo Warden:"));
            }
            Ok(())
        })?;
    }
    Ok(())
}

#[test]
fn bestiary_saved_loot_filter_offers_remove_on_relog() -> Result<(), Error> {
    let definition = NonZeroU32::new(42).ok_or("drop ref")?;
    let mut exchanges = bestiary_opening()?;
    exchanges.extend([
        (
            84,
            vec![255, 4, 0, 0, 9, 0],
            catalogue::quick_loot::Page {
                catalogue: catalogue("Health: 20\r\nLoot (base content chances, before session modifiers):\r\nGold coin: 1-2, 10000 ppm\r\n  Toad leg: 1-1, table selection (conditional on parent)\r\n"),
                references: vec![None, Some(definition)],
            }
            .encode()
            .map_err(|error| format!("{error:?}"))?,
        ),
        (
            114,
            loot::encode_quick_loot_request(&loot::QuickLootRequest {
                action: loot::QuickLootAction::FilterRemove,
                corpse: None,
                category: None,
                recipient: None,
                recipient_id: None,
                fallback_to_main: false,
                filter_mode: Some(loot::QuickLootFilterMode::Skip),
                filter_definition_ref: Some(definition.get()),
            })
            .map_err(|error| format!("{error:?}"))?,
            loot::encode_quick_loot_result(&loot::QuickLootResult { items: vec![], committed_corpse_count: None })
                .map_err(|error| format!("{error:?}"))?,
        ),
    ]);
    // Active mode Skip, skipped ref 42, accepted ref 43.
    let snapshot = &[0x08, 1, 0x12, 1, 42, 0x1a, 1, 43];
    assert!(
        oteryn_session::CLIENT_SUPPORTED_CAPABILITIES
            .contains(&loot::CAPABILITY_QUICK_LOOT_FILTER_SNAPSHOT_V1)
    );
    scenario_with_loot_snapshot(
        &[
            4,
            6,
            67,
            98,
            609,
            loot::CAPABILITY_QUICK_LOOT_FILTER_SNAPSHOT_V1,
        ],
        exchanges,
        Some(snapshot),
        |app| {
            open_bestiary(app)?;
            ready(app, |app| hints(app).contains("Toad leg"))?;
            let mirror = link(app)?.discovery_panel().loot;
            assert_eq!(
                mirror.active_filter_mode,
                Some(loot::QuickLootFilterMode::Skip)
            );
            assert!(mirror.accepted.contains(&43));
            // The saved drop can be removed before any edit.
            choose_loot(app, 42, "Remove from Loot List")?;
            ready(app, |app| {
                link(app).is_ok_and(|link| !link.discovery_panel().loot.skipped.contains(&42))
            })
        },
    )
}
