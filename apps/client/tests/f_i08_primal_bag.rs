//! Replay the Primal Bag exchange through the real session and play features.
use oteryn_client::play::{PlayView, play_channel, run_session};
use oteryn_client_ui::world_interaction::menu::{Action, Menu, Target};
use oteryn_protocol_oteryn::{
    self as wire, CommandStatus, DomainSnapshot,
    container_tree::{self, ContainerViewIntent, ContainerViewOutcome},
    item_view,
};
use oteryn_session::{Admission, Session, read_frame, write_frame};
use std::time::Duration;
use tokio::io::DuplexStream;

type Error = Box<dyn std::error::Error + Send + Sync>;
const CAPABILITIES: &[u32] = &[4, 6, 12, 14, 15];
// USE, reply and domain-9 payloads captured from the live dispatch PostgreSQL
// exchange at roll 8000. This peer re-sequences them and sends a delayed duplicate
// while the client opens the empty quiver.
const BAG_INVENTORY: &[u8] = &[
    10, 8, 8, 1, 16, 239, 128, 1, 24, 1, 18, 8, 8, 2, 16, 216, 190, 1, 24, 1,
];
const PRIMAL_USE: &[u8] = &[18, 2, 8, 2];
const PRIMAL_RESULT: &[u8] = &[8, 1];
const QUIVER_INVENTORY: &[u8] = &[
    10, 8, 8, 1, 16, 239, 128, 1, 24, 1, 18, 8, 8, 4, 16, 240, 187, 1, 24, 1,
];

fn id(seed: u8) -> [u8; 16] {
    [
        seed, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, seed,
    ]
}

async fn until(stage: &str, mut condition: impl FnMut() -> bool) -> Result<(), Error> {
    tokio::time::timeout(Duration::from_secs(3), async {
        while !condition() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .map_err(|_| format!("timed out waiting for {stage}"))?;
    Ok(())
}

async fn startup(peer: &mut DuplexStream, before: &[u8]) -> Result<(), Error> {
    use wire::world_spatial_entities as spatial;
    let hello = read_frame(peer).await?;
    assert_eq!(
        wire::decode_wire_envelope(&hello)?
            .client_bootstrap()?
            .supported_capabilities,
        CAPABILITIES,
    );
    let accepted = wire::encode_server_accepted(&wire::ServerAcceptedValue {
        game_session_id: wire::GameSessionId::decode(&id(50))?,
        world_id: wire::WorldId::decode(&id(42))?,
        channel_id: wire::ChannelId::decode(&id(43))?,
        connection_generation: 1,
        current_server_sequence: 40,
        next_command_id: 1,
        schema_revision: 1,
        selected_capabilities: CAPABILITIES,
    })?;
    write_frame(peer, &accepted).await?;
    let position = wire::world_spatial::ActorPosition {
        x: 100,
        y: 200,
        floor: 7,
    };
    let actor = spatial::EntityRef {
        identity: id(41),
        generation: 1,
    };
    let spatial =
        spatial::encode_world_spatial_entities_snapshot(&spatial::WorldSpatialEntitiesSnapshot {
            content_generation: [1; 32],
            actor_position: position,
            own_identity: actor.identity,
            entities: vec![spatial::WorldSpatialEntity {
                entity: actor,
                position,
                kind: spatial::EntityKind::Player,
                motion: None,
                display_name: None,
                detail: spatial::EntityDetail::Actor {
                    direction: wire::world_spatial::StepDirection::South,
                    appearance_ref: 0,
                    health_percent: 100,
                },
            }],
        })
        .map_err(|error| format!("{error:?}"))?;
    let open_containers = container_tree::encode_container_views(&Default::default())
        .map_err(|error| format!("{error:?}"))?;
    let domains = [
        DomainSnapshot {
            domain_id: 1,
            revision: 1,
            snapshot_type: 2,
            payload: &spatial,
        },
        DomainSnapshot {
            domain_id: 2,
            revision: 0,
            snapshot_type: 1,
            payload: &[],
        },
        DomainSnapshot {
            domain_id: 9,
            revision: 1,
            snapshot_type: 1,
            payload: before,
        },
        DomainSnapshot {
            domain_id: 14,
            revision: 1,
            snapshot_type: 1,
            payload: &open_containers,
        },
    ];
    for frame in wire::encode_single_chunk_snapshot(1, 1, 40, &domains)? {
        write_frame(peer, &frame).await?;
    }
    Ok(())
}

#[test]
fn primal_bag_wire_replay_replaces_the_bag_and_displays_the_result_once() -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async {
                    tokio::time::timeout(Duration::from_secs(15), play_exchange()).await?
                })
        })?
        .join()
        .map_err(|_| "client replay thread panicked")?
}

