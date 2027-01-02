use super::TestResult;
use crate::play::{
    feature_local_text_messages::view::NoticeKind, mailbox::lock, play_channel, run_session,
};
use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};
use oteryn_session::{Admission, Session, read_frame, test_support::wire, write_frame};
use std::time::Duration;
use tokio::io::DuplexStream;
use wire::{
    actor_motion, analyser, appearance, attack, entity_names, item_view, refusal_detail, world_map,
    world_object, world_spatial, world_spatial_entities as entities,
};

pub(super) const DEADLINE: Duration = Duration::from_secs(5);
pub(super) const CAPS: &[u32] = &[
    entities::CAPABILITY_WORLD_SPATIAL_ENTITIES,
    world_spatial::CAPABILITY_PACED_MOVEMENT_V1,
    appearance::CAPABILITY_APPEARANCE_V1,
    actor_motion::CAPABILITY_ACTOR_MOTION_V1,
];

pub(super) fn id(marker: u8) -> [u8; 16] {
    let mut id = [marker; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    id
}

/// Admits the player with the `others` around it, each with its look type. The others carry
/// appearance references 2, 3 and on, and identities above the player's, in order.
pub(super) async fn send_join(
    peer: &mut DuplexStream,
    caps: &[u32],
    others: &[(entities::WorldSpatialEntity, u32)],
) -> TestResult {
    send_join_with(peer, caps, others, &[[0; 3]], None).await
}

/// The same join with the outfit `palette`, the `map` window that replaces the overlay, and the
/// further state that `caps` select: own name, items and combat.
pub(super) async fn send_join_with(
    peer: &mut DuplexStream,
    caps: &[u32],
    others: &[(entities::WorldSpatialEntity, u32)],
    palette: &[[u8; 3]],
    map: Option<&world_map::WorldMapViewSnapshot>,
) -> TestResult {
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
            selected_capabilities: caps,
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
    let binding = |entity, appearance_ref, look_type| appearance::Binding {
        context,
        appearance_ref,
        entity,
        root_revision: 1,
        condition_revision: 1,
        owner_time_us: 1,
        look: appearance::Look::Outfit {
            look_type,
            colours: [0; 4],
            addons: 0,
        },
        selection_revision: None,
        forge_stacks: None,
    };
    let mut bindings = vec![binding(own, 1, 128)];
    bindings.extend(
        (2..)
            .zip(others)
            .map(|(reference, (other, look_type))| binding(other.entity, reference, *look_type)),
    );
    let mut snapshot = entities::WorldSpatialEntitiesSnapshot {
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
            display_name: caps
                .contains(&entity_names::CAPABILITY_WORLD_SPATIAL_ENTITIES_V2)
                .then(|| entity_names::EntityDisplayName::new("Player"))
                .transpose()
                .map_err(|error| format!("name: {error:?}"))?,
            motion: Some(actor_motion::ActorMotion::default()),
        }],
    };
    snapshot
        .entities
        .extend(others.iter().map(|(other, _)| *other));
    let visibility = entities::encode_world_spatial_entities_snapshot_with_fields(
        &snapshot,
        entities::EntityFields::selected(caps),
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
            palette: palette.to_vec(),
            outfits: vec![appearance::OutfitOption {
                key: "citizen".into(),
                look_type: 128,
                permitted_addons: 0,
            }],
            mounts: Vec::new(),
        },
        high_water: u32::try_from(bindings.len())?,
        bindings,
    }
    .encode()
    .map_err(|error| format!("appearance: {error:?}"))?;
    let inventory = item_view::encode_character_inventory_with_appearances(
        &item_view::CharacterInventory::default(),
        false,
        false,
    )
    .map_err(|error| format!("inventory: {error:?}"))?;
    let container = item_view::encode_open_container(&item_view::OpenContainer::default())
        .map_err(|error| format!("container: {error:?}"))?;
    let combat = attack::encode_actor_combat_state(&attack::ActorCombatState {
        target: None,
        modes: attack::FightModes::DEFAULT,
        in_fight: false,
    })
    .map_err(|error| format!("combat: {error:?}"))?;
    let map = map
        .map(world_map::encode_world_map_snapshot)
        .transpose()
        .map_err(|error| format!("map: {error:?}"))?;
    let domain = |domain_id, revision, snapshot_type, payload| wire::DomainSnapshot {
        domain_id,
        revision,
        snapshot_type,
        payload,
    };
    let mut domains = vec![
        domain(
            world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
            1,
            entities::SNAPSHOT_TYPE_WORLD_SPATIAL_ENTITIES_V2,
            visibility.as_slice(),
        ),
        domain(
            appearance::STATE_DOMAIN_APPEARANCE,
            1,
            appearance::SNAPSHOT_TYPE_APPEARANCE,
            &appearance,
        ),
        map.as_deref().map_or_else(
            || {
                domain(
                    world_object::STATE_DOMAIN_WORLD_OBJECT_OVERLAY,
                    1,
                    world_object::SNAPSHOT_TYPE_WORLD_OBJECT_OVERLAY_V1,
                    &overlay,
                )
            },
            |map| {
                domain(
                    world_map::STATE_DOMAIN_WORLD_MAP_VIEW,
                    1,
                    world_map::SNAPSHOT_TYPE_WORLD_MAP_VIEW_SNAPSHOT_V1,
                    map,
                )
            },
        ),
    ];
    if caps.contains(&item_view::CAPABILITY_ITEM_VIEW_MOVE_V1) {
        domains.extend([
            domain(
                item_view::STATE_DOMAIN_CHARACTER_INVENTORY,
                0,
                item_view::SNAPSHOT_TYPE_CHARACTER_INVENTORY_V1,
                inventory.as_slice(),
            ),
            domain(
                item_view::STATE_DOMAIN_OPEN_CONTAINER,
                0,
                item_view::SNAPSHOT_TYPE_OPEN_CONTAINER_V1,
                &container,
            ),
        ]);
    }
    if caps.contains(&attack::CAPABILITY_ATTACK_V1) {
        domains.push(domain(
            attack::STATE_DOMAIN_ACTOR_COMBAT_STATE,
            1,
            attack::SNAPSHOT_TYPE_ACTOR_COMBAT_STATE_V1,
            &combat,
        ));
    }
    if caps.contains(&analyser::CAPABILITY_ANALYSER_V1) {
        domains.push(domain(
            analyser::STATE_DOMAIN_ACTOR_ANALYSER,
            1,
            analyser::SNAPSHOT_TYPE_ANALYSER_V1,
            &[],
        ));
    }
    domains.sort_unstable_by_key(|domain| domain.domain_id);
    for frame in wire::encode_single_chunk_snapshot(1, 1, 0, &domains)? {
        write_frame(peer, &frame).await?;
    }
    Ok(())
}

