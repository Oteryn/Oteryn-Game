use super::*;
use crate::play::{play_channel, run_session};
use oteryn_session::container_tree::{ContainerPage, ContainerView, ContainerViews};
use oteryn_session::test_support::wire::{
    self, DomainSnapshot, world_spatial_entities as entities,
};
use oteryn_session::{Admission, Session, read_frame, write_frame};
use std::future::Future;
use std::time::Duration;
use tokio::io::DuplexStream;

#[path = "windows_tests/live_updates.rs"]
mod live_updates;
#[path = "windows_tests/racks.rs"]
mod racks;
#[path = "windows_tests/recovery_logout.rs"]
mod recovery_logout;

type Error = Box<dyn std::error::Error + Send + Sync>;
const DEADLINE: Duration = Duration::from_secs(5);

fn id(marker: u8) -> [u8; 16] {
    let mut id = [marker; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    id
}

fn item(handle: u64) -> Result<ItemEntry, Error> {
    Ok(ItemEntry {
        appearance_id: 0,
        handle: handle.try_into()?,
        item_definition_ref: 42.try_into()?,
        count: 1.try_into()?,
        sub_type: 0,
    })
}

fn scenario<F: Future<Output = Result<(), Error>>>(
    test: impl FnOnce() -> F + Send + 'static,
) -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async { tokio::time::timeout(DEADLINE, test()).await? })
        })?
        .join()
        .map_err(|_| "container scenario panicked")?
}

async fn fixture(
    extra: &[u32],
    corpse: &wire::item_view::OpenContainer,
    views: &ContainerViews,
) -> Result<(App, DuplexStream, tokio::task::JoinHandle<()>), Error> {
    let (app, peer, task, _) = fixture_for(extra, corpse, views, None).await?;
    Ok((app, peer, task))
}

type RecoveryFixture = (
    App,
    DuplexStream,
    tokio::task::JoinHandle<()>,
    crate::play::Outbox,
);

