//! Exercise the app's appearance reducer through an admitted native Session.
use oteryn_client::play::{PlayEvent, PlayLink, play_channel, run_session};
use oteryn_client_ui::appearance::Intent;
use oteryn_protocol_oteryn::{
    ChannelId, CommandStatus, DomainSnapshot, GameSessionId, ServerAcceptedValue, WorldId,
    actor_motion::ActorMotion,
    appearance as wire, chat, decode_wire_envelope, encode_command_result, encode_server_accepted,
    encode_single_chunk_snapshot, encode_state_delta,
    world_object::{self, encode_world_object_overlay_snapshot},
    world_spatial::{ActorPosition, StepDirection},
    world_spatial_entities::{
        self as spatial, EntityDetail, EntityFields, EntityKind, EntityLights,
    },
};
use oteryn_session::{Admission, CharacterId, Session, read_frame, write_frame};
use std::time::Duration;
use tokio::io::DuplexStream;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error + Send + Sync>>;
const CAPS: &[u32] = &[6, 7, 13, 25, 502];
const MOUNT: &str = "oteryn:content.mount.war_bear";
const MOUNT_LOOK: u32 = 370;
const FIRST_SEQUENCE: u64 = 40;
const FIRST_COMMAND: u64 = 7;

#[test]
fn taming_feedback_unlock_apply_remount_and_reload_reach_the_client() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let runtime = oteryn_client_runtime::ClientRuntime::new()?;
            runtime.block_on(async {
                tokio::time::timeout(Duration::from_secs(15), scenario()).await?
            })?
        })?
        .join()
        .map_err(|_| "appearance replay thread panicked")?
}