pub(super) async fn scenario(world_info: Option<&str>) -> TestResult {
    tokio::time::timeout(DEADLINE, refusal(world_info, false)).await?
}

#[test]
fn negotiated_mount_refusal_reaches_outfit_selector() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> Result<(), String> {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|error| error.to_string())?;
            runtime
                .block_on(async { tokio::time::timeout(DEADLINE, refusal(None, true)).await? })
                .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "mount refusal test panicked")?
        .map_err(Into::into)
}

async fn refusal(world_info: Option<&str>, detailed: bool) -> TestResult {
    let mut caps = CAPS.to_vec();
    if detailed {
        caps.extend([
            refusal_detail::CAPABILITY_REFUSAL_DETAIL_V1,
            refusal_detail::CAPABILITY_COMMAND_REFUSAL_DETAIL_V1,
        ]);
        caps.sort_unstable();
    }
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
                supported_capabilities: &caps,
                deadline: DEADLINE,
            },
        ),
        send_join(&mut peer, &caps, &[]),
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

    let mut payload = Vec::new();
    refusal_detail::append_command_refusal_detail(
        &mut payload,
        &caps,
        refusal_detail::RefusalDetail::NoUsableMount,
    );
    write_frame(
        &mut peer,
        &wire::encode_command_result(
            1,
            1,
            command.command_id,
            wire::CommandStatus::Rejected,
            &payload,
        )?,
    )
    .await?;
    while lock(&link.mailbox).mount_pending.is_some() {
        tokio::task::yield_now().await;
    }
    assert_eq!(link.riding(), Some(false));
    assert_eq!(lock(&link.mailbox).properties.appearance.open, detailed);
    if detailed {
        assert!(link.take_screen_notices(&mut screen_cursor).1.is_empty());
        drop(link);
        task.await?;
        return Ok(());
    }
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

#[test]
fn resume_cannot_enable_mount_refusal_detail_after_legacy_admission() -> TestResult {
    use oteryn_session::{Recovery, SessionError};

    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> Result<(), String> {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|error| error.to_string())?;
            runtime
                .block_on(async {
                    let mut legacy = CAPS.to_vec();
                    legacy.push(refusal_detail::CAPABILITY_REFUSAL_DETAIL_V1);
                    legacy.sort_unstable();
                    let (client, mut peer) = tokio::io::duplex(64 * 1024);
                    let (session, join) = tokio::join!(
                        Session::admit(
                            client,
                            Admission {
                                appearance_items: None,
                                schema_revision: 1,
                                character_id: wire::CharacterId::decode(&id(4))?,
                                admission_material: b"grant",
                                client_build_id: "mount-refusal-test",
                                supported_capabilities: &legacy,
                                deadline: DEADLINE,
                            }
                        ),
                        send_join(&mut peer, &legacy, &[]),
                    );
                    join?;
                    let previous = session?.disconnect();
                    let (client, mut peer) = tokio::io::duplex(4096);
                    let (result, sent) = tokio::join!(
                        Session::resume(
                            client,
                            previous,
                            Recovery {
                                appearance_items: None,
                                schema_revision: 1,
                                reconnect_material: b"resume grant",
                                client_build_id: "mount-refusal-test",
                                deadline: DEADLINE,
                            }
                        ),
                        async {
                            let request = read_frame(&mut peer).await?;
                            let envelope = wire::decode_wire_envelope(&request)?;
                            let request = envelope.client_resume()?;
                            assert_eq!(request.supported_capabilities, legacy.as_slice());
                            legacy.push(refusal_detail::CAPABILITY_COMMAND_REFUSAL_DETAIL_V1);
                            write_frame(
                                &mut peer,
                                &wire::encode_server_resume_accepted(
                                    &wire::ServerResumeAcceptedValue {
                                        game_session_id: wire::GameSessionId::decode(&id(1))?,
                                        connection_generation: 2,
                                        current_server_sequence: 0,
                                        next_command_id: 1,
                                        schema_revision: 1,
                                        selected_capabilities: &legacy,
                                    },
                                )?,
                            )
                            .await?;
                            Ok::<(), Box<dyn std::error::Error + Send + Sync>>(())
                        },
                    );
                    sent?;
                    assert!(matches!(result, Err(SessionError::ResumeSelectionChanged)));
                    Ok::<(), Box<dyn std::error::Error + Send + Sync>>(())
                })
                .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "mount resume test panicked")?
        .map_err(Into::into)
}