async fn fixture_for(
    extra: &[u32],
    corpse: &wire::item_view::OpenContainer,
    views: &ContainerViews,
    recovery_character: Option<&str>,
) -> Result<RecoveryFixture, Error> {
    let (client, mut peer) = tokio::io::duplex(64 * 1024);
    let caps = [4, 6, 12, 14]
        .into_iter()
        .chain(extra.iter().copied())
        .collect::<Vec<_>>();
    let position = wire::world_spatial::ActorPosition {
        x: 100,
        y: 100,
        floor: 7,
    };
    let spatial = entities::encode_world_spatial_entities_snapshot_with_item_handles(
        &entities::WorldSpatialEntitiesSnapshot {
            content_generation: [17; 32],
            actor_position: position,
            own_identity: [9; 16],
            entities: vec![entities::WorldSpatialEntity {
                entity: entities::EntityRef {
                    identity: [9; 16],
                    generation: 0,
                },
                kind: entities::EntityKind::Player,
                position,
                detail: entities::EntityDetail::Actor {
                    direction: oteryn_session::StepDirection::South,
                    appearance_ref: 1,
                    health_percent: 100,
                },
                display_name: None,
                motion: None,
            }],
        },
    )
    .map_err(|e| format!("{e:?}"))?;
    let overlay = wire::world_object::encode_world_object_overlay_snapshot(&[])
        .map_err(|e| format!("{e:?}"))?;
    let inventory = wire::item_view::encode_character_inventory(&Default::default())
        .map_err(|e| format!("{e:?}"))?;
    let corpse = wire::item_view::encode_open_container_for(corpse, false, extra.contains(&514))
        .map_err(|e| format!("{e:?}"))?;
    let tree = if extra.contains(&446) {
        racks::rack_bytes(views)?
    } else {
        tree_bytes(views)?
    };
    let mut domains = [
        (1, &spatial),
        (2, &overlay),
        (9, &inventory),
        (11, &corpse),
        (14, &tree),
    ]
    .map(|(domain_id, payload)| DomainSnapshot {
        domain_id,
        revision: 1,
        snapshot_type: if domain_id == 1 {
            entities::SNAPSHOT_TYPE_WORLD_SPATIAL_ENTITIES_V2
        } else {
            1
        },
        payload,
    })
    .to_vec();
    let combat = oteryn_protocol_oteryn::attack::encode_actor_combat_state(
        &oteryn_protocol_oteryn::attack::ActorCombatState {
            target: None,
            modes: oteryn_protocol_oteryn::attack::FightModes::DEFAULT,
            in_fight: false,
        },
    )
    .map_err(|error| format!("{error:?}"))?;
    if extra.contains(&17) {
        domains.push(DomainSnapshot {
            domain_id: oteryn_protocol_oteryn::attack::STATE_DOMAIN_ACTOR_COMBAT_STATE,
            revision: 1,
            snapshot_type: oteryn_protocol_oteryn::attack::SNAPSHOT_TYPE_ACTOR_COMBAT_STATE_V1,
            payload: &combat,
        });
    }

    let admit = Session::admit(
        client,
        Admission {
            appearance_items: None,
            schema_revision: 1,
            character_id: wire::CharacterId::decode(&id(4))?,
            admission_material: b"grant",
            client_build_id: "container-window-test",
            supported_capabilities: &caps,
            deadline: DEADLINE,
        },
    );
    let serve = async {
        read_frame(&mut peer).await?;
        let accepted = wire::encode_server_accepted(&wire::ServerAcceptedValue {
            game_session_id: wire::GameSessionId::decode(&id(1))?,
            world_id: wire::WorldId::decode(&id(2))?,
            channel_id: wire::ChannelId::decode(&id(3))?,
            connection_generation: 1,
            current_server_sequence: 0,
            next_command_id: 1,
            schema_revision: 1,
            selected_capabilities: &caps,
        })?;
        write_frame(&mut peer, &accepted).await?;
        for frame in wire::encode_single_chunk_snapshot(1, 1, 0, &domains)? {
            write_frame(&mut peer, &frame).await?;
        }
        Ok::<_, Error>(())
    };
    let (session, served) = tokio::join!(admit, serve);
    served?;
    let (link, commands, outbox) = recovery_character.map_or_else(play_channel, |character| {
        crate::play::PlayLink::admitted_play_channel(
            "01890a5d-ac96-774b-bcce-b302099a8058",
            character,
        )
    });
    let mut app = test_app(link)?;
    if recovery_character.is_some() {
        crate::bevy_shell::game_ui::proficiency::install(&mut app);
        if extra.contains(&17) {
            app.init_resource::<bevy::input_focus::InputFocus>();
            crate::bevy_shell::game_ui::actions::install(&mut app);
        }
    }
    let task = tokio::spawn(run_session(session?, commands, outbox.clone()));
    until(&mut app, |app| {
        let owner = app.world().non_send::<HostOwner>();
        owner
            .play
            .as_ref()
            .and_then(|play| play.link.container_panel().views)
            .is_some()
    })
    .await?;
    Ok((app, peer, task, outbox))
}

fn test_app(link: crate::play::PlayLink) -> Result<App, Error> {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
        .init_asset::<Image>()
        .init_asset::<Font>()
        .init_resource::<UiScale>()
        .init_resource::<InventoryUi>()
        .insert_non_send(super::super::tests::host(link).map_err(|e| e.to_string())?)
        .add_systems(
            Startup,
            (
                crate::bevy_shell::ui::setup,
                crate::bevy_shell::game_ui::setup,
            )
                .chain(),
        )
        .add_systems(
            Update,
            (crate::bevy_shell::game_ui::project, project).chain(),
        );
    Ok(app)
}

async fn until(app: &mut App, mut ready: impl FnMut(&mut App) -> bool) -> Result<(), Error> {
    let bound = tokio::time::Instant::now() + Duration::from_secs(1);
    loop {
        // Let the session publish on this runtime before Bevy runs the frame.
        tokio::task::yield_now().await;
        app.update();
        if ready(app) {
            return Ok(());
        }
        if tokio::time::Instant::now() >= bound {
            return Err("authoritative container projection did not arrive".into());
        }
    }
}

