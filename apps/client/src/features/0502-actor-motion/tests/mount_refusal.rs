use super::TestResult;
use crate::play::{
    feature_local_text_messages::view::NoticeKind, mailbox::lock, play_channel, run_session,
};
use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};
use oteryn_session::{Admission, Session, read_frame, test_support::wire, write_frame};
use std::time::Duration;
use tokio::io::DuplexStream;
use wire::{
    actor_motion, appearance, world_object, world_spatial, world_spatial_entities as entities,
};

const DEADLINE: Duration = Duration::from_secs(5);
const CAPS: &[u32] = &[
    entities::CAPABILITY_WORLD_SPATIAL_ENTITIES,
    world_spatial::CAPABILITY_PACED_MOVEMENT_V1,
    appearance::CAPABILITY_APPEARANCE_V1,
    actor_motion::CAPABILITY_ACTOR_MOTION_V1,
];

fn id(marker: u8) -> [u8; 16] {
    let mut id = [marker; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    id
}

async fn send_join(peer: &mut DuplexStream) -> TestResult {
    read_frame(peer).await?;
    write_frame(
        peer,
        &wire::encode_server_accepted(&wire::ServerAcceptedValue {
            game_session_id: wire::GameSessionId::decode(&id(1))?,
            world_id: wire::WorldId::decode(&id(2))?,
            channel_id: wire::ChannelId::decode(&id(3))?,
            connection_generation: 1,
            current_server_sequence: 0,
            next_command_id: 1,
            schema_revision: 1,
            selected_capabilities: CAPS,
        })?,
    )
    .await?;
    let position = world_spatial::ActorPosition {
        x: 100,
        y: 100,
        floor: 7,
    };
    let own = entities::EntityRef {
        identity: id(4),
        generation: 1,
    };
    let context = appearance::Context {
        content_generation: [1; 32],
        cosmetics_digest: [2; 32],
    };
    let snapshot = entities::WorldSpatialEntitiesSnapshot {
        content_generation: context.content_generation,
        actor_position: position,
        own_identity: own.identity,
        entities: vec![entities::WorldSpatialEntity {
            entity: own,
            position,
            kind: entities::EntityKind::Player,
            detail: entities::EntityDetail::Actor {
                direction: world_spatial::StepDirection::South,
                appearance_ref: 1,
                health_percent: 100,
            },
            display_name: None,
            motion: Some(actor_motion::ActorMotion::default()),
        }],
    };
    let visibility = entities::encode_world_spatial_entities_snapshot_with_fields(
        &snapshot,
        entities::EntityFields::selected(CAPS),
        &entities::EntityLights::new(),
    )
    .map_err(|error| format!("visibility: {error:?}"))?;
    let overlay = world_object::encode_world_object_overlay_snapshot(&[])
        .map_err(|error| format!("overlay: {error:?}"))?;
    let appearance = appearance::Snapshot {
        catalogue: appearance::Catalogue {
            context,
            root_revision: 1,
            selected: None,
            palette: vec![[0; 3]],
            outfits: vec![appearance::OutfitOption {
                key: "citizen".into(),
                look_type: 128,
                permitted_addons: 0,
            }],
            mounts: Vec::new(),
        },
        bindings: vec![appearance::Binding {
            context,
            appearance_ref: 1,
            entity: own,
            root_revision: 1,
            condition_revision: 1,
            owner_time_us: 1,
            look: appearance::Look::Outfit {
                look_type: 128,
                colours: [0; 4],
                addons: 0,
            },
            selection_revision: None,
            forge_stacks: None,
        }],
        high_water: 1,
    }
    .encode()
    .map_err(|error| format!("appearance: {error:?}"))?;
    for frame in wire::encode_single_chunk_snapshot(
        1,
        1,
        0,
        &[
            wire::DomainSnapshot {
                domain_id: world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
                revision: 1,
                snapshot_type: entities::SNAPSHOT_TYPE_WORLD_SPATIAL_ENTITIES_V2,
                payload: &visibility,
            },
            wire::DomainSnapshot {
                domain_id: world_object::STATE_DOMAIN_WORLD_OBJECT_OVERLAY,
                revision: 1,
                snapshot_type: world_object::SNAPSHOT_TYPE_WORLD_OBJECT_OVERLAY_V1,
                payload: &overlay,
            },
            wire::DomainSnapshot {
                domain_id: appearance::STATE_DOMAIN_APPEARANCE,
                revision: 1,
                snapshot_type: appearance::SNAPSHOT_TYPE_APPEARANCE,
                payload: &appearance,
            },
        ],
    )? {
        write_frame(peer, &frame).await?;
    }
    Ok(())
}

pub(super) async fn scenario(world_info: Option<&str>) -> TestResult {
    tokio::time::timeout(DEADLINE, refusal(world_info)).await?
}

async fn refusal(world_info: Option<&str>) -> TestResult {
    let (client, mut peer) = tokio::io::duplex(64 * 1024);
    let (session, joined) = tokio::join!(
        Session::admit(
            client,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: wire::CharacterId::decode(&id(4))?,
                admission_material: b"grant",
                client_build_id: "mount-refusal-test",
                supported_capabilities: CAPS,
                deadline: DEADLINE,
            },
        ),
        send_join(&mut peer),
    );
    joined?;
    let (link, commands, outbox) = play_channel();
    let task = tokio::spawn(run_session(session?, commands, outbox));
    let (probe_result, updates) = tokio::sync::watch::channel(None);
    let receiver = world_info.map(|_| tokio::spawn(link.receive_world_info(updates)));
    while link.riding() != Some(false) {
        tokio::task::yield_now().await;
    }
    let ctrl_r = NormalizedInputEvent::Key {
        code: KeyCode::new(21)?,
        state: ButtonState::Pressed,
        modifiers: Modifiers::one(Modifier::Control),
        repeat: false,
    };
    let mut screen_cursor = None;
    assert!(link.mount_input(std::slice::from_ref(&ctrl_r)));
    let frame = read_frame(&mut peer).await?;
    let command = wire::decode_wire_envelope(&frame)?.client_command(1)?;
    assert_eq!(command.command_type, actor_motion::COMMAND_TYPE_MOUNT);
    assert_eq!(command.payload, actor_motion::encode_mount(true));
    assert!(link.take_screen_notices(&mut screen_cursor).1.is_empty());

    // Mount routing returns an empty Rejected result when appearance has no usable mount.
    write_frame(
        &mut peer,
        &wire::encode_command_result(1, 1, command.command_id, wire::CommandStatus::Rejected, &[])?,
    )
    .await?;
    while lock(&link.mailbox).mount_pending.is_some() {
        tokio::task::yield_now().await;
    }
    assert_eq!(link.riding(), Some(false));
    if let (Some(text), Some(receiver)) = (world_info, receiver) {
        probe_result.send(Some(text.to_owned()))?;
        receiver.await?;
    }
    let (_, notices) = link.take_screen_notices(&mut screen_cursor);
    assert_eq!(
        notices
            .iter()
            .map(|notice| notice.text.as_str())
            .collect::<Vec<_>>(),
        std::iter::once(tr!("Sorry, not possible."))
            .chain(world_info)
            .collect::<Vec<_>>(),
    );
    assert!(link.take_screen_notices(&mut screen_cursor).1.is_empty());
    assert_eq!(
        notices.front().map(|notice| notice.kind),
        Some(NoticeKind::System)
    );
    drop(link);
    task.await?;
    Ok(())
}