async fn scenario() -> TestResult {
    let mut snapshot = wire::Snapshot::decode(include_bytes!(
        "../../../crates/protocol-oteryn/tests/fixtures/appearance_snapshot_v1.bin"
    ))
    .map_err(debug)?;
    snapshot.catalogue.selected = None;
    snapshot.catalogue.mounts.clear();
    let outfit = snapshot
        .catalogue
        .outfits
        .first_mut()
        .ok_or("starter outfit")?;
    outfit.permitted_addons = 0;
    let selection = wire::Selection {
        outfit_key: outfit.key.clone(),
        colours: [2, 1, 0, 2],
        addons: 1,
        mount_key: Some(MOUNT.into()),
    };
    let binding = snapshot
        .bindings
        .first_mut()
        .ok_or("own appearance binding")?;
    binding.selection_revision = None;
    let position = ActorPosition {
        x: 0,
        y: 0,
        floor: 7,
    };
    let mut actor = spatial::WorldSpatialEntity {
        motion: Some(ActorMotion::default()),
        display_name: None,
        kind: EntityKind::Player,
        entity: binding.entity,
        position,
        detail: EntityDetail::Actor {
            direction: StepDirection::South,
            appearance_ref: binding.appearance_ref,
            health_percent: 100,
        },
    };
    let initial_look = binding.look.clone();
    let (session, mut peer) = open(&snapshot, actor, 1).await?;
    let (link, incoming, outbox) = play_channel();
    let task = tokio::spawn(run_session(session, incoming, outbox));
    assert_avatar(&link, &initial_look, 0).await?;
    assert!(link.appearance_panel().confirmed.is_none());

    // Crystal 201189f8 data-global/scripts/actions/mounts/mounts.lua:7.
    // Taming's native private feedback and catalogue snapshots are distinct wire messages.
    let failure = chat::ChatLine::Private {
        speaker_name: "Game".into(),
        text: "The bear ran away.".into(),
    };
    let success = chat::ChatLine::Private {
        speaker_name: "Game".into(),
        text: "You tamed the wild bear.".into(),
    };
    send_chat(&mut peer, 41, 1, &failure).await?;
    wait_for("taming failure did not reach chat", || {
        link.chat_panel().lines.as_slice() == std::slice::from_ref(&failure)
    })
    .await?;
    assert!(
        link.appearance_panel()
            .catalogue
            .ok_or("initial catalogue")?
            .mounts
            .is_empty()
    );
    assert!(!link.appearance_panel().pending);

    let mut catalogue = snapshot.catalogue.clone();
    catalogue
        .outfits
        .first_mut()
        .ok_or("unlocked outfit")?
        .permitted_addons = 1;
    catalogue.mounts.push(MOUNT.into());
    send_chat(&mut peer, 42, 2, &success).await?;
    send_catalogue(&mut peer, 43, 1, &catalogue).await?;
    let expected_chat = [failure, success];
    wait_for("taming success did not reach chat", || {
        link.chat_panel().lines == expected_chat
    })
    .await?;
    wait_for("unlocks did not reach the appearance catalogue", || {
        link.appearance_panel().catalogue.as_ref() == Some(&catalogue)
    })
    .await?;
    let unlock_feedback = link.appearance_panel().feedback;
    assert!(unlock_feedback.contains("(Addon "));
    assert!(unlock_feedback.contains("You have unlocked 'War Bear'"));

    for (field, value) in [
        (0, selection.outfit_key.clone()),
        (1, selection.addons.to_string()),
        (2, MOUNT.into()),
        (3, "2,1,0,2".into()),
        (4, "s06-replay".into()),
    ] {
        link.appearance_edit(field, value);
    }
    link.appearance_request(Intent::Apply);
    let frame = read_frame(&mut peer).await?;
    let command = decode_wire_envelope(&frame)?.client_command(1)?;
    assert_eq!(command.command_type, wire::COMMAND_TYPE_APPEARANCE_CHANGE);
    assert_eq!(command.command_id, FIRST_COMMAND);
    assert_eq!(
        wire::Change::decode(command.payload).map_err(debug)?,
        wire::Change {
            context: catalogue.context,
            expected_root_revision: catalogue.root_revision,
            prior: None,
            selection: selection.clone(),
            content_revision: "s06-replay".into(),
        }
    );
    assert!(link.appearance_panel().pending);
    let committed = catalogue.root_revision + 1;
    let result = wire::ChangeResult::Committed(committed)
        .encode()
        .map_err(debug)?;
    write_frame(
        &mut peer,
        &encode_command_result(1, 44, FIRST_COMMAND, CommandStatus::Accepted, &result)?,
    )
    .await?;
    wait_for("appearance stayed pending after committed reply", || {
        !link.appearance_panel().pending
    })
    .await?;

    let look = wire::Look::Outfit {
        look_type: catalogue.outfits.first().ok_or("applied outfit")?.look_type,
        colours: selection.colours,
        addons: selection.addons,
    };
    catalogue.root_revision = committed;
    catalogue.selected = Some(wire::Selected {
        selection,
        revision: committed,
        provenance: "s06-replay".into(),
    });
    let binding = snapshot.bindings.first_mut().ok_or("applied binding")?;
    binding.look = look.clone();
    binding.root_revision = committed;
    binding.selection_revision = Some(committed);
    let mappings = wire::Mappings {
        context: catalogue.context,
        upserts: vec![binding.clone()],
        forgets: vec![],
    };
    write_frame(
        &mut peer,
        &encode_state_delta(
            1,
            45,
            wire::STATE_DOMAIN_APPEARANCE,
            2,
            3,
            wire::DELTA_TYPE_APPEARANCE_MAPPINGS,
            &mappings.encode().map_err(debug)?,
        )?,
    )
    .await?;
    send_catalogue(&mut peer, 46, 3, &catalogue).await?;
    let generation = catalogue.context.content_generation;
    for (base, sequence, mount) in [(1, 47, MOUNT_LOOK), (2, 48, 0), (3, 49, MOUNT_LOOK)] {
        actor.motion = Some(ActorMotion {
            mount_look_type: mount,
            ..ActorMotion::default()
        });
        send_actor(&mut peer, actor, generation, sequence, base).await?;
        assert_avatar(&link, &look, mount).await?;
        assert_eq!(link.appearance_panel().confirmed, catalogue.selected);
        assert!(!link.appearance_panel().pending);
    }
    drop(link);
    task.await?;

    snapshot.catalogue = catalogue;
    let (reloaded, _peer) = open(&snapshot, actor, 2).await?;
    let (link, incoming, outbox) = play_channel();
    let task = tokio::spawn(run_session(reloaded, incoming, outbox));
    assert_avatar(&link, &look, MOUNT_LOOK).await?;
    assert_eq!(
        link.appearance_panel().confirmed,
        snapshot.catalogue.selected
    );
    assert!(!link.appearance_panel().pending);
    drop(link);
    task.await?;
    Ok(())
}