fn tree_bytes(views: &ContainerViews) -> Result<Vec<u8>, Error> {
    wire::container_tree::encode_container_views(views).map_err(|e| format!("{e:?}").into())
}

fn slot(app: &mut App, entry: ItemEntry) -> Option<(Entity, Slot)> {
    app.world_mut()
        .query::<(Entity, &Slot)>()
        .iter(app.world())
        .find(|(_, slot)| slot.item == Some(entry))
        .map(|(entity, slot)| (entity, *slot))
}

fn page_button(app: &mut App, name: &str) -> Option<Entity> {
    app.world_mut()
        .query::<(Entity, &Name)>()
        .iter(app.world())
        .find_map(|(entity, label)| (label.as_str() == name).then_some(entity))
}

async fn command(
    peer: &mut DuplexStream,
    expected_kind: u32,
    expected_payload: &[u8],
) -> Result<(), Error> {
    let frame = read_frame(peer).await?;
    let command = wire::decode_wire_envelope(&frame)?.client_command(1)?;
    assert_eq!(command.command_type, expected_kind);
    assert_eq!(command.payload, expected_payload);
    Ok(())
}

fn activate_row_action(
    app: &mut App,
    entity: Entity,
    matches: impl Fn(&Control) -> bool,
) -> Result<(), Error> {
    use bevy::picking::{backend::HitData, events::PointerClick, pointer::PointerButton};
    app.world_mut().trigger(PointerClick {
        entity,
        pointer: super::super::tests::pointer(),
        button: PointerButton::Secondary,
        hit: HitData::new(Entity::PLACEHOLDER, 0., None, None),
        duration: Duration::ZERO,
        count: 1,
    });
    app.update();
    let button = app
        .world_mut()
        .query::<(Entity, &Control)>()
        .iter(app.world())
        .find_map(|(entity, control)| matches(control).then_some(entity))
        .ok_or("missing corpse row action")?;
    app.world_mut().trigger(Activate { entity: button });
    Ok(())
}

#[test]
fn gap_0514_corpse_container_48() -> Result<(), Error> {
    scenario(|| async {
        let corpse = wire::item_view::OpenContainer {
            container_handle: Some(100.try_into()?),
            entries: (101..101 + wire::item_view::MAX_CORPSE_CONTAINER_48_ENTRIES as u64)
                .map(item)
                .collect::<Result<_, _>>()?,
        };
        let tail = *corpse.entries.last().ok_or("last corpse row")?;
        let (mut app, mut peer, task) =
            fixture(&[514], &corpse, &ContainerViews::default()).await?;
        let (entity, row) = slot(&mut app, tail).ok_or("missing corpse slot 48 in normal play")?;
        for item in &corpse.entries {
            assert!(slot(&mut app, *item).is_some());
        }
        activate_row_action(
            &mut app,
            entity,
            |control| matches!(control, Control::Open(slot) if *slot == row),
        )?;
        let bytes = wire::container_tree::encode_container_view_intent(
            &wire::container_tree::ContainerViewIntent::Open {
                handle: tail.handle,
                replace_view: None,
            },
        )
        .map_err(|e| format!("{e:?}"))?;
        command(&mut peer, 21, &bytes).await?;
        let result = wire::container_tree::encode_container_view_result(
            wire::container_tree::ContainerViewOutcome::Opened,
        );
        write_frame(
            &mut peer,
            &wire::encode_command_result(1, 1, 1, wire::CommandStatus::Accepted, &result)?,
        )
        .await?;

        // A new authoritative corpse projection still supplies the current source for Use.
        let mut updated = corpse;
        let new_tail = ItemEntry {
            count: 2.try_into()?,
            ..tail
        };
        *updated.entries.last_mut().ok_or("last corpse row")? = new_tail;
        let update = wire::item_view::encode_open_container_for(&updated, false, true)
            .map_err(|e| format!("{e:?}"))?;
        write_frame(
            &mut peer,
            &wire::encode_state_delta(1, 2, 11, 1, 2, 1, &update)?,
        )
        .await?;
        until(&mut app, |app| slot(app, new_tail).is_some()).await?;

        let (entity, row) = slot(&mut app, new_tail).ok_or("updated corpse row")?;
        activate_row_action(&mut app, entity, |control| {
            use oteryn_client_ui::world_interaction::menu::Action;
            matches!(control, Control::Context(slot, Action::Use) if *slot == row)
        })?;
        command(
            &mut peer,
            wire::world_object::COMMAND_TYPE_USE_INTENT,
            &wire::world_object::encode_use_item_intent(new_tail.handle),
        )
        .await?;
        task.abort();
        Ok(())
    })
}