async fn play_exchange() -> Result<(), Error> {
    use wire::world_object::COMMAND_TYPE_USE_INTENT;

    let before = item_view::decode_character_inventory(BAG_INVENTORY)
        .map_err(|error| format!("{error:?}"))?;
    let after = item_view::decode_character_inventory(QUIVER_INVENTORY)
        .map_err(|error| format!("{error:?}"))?;
    let backpack = before.main_backpack.ok_or("recorded backpack")?;
    let [bag] = before.entries.as_slice() else {
        return Err("expected one recorded Primal Bag".into());
    };
    let [quiver] = after.entries.as_slice() else {
        return Err("expected one recorded alicorn quiver".into());
    };
    assert_eq!(after.main_backpack, Some(backpack));
    assert_ne!(bag.handle, quiver.handle);
    assert_eq!(quiver.count.get(), 1);
    let (client, mut peer) = tokio::io::duplex(64 << 10);
    let admission = Session::admit(
        client,
        Admission {
            appearance_items: None,
            schema_revision: 1,
            character_id: wire::CharacterId::decode(&id(41))?,
            admission_material: b"primal-bag-wire",
            client_build_id: "primal-bag-wire",
            supported_capabilities: CAPABILITIES,
            deadline: Duration::from_secs(3),
        },
    );
    let (session, sent) = tokio::join!(admission, startup(&mut peer, BAG_INVENTORY));
    sent?;
    let (link, commands, outbox) = play_channel();
    let worker = tokio::spawn(run_session(session?, commands, outbox));
    until("initial Primal Bag", || {
        link.inventory_panel().rows() == [backpack, *bag]
    })
    .await?;

    let menu = Menu::new(Target::Item(bag.handle), false, false);
    let view = PlayView::new(oteryn_renderer::TileCoord::new(100, 200), 7, &[])?;
    assert!(view.world_context_choose(&link, &menu, Action::Use));
    let request = read_frame(&mut peer).await?;
    let command = wire::decode_wire_envelope(&request)?.client_command(1)?;
    assert_eq!(command.command_id, 1);
    assert_eq!(command.command_type, COMMAND_TYPE_USE_INTENT);
    assert_eq!(command.payload, PRIMAL_USE);
    let result = wire::encode_command_result(1, 41, 1, CommandStatus::Accepted, PRIMAL_RESULT)?;
    write_frame(&mut peer, &result).await?;
    let delta = wire::encode_state_delta(1, 42, 9, 1, 2, 1, QUIVER_INVENTORY)?;
    write_frame(&mut peer, &delta).await?;
    until("reward inventory and USE feedback", || {
        link.inventory_panel().rows() == [backpack, *quiver]
            && link.world_context_feedback().as_deref() == Some("Use: completed")
    })
    .await?;
    assert!(!link.inventory_select(bag.handle));
    assert!(link.inventory_select(quiver.handle));

    // A second local action clears the displayed success. A delayed duplicate
    // of the original USE must leave the new feedback in place.
    assert!(!view.world_context_choose(&link, &menu, Action::Use));
    until("stale handle feedback", || {
        link.world_context_feedback().as_deref() == Some("Target changed")
    })
    .await?;
    assert!(link.inventory_open_container());
    let request = read_frame(&mut peer).await?;
    let command = wire::decode_wire_envelope(&request)?.client_command(1)?;
    assert_eq!(command.command_id, 2);
    assert_eq!(
        command.command_type,
        container_tree::COMMAND_TYPE_CONTAINER_VIEW_INTENT
    );
    assert_eq!(
        container_tree::decode_container_view_intent(command.payload)
            .map_err(|error| format!("{error:?}"))?,
        ContainerViewIntent::Open {
            handle: quiver.handle,
            replace_view: None
        },
    );
    let delayed =
        wire::encode_command_result(1, 43, 1, CommandStatus::DuplicateReplay, PRIMAL_RESULT)?;
    write_frame(&mut peer, &delayed).await?;
    let opened = wire::encode_command_result(
        1,
        44,
        2,
        CommandStatus::Accepted,
        &container_tree::encode_container_view_result(ContainerViewOutcome::Opened),
    )?;
    write_frame(&mut peer, &opened).await?;
    let quiver_view = container_tree::encode_container_views(&container_tree::ContainerViews {
        views: vec![container_tree::ContainerView {
            view_id: 0,
            container_handle: quiver.handle,
            parent_handle: Some(backpack.handle),
            capacity: 12,
            entries: vec![],
            browse: None,
        }],
    })
    .map_err(|error| format!("{error:?}"))?;
    let views = wire::encode_state_delta(1, 45, 14, 1, 2, 1, &quiver_view)?;
    write_frame(&mut peer, &views).await?;
    until("empty quiver panel", || {
        link.container_panel()
            .views
            .as_ref()
            .is_some_and(|views| !views.views.is_empty())
    })
    .await?;
    let panel = link.container_panel();
    let views = panel.views.ok_or("quiver view")?;
    let [view] = views.views.as_slice() else {
        return Err("expected one open quiver".into());
    };
    assert_eq!(view.container_handle, quiver.handle);
    assert!(view.entries.is_empty());
    assert_eq!(
        link.world_context_feedback().as_deref(),
        Some("Target changed")
    );
    assert_eq!(link.inventory_panel().rows(), [backpack, *quiver]);
    drop(link);
    worker.await?;
    Ok(())
}