async fn open(
    appearance: &wire::Snapshot,
    actor: spatial::WorldSpatialEntity,
    session_tag: u8,
) -> TestResult<(Session<DuplexStream>, DuplexStream)> {
    let (stream, mut peer) = tokio::io::duplex(64 * 1024);
    write_frame(
        &mut peer,
        &encode_server_accepted(&ServerAcceptedValue {
            game_session_id: GameSessionId::decode(&uuid(session_tag))?,
            world_id: WorldId::decode(&uuid(3))?,
            channel_id: ChannelId::decode(&uuid(4))?,
            connection_generation: 1,
            current_server_sequence: 0,
            next_command_id: FIRST_COMMAND,
            schema_revision: 1,
            selected_capabilities: CAPS,
        })?,
    )
    .await?;
    let visible = spatial::encode_world_spatial_entities_snapshot_with_fields(
        &spatial::WorldSpatialEntitiesSnapshot {
            content_generation: appearance.catalogue.context.content_generation,
            actor_position: actor.position,
            own_identity: actor.entity.identity,
            entities: vec![actor],
        },
        EntityFields::selected(CAPS),
        &EntityLights::new(),
    )
    .map_err(debug)?;
    let overlay = encode_world_object_overlay_snapshot(&[]).map_err(debug)?;
    let rooms = chat::encode_chat_rooms(chat::ChatRoomSet::default());
    let appearance = appearance.encode().map_err(debug)?;
    for frame in encode_single_chunk_snapshot(
        1,
        1,
        FIRST_SEQUENCE,
        &[
            DomainSnapshot {
                domain_id: 1,
                revision: 1,
                snapshot_type: spatial::SNAPSHOT_TYPE_WORLD_SPATIAL_ENTITIES_V2,
                payload: &visible,
            },
            DomainSnapshot {
                domain_id: world_object::STATE_DOMAIN_WORLD_OBJECT_OVERLAY,
                revision: 1,
                snapshot_type: world_object::SNAPSHOT_TYPE_WORLD_OBJECT_OVERLAY_V1,
                payload: &overlay,
            },
            DomainSnapshot {
                domain_id: chat::STATE_DOMAIN_CHAT,
                revision: 1,
                snapshot_type: chat::SNAPSHOT_TYPE_CHAT_V1,
                payload: &rooms,
            },
            DomainSnapshot {
                domain_id: wire::STATE_DOMAIN_APPEARANCE,
                revision: 1,
                snapshot_type: wire::SNAPSHOT_TYPE_APPEARANCE,
                payload: &appearance,
            },
        ],
    )? {
        write_frame(&mut peer, &frame).await?;
    }
    let session = Session::admit(
        stream,
        Admission {
            appearance_items: None,
            character_id: CharacterId::decode(&uuid(5))?,
            schema_revision: 1,
            admission_material: b"s06-client-appearance",
            client_build_id: "s06-client-appearance",
            supported_capabilities: CAPS,
            deadline: Duration::from_secs(3),
        },
    )
    .await?;
    read_frame(&mut peer).await?;
    Ok((session, peer))
}

fn uuid(tag: u8) -> [u8; 16] {
    [
        1, 0x93, 0x4f, 0x10, 0x7c, 0, 0x70, 4, 0x80, 0x5b, 0x3b, 0x11, 0x22, 0x33, 0x44, tag,
    ]
}

async fn send_chat(
    peer: &mut DuplexStream,
    sequence: u64,
    base: u64,
    line: &chat::ChatLine,
) -> TestResult {
    let bytes = chat::encode_chat_line(line).map_err(debug)?;
    write_frame(
        peer,
        &encode_state_delta(
            1,
            sequence,
            chat::STATE_DOMAIN_CHAT,
            base,
            base + 1,
            chat::DELTA_TYPE_CHAT_LINE_V1,
            &bytes,
        )?,
    )
    .await?;
    Ok(())
}

async fn send_catalogue(
    peer: &mut DuplexStream,
    sequence: u64,
    base: u64,
    catalogue: &wire::Catalogue,
) -> TestResult {
    let bytes = catalogue.encode().map_err(debug)?;
    write_frame(
        peer,
        &encode_state_delta(
            1,
            sequence,
            wire::STATE_DOMAIN_APPEARANCE,
            base,
            base + 1,
            wire::DELTA_TYPE_APPEARANCE_CATALOGUE,
            &bytes,
        )?,
    )
    .await?;
    Ok(())
}

async fn send_actor(
    peer: &mut DuplexStream,
    actor: spatial::WorldSpatialEntity,
    content_generation: [u8; 32],
    sequence: u64,
    base: u64,
) -> TestResult {
    let bytes = spatial::encode_world_spatial_entities_delta_with_fields(
        &spatial::WorldSpatialEntitiesDelta {
            content_generation,
            actor_position: actor.position,
            enter: vec![],
            update: vec![actor],
            leave: vec![],
        },
        EntityFields::selected(CAPS),
        &EntityLights::new(),
    )
    .map_err(debug)?;
    write_frame(
        peer,
        &encode_state_delta(
            1,
            sequence,
            1,
            base,
            base + 1,
            spatial::DELTA_TYPE_WORLD_SPATIAL_ENTITIES_V2,
            &bytes,
        )?,
    )
    .await?;
    Ok(())
}

async fn assert_avatar(link: &PlayLink, look: &wire::Look, mount: u32) -> TestResult {
    wait_for("expected outfit and mount did not reach the avatar", || {
        if let Some(PlayEvent::Pushed(update)) = link.poll()
            && let Some(avatars) = update.appearances
        {
            return avatars.iter().any(|avatar| {
                avatar.look.as_ref() == Some(look)
                    && avatar
                        .entity
                        .motion
                        .is_some_and(|motion| motion.mount_look_type == mount)
            });
        }
        false
    })
    .await
}

async fn wait_for(message: &'static str, mut ready: impl FnMut() -> bool) -> TestResult {
    tokio::time::timeout(Duration::from_secs(3), async {
        while !ready() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .map_err(|_| message.into())
}

fn debug(error: impl std::fmt::Debug) -> String {
    format!("{error:?}")
}