#[test]
fn gap_0606_container_pages() -> Result<(), Error> {
    scenario(|| async {
        let mut views = ContainerViews {
            views: vec![ContainerView {
                view_id: 4,
                container_handle: 100.try_into()?,
                parent_handle: None,
                capacity: 20,
                entries: (101..114).map(item).collect::<Result<_, _>>()?,
                browse: None,
            }],
        };
        let first = views.views[0].entries[0];
        let tail = views.views[0].entries[12];
        let (mut app, mut peer, task) = fixture(&[606], &Default::default(), &views).await?;
        let next = page_button(&mut app, "inventory.container.page.next")
            .ok_or("missing Next page button")?;
        assert!(slot(&mut app, first).is_some());
        assert!(slot(&mut app, tail).is_none());
        app.world_mut().trigger(Activate { entity: next });
        command(&mut peer, 6375, &[4, 12, 0, 12]).await?;
        let page = ContainerPage {
            offset: 12,
            total: 13,
            page_size: 12,
        };
        write_frame(
            &mut peer,
            &wire::encode_command_result(1, 1, 1, wire::CommandStatus::Accepted, &page.encode())?,
        )
        .await?;
        views.views[0].entries = vec![tail];
        write_frame(
            &mut peer,
            &wire::encode_state_delta(1, 2, 14, 1, 2, 1, &tree_bytes(&views)?)?,
        )
        .await?;
        until(&mut app, |app| slot(app, tail).is_some()).await?;
        assert!(slot(&mut app, first).is_none());
        assert!(page_button(&mut app, "inventory.container.page.next").is_none());
        let previous = page_button(&mut app, "inventory.container.page.previous")
            .ok_or("missing Previous page button")?;
        app.world_mut().trigger(Activate { entity: previous });
        command(&mut peer, 6375, &[4, 0, 0, 12]).await?;
        task.abort();
        Ok(())
    })
}

#[test]
fn review_3557_bulk_action_stays_visible_across_container_pages() -> Result<(), Error> {
    scenario(|| async {
        let mut views = ContainerViews {
            views: vec![ContainerView {
                view_id: 4,
                container_handle: 100.try_into()?,
                parent_handle: None,
                capacity: 20,
                entries: (101..114).map(item).collect::<Result<_, _>>()?,
                browse: None,
            }],
        };
        let tail = views.views[0].entries[12];
        let (mut app, mut peer, task) = fixture(&[606], &Default::default(), &views).await?;
        assert!(offers_move_contents(&mut app)?, "first page");
        let next = page_button(&mut app, "inventory.container.page.next").ok_or("Next page")?;
        app.world_mut().trigger(Activate { entity: next });
        command(&mut peer, 6375, &[4, 12, 0, 12]).await?;
        let page = ContainerPage {
            offset: 12,
            total: 13,
            page_size: 12,
        };
        write_frame(
            &mut peer,
            &wire::encode_command_result(1, 1, 1, wire::CommandStatus::Accepted, &page.encode())?,
        )
        .await?;
        views.views[0].entries = vec![tail];
        write_frame(
            &mut peer,
            &wire::encode_state_delta(1, 2, 14, 1, 2, 1, &tree_bytes(&views)?)?,
        )
        .await?;
        until(&mut app, |app| slot(app, tail).is_some()).await?;
        assert!(offers_move_contents(&mut app)?, "second page");
        task.abort();
        Ok(())
    })
}

