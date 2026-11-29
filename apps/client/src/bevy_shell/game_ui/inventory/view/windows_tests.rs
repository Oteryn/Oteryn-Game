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
    let tree = tree_bytes(views)?;
    let domains = [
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
    });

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
    let (link, commands, outbox) = play_channel();
    let mut app = test_app(link)?;
    let task = tokio::spawn(run_session(session?, commands, outbox));
    until(&mut app, |app| {
        let owner = app.world().non_send::<HostOwner>();
        owner
            .play
            .as_ref()
            .and_then(|play| play.link.container_panel().views)
            .is_some()
    })
    .await?;
    Ok((app, peer, task))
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
        app.update();
        if ready(app) {
            return Ok(());
        }
        if tokio::time::Instant::now() >= bound {
            return Err("authoritative container projection did not arrive".into());
        }
        tokio::task::yield_now().await;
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
        assert!(
            page_button(&mut app, "inventory.bulk.open").is_some(),
            "first page"
        );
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
        assert!(
            page_button(&mut app, "inventory.bulk.open").is_some(),
            "second page"
        );
        task.abort();
        Ok(())
    })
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