#[test]
fn move_contents_after_seek_sends_every_stack_in_the_container() -> Result<(), Error> {
    use wire::item_view::{ItemMoveOutcome, ItemMoveSelection, decode_item_move_intent_for};

    scenario(|| async {
        let all = (101..114).map(item).collect::<Result<Vec<_>, _>>()?;
        let tail = all[12];
        let mut views = two_bags(all.clone(), Vec::new())?;
        let (mut app, mut peer, task) = fixture(&[606], &Default::default(), &views).await?;
        app.init_resource::<ButtonInput<KeyCode>>();
        super::super::bulk::install(&mut app);
        activate_named(&mut app, "inventory.container.page.next")?;
        command(&mut peer, 6375, &[4, 12, 0, 12]).await?;
        views.views[0].entries = vec![tail];
        send_page(&mut peer, 1, 1, 1, 12, 12, &views).await?;
        until(&mut app, |app| slot(app, tail).is_some()).await?;
        move_contents(&mut app)?;
        app.update();
        activate_named(&mut app, "inventory.bulk.destination")?;

        let mut next = read_frame(&mut peer).await?;
        let seek = wire::decode_wire_envelope(&next)?.client_command(1)?;
        let (first_command, mut sequence, mut revision) = if seek.command_type == 6375 {
            assert_eq!(seek.payload, &[4, 0, 0, 20]);
            views.views[0].entries.clone_from(&all);
            send_page(&mut peer, 2, 3, 2, 0, 20, &views).await?;
            // The production frame poll consumes the matching projection and continues the move.
            next = poll_frame(&mut app, &mut peer).await?;
            (3, 5, 3)
        } else {
            (2, 3, 2)
        };
        for (command_id, expected) in (first_command..).zip(&all) {
            let request = wire::decode_wire_envelope(&next)?.client_command(1)?;
            assert_eq!(request.command_type, 9);
            assert_eq!(request.command_id, command_id);
            let intent = decode_item_move_intent_for(
                request.payload,
                ItemMoveSelection {
                    container_tree: true,
                    ..Default::default()
                },
            )
            .map_err(|error| format!("{error:?}"))?;
            assert_eq!(intent.source, expected.handle);
            assert_eq!(
                intent.destination,
                ItemMoveDestination::Container(views.views[1].container_handle, None)
            );

            let moved = wire::item_view::encode_item_move_result(ItemMoveOutcome::Moved)
                .map_err(|error| format!("{error:?}"))?;
            write_frame(
                &mut peer,
                &wire::encode_command_result(
                    1,
                    sequence,
                    command_id,
                    wire::CommandStatus::Accepted,
                    &moved,
                )?,
            )
            .await?;
            views.views[0].entries.retain(|entry| entry != expected);
            views.views[1].entries.push(*expected);
            write_frame(
                &mut peer,
                &wire::encode_state_delta(
                    1,
                    sequence + 1,
                    14,
                    revision,
                    revision + 1,
                    1,
                    &tree_bytes(&views)?,
                )?,
            )
            .await?;
            sequence += 2;
            revision += 1;
            if *expected != tail {
                next = read_frame(&mut peer).await?;
            }
        }
        until(&mut app, |app| {
            let owner = app.world().non_send::<HostOwner>();
            owner.play.as_ref().is_some_and(|play| {
                !play.link.item_movement().pending
                    && play.link.container_panel().views.as_ref() == Some(&views)
            })
        })
        .await?;
        task.abort();
        Ok(())
    })
}

#[test]
fn rate_limited_background_seek_retries_without_staling_the_unchanged_bag() -> Result<(), Error> {
    use oteryn_client_ui::inventory::movement::DragItem;
    use wire::{
        container_tree::{
            ContainerViewIntent, ContainerViewOutcome, encode_container_view_intent,
            encode_container_view_result,
        },
        item_view::{
            ItemMoveIntent, ItemMoveOutcome, ItemMoveSelection, encode_item_move_intent_for,
            encode_item_move_result,
        },
    };

    scenario(|| async {
        let all = (101..114).map(item).collect::<Result<Vec<_>, _>>()?;
        let tail = all[12];
        let moved = item(201)?;
        let mut views = two_bags(all, vec![moved])?;
        let (mut app, mut peer, task) = fixture(&[606], &Default::default(), &views).await?;

        tokio::time::pause();
        activate_named(&mut app, "inventory.container.page.next")?;
        command(&mut peer, 6375, &[4, 12, 0, 12]).await?;
        let first_view_receipt = tokio::time::Instant::now();
        views.views[0].entries = vec![tail];
        send_page(&mut peer, 1, 1, 1, 12, 12, &views).await?;
        wait_for_page_result(&mut app).await?;
        assert!(slot(&mut app, tail).is_some());

        // Stale opens count towards the server's view-command window and emit no projection.
        let gone = item(999)?.handle;
        let open = encode_container_view_intent(&ContainerViewIntent::Open {
            handle: gone,
            replace_view: None,
        })
        .map_err(|error| format!("{error:?}"))?;
        for command_id in 2..=10 {
            assert!(play_link(&app)?.container_open(gone));
            command(&mut peer, 21, &open).await?;
            write_frame(
                &mut peer,
                &wire::encode_command_result(
                    1,
                    command_id + 1,
                    command_id,
                    wire::CommandStatus::Accepted,
                    &encode_container_view_result(ContainerViewOutcome::Stale),
                )?,
            )
            .await?;
            wait_for_page_result(&mut app).await?;
        }

        let link = play_link(&app)?;
        assert!(link.item_drag_begin(DragItem {
            handle: moved.handle,
            count: 1,
            equipped: false
        }));
        link.item_drag_drop(Some(ItemMoveDestination::MainBackpack));
        let intent = encode_item_move_intent_for(
            &ItemMoveIntent {
                source: moved.handle,
                destination: ItemMoveDestination::MainBackpack,
            },
            ItemMoveSelection {
                container_tree: true,
                ..Default::default()
            },
        )
        .map_err(|error| format!("{error:?}"))?;
        command(&mut peer, 9, &intent).await?;
        let result = encode_item_move_result(ItemMoveOutcome::Moved)
            .map_err(|error| format!("{error:?}"))?;
        write_frame(
            &mut peer,
            &wire::encode_command_result(1, 12, 11, wire::CommandStatus::Accepted, &result)?,
        )
        .await?;
        views.views[1].entries.clear();
        write_frame(
            &mut peer,
            &wire::encode_state_delta(1, 13, 14, 2, 3, 1, &tree_bytes(&views)?)?,
        )
        .await?;

        let frame = poll_frame(&mut app, &mut peer).await?;
        let probe = wire::decode_wire_envelope(&frame)?.client_command(1)?;
        assert_eq!(probe.command_type, 6375);
        assert_eq!(probe.command_id, 12);
        assert!(first_view_receipt.elapsed() < Duration::from_secs(1));
        let refusal_sent = tokio::time::Instant::now();
        // The command-6375 rate-limit response is REJECTED with an empty payload.
        write_frame(
            &mut peer,
            &wire::encode_command_result(1, 14, 12, wire::CommandStatus::Rejected, &[])?,
        )
        .await?;
        wait_for_page_result(&mut app).await?;
        let feedback = "Container page request refused. Retrying…";
        assert!(
            app.world_mut()
                .query::<&Text>()
                .iter(app.world())
                .any(|text| text.0 == feedback)
        );
        let stayed_fresh = !play_link(&app)?.container_panel().page_needs_refresh(4);
        let retry = tokio::time::timeout(Duration::from_secs(2), poll_frame(&mut app, &mut peer))
            .await
            .map_err(|_| "background seek was never retried after the rate-limit refusal")??;
        assert!(refusal_sent.elapsed() >= Duration::from_secs(1));
        let retry = wire::decode_wire_envelope(&retry)?.client_command(1)?;
        assert_eq!(retry.command_type, 6375);
        assert_eq!(retry.command_id, 13);
        assert_eq!(retry.payload, probe.payload);
        assert_eq!(retry.payload, &[4, 12, 0, 12]);
        send_page(&mut peer, 13, 15, 3, 12, 12, &views).await?;
        wait_for_page_result(&mut app).await?;
        assert!(
            app.world_mut()
                .query::<&Text>()
                .iter(app.world())
                .all(|text| text.0 != feedback)
        );
        assert!(
            stayed_fresh,
            "bag A was unchanged in the item-move projection"
        );
        assert!(slot(&mut app, tail).is_some());
        let panel = play_link(&app)?.container_panel();
        assert!(!panel.page_needs_refresh(4));
        assert_eq!(
            panel
                .current()
                .and_then(|view| panel.page(view))
                .map(|page| page.offset),
            Some(12)
        );
        task.abort();
        Ok(())
    })
}

async fn wait_for_page_result(app: &mut App) -> Result<(), Error> {
    let mut poll = tokio::time::interval(Duration::from_millis(10));
    loop {
        poll.tick().await;
        app.update();
        if !play_link(app)?.container_panel().pending {
            return Ok(());
        }
    }
}

fn play_link(app: &App) -> Result<&crate::play::PlayLink, Error> {
    Ok(&app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link)
}

fn two_bags(first: Vec<ItemEntry>, second: Vec<ItemEntry>) -> Result<ContainerViews, Error> {
    Ok(ContainerViews {
        views: [(4, 100_u64, first), (5, 200, second)]
            .into_iter()
            .map(|(view_id, handle, entries)| {
                Ok(ContainerView {
                    view_id,
                    container_handle: handle.try_into()?,
                    parent_handle: None,
                    capacity: 20,
                    entries,
                    browse: None,
                })
            })
            .collect::<Result<_, Error>>()?,
    })
}

fn activate_named(app: &mut App, name: &str) -> Result<(), Error> {
    let entity = page_button(app, name).ok_or_else(|| format!("missing button {name}"))?;
    app.world_mut().trigger(Activate { entity });
    Ok(())
}

/// Chooses "Move Contents ..." in the menu of the first bag's window.
fn move_contents(app: &mut App) -> Result<(), Error> {
    app.init_resource::<container_menu::OpenMenu>();
    activate_named(app, "inventory.container.4.menu")?;
    app.update();
    activate_named(app, "inventory.bulk.open")
}
fn offers_move_contents(app: &mut App) -> Result<bool, Error> {
    app.init_resource::<container_menu::OpenMenu>();
    activate_named(app, "inventory.container.4.menu")?;
    app.update();
    let offered = page_button(app, "inventory.bulk.open").is_some();
    let layer = app
        .world_mut()
        .resource_mut::<container_menu::OpenMenu>()
        .0
        .take()
        .ok_or("menu")?;
    app.world_mut().despawn(layer);
    app.update();
    Ok(offered)
}

async fn send_page(
    peer: &mut DuplexStream,
    command: u64,
    sequence: u64,
    revision: u64,
    offset: u16,
    page_size: u8,
    views: &ContainerViews,
) -> Result<(), Error> {
    let page = ContainerPage {
        offset,
        total: 13,
        page_size,
    };
    write_frame(
        peer,
        &wire::encode_command_result(
            1,
            sequence,
            command,
            wire::CommandStatus::Accepted,
            &page.encode(),
        )?,
    )
    .await?;
    write_frame(
        peer,
        &wire::encode_state_delta(
            1,
            sequence + 1,
            14,
            revision,
            revision + 1,
            1,
            &tree_bytes(views)?,
        )?,
    )
    .await?;
    Ok(())
}

async fn poll_frame(app: &mut App, peer: &mut DuplexStream) -> Result<Vec<u8>, Error> {
    // Keep one read alive across updates so partial frames are never discarded.
    let read = read_frame(peer);
    tokio::pin!(read);
    let mut poll = tokio::time::interval(Duration::from_millis(10));
    loop {
        app.update();
        tokio::select! {
            frame = &mut read => return Ok(frame?),
            _ = poll.tick() => {}
        }
    }
}

#[test]
fn review_3557_removing_an_unseen_stack_refreshes_container_page_bounds() -> Result<(), Error> {
    scenario(|| async {
        let mut views = ContainerViews {
            views: vec![ContainerView {
                view_id: 4,
                container_handle: 100.try_into()?,
                parent_handle: None,
                capacity: 20,
                entries: (101..114).map(item).collect::<Result<_, _>>()?,
                browse: None,
            }],
        };
        let tail = views.views[0].entries[12];
        let (mut app, mut peer, task) = fixture(&[606], &Default::default(), &views).await?;
        let next = page_button(&mut app, "inventory.container.page.next").ok_or("Next page")?;
        app.world_mut().trigger(Activate { entity: next });
        command(&mut peer, 6375, &[4, 12, 0, 12]).await?;
        let page = ContainerPage {
            offset: 12,
            total: 13,
            page_size: 12,
        };
        write_frame(
            &mut peer,
            &wire::encode_command_result(1, 1, 1, wire::CommandStatus::Accepted, &page.encode())?,
        )
        .await?;
        let first = std::mem::replace(&mut views.views[0].entries, vec![tail]);
        write_frame(
            &mut peer,
            &wire::encode_state_delta(1, 2, 14, 1, 2, 1, &tree_bytes(&views)?)?,
        )
        .await?;
        until(&mut app, |app| slot(app, tail).is_some()).await?;
        let previous =
            page_button(&mut app, "inventory.container.page.previous").ok_or("Previous page")?;
        app.world_mut().trigger(Activate { entity: previous });
        command(&mut peer, 6375, &[4, 0, 0, 12]).await?;
        let page = ContainerPage { offset: 0, ..page };
        write_frame(
            &mut peer,
            &wire::encode_command_result(1, 3, 2, wire::CommandStatus::Accepted, &page.encode())?,
        )
        .await?;
        views.views[0].entries = first[..12].to_vec();
        let bytes = tree_bytes(&views)?;
        write_frame(
            &mut peer,
            &wire::encode_state_delta(1, 4, 14, 2, 3, 1, &bytes)?,
        )
        .await?;
        until(&mut app, |app| {
            page_button(app, "inventory.container.page.next").is_some()
        })
        .await?;

        // The server removed the only stack on page two. Page one's rows are byte-identical.
        write_frame(
            &mut peer,
            &wire::encode_state_delta(1, 5, 14, 3, 4, 1, &bytes)?,
        )
        .await?;
        until(&mut app, |app| {
            page_button(app, "inventory.container.page.next").is_none()
        })
        .await
        .map_err(|_| "Next still points at the removed page")?;
        command(&mut peer, 6375, &[4, 0, 0, 12]).await?;
        let page = ContainerPage { total: 12, ..page };
        write_frame(
            &mut peer,
            &wire::encode_command_result(1, 6, 3, wire::CommandStatus::Accepted, &page.encode())?,
        )
        .await?;
        write_frame(
            &mut peer,
            &wire::encode_state_delta(1, 7, 14, 4, 5, 1, &bytes)?,
        )
        .await?;
        until(&mut app, |app| {
            let owner = app.world().non_send::<HostOwner>();
            owner.play.as_ref().is_some_and(|play| {
                let panel = play.link.container_panel();
                panel.current().and_then(|view| panel.page(view)) == Some(page)
            })
        })
        .await?;
        assert!(page_button(&mut app, "inventory.container.page.next").is_none());
        task.abort();
        Ok(())
    })
}

#[test]
fn container_tree_legacy_close_uses_original_bytes() -> Result<(), Error> {
    scenario(|| async {
        let tail = item(113)?;
        let views = ContainerViews {
            views: vec![ContainerView {
                view_id: 4,
                container_handle: 100.try_into()?,
                parent_handle: None,
                capacity: 20,
                entries: (101..114).map(item).collect::<Result<_, _>>()?,
                browse: None,
            }],
        };
        let (mut app, mut peer, task) = fixture(&[], &Default::default(), &views).await?;
        assert!(slot(&mut app, tail).is_some());
        assert!(page_button(&mut app, "inventory.container.page.next").is_none());
        let entity = app
            .world_mut()
            .query::<(Entity, &Control)>()
            .iter(app.world())
            .find_map(|(entity, control)| {
                matches!(control, Control::Close { view: 4, .. }).then_some(entity)
            })
            .ok_or("missing legacy Close button")?;
        app.world_mut().trigger(Activate { entity });
        command(&mut peer, 21, &[0x12, 0x02, 0x08, 0x04]).await?;
        task.abort();
        Ok(())
    })
}
