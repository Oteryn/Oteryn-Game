use super::*;
use bevy::time::TimeUpdateStrategy;
use oteryn_session::test_support::wire::{
    self, DomainSnapshot, actor_spell, attack, target_move, world_spatial_entities as spatial,
    zones_nologout,
};
use oteryn_session::{Admission, CLIENT_SUPPORTED_CAPABILITIES, Session};
use std::time::Duration;
use tokio::io::DuplexStream;

#[path = "live_state_tests/batch27_scope.rs"]
mod batch27_scope;
#[path = "live_state_tests/combat_column.rs"]
mod combat_column;
#[path = "live_state_tests/rows.rs"]
mod rows;

pub(in crate::bevy_shell::game_ui) type TestResult = Result<(), Box<dyn std::error::Error>>;
const DEADLINE: Duration = Duration::from_secs(5);
const POSITION: oteryn_session::ActorPosition = oteryn_session::ActorPosition {
    x: 100,
    y: 100,
    floor: 7,
};
const CONTENT: [u8; 32] = [17; 32];
const TARGET: EntityRef = EntityRef {
    identity: id(2),
    generation: 7,
};

const fn id(byte: u8) -> [u8; 16] {
    let mut id = [byte; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    id
}

fn player(entity: EntityRef, x: i32) -> WorldSpatialEntity {
    WorldSpatialEntity {
        entity,
        position: oteryn_session::ActorPosition { x, ..POSITION },
        kind: spatial::EntityKind::Player,
        motion: None,
        display_name: None,
        detail: spatial::EntityDetail::Actor {
            direction: oteryn_session::StepDirection::South,
            appearance_ref: 1,
            health_percent: 100,
        },
    }
}

async fn admission(
    capability: u32,
) -> Result<(Session<DuplexStream>, DuplexStream), Box<dyn std::error::Error>> {
    admit(&[6, capability], &[]).await
}

pub(in crate::bevy_shell::game_ui) async fn admit(
    caps: &[u32],
    extra_domains: &[DomainSnapshot<'_>],
) -> Result<(Session<DuplexStream>, DuplexStream), Box<dyn std::error::Error>> {
    let own = EntityRef {
        identity: id(1),
        generation: 1,
    };
    let fields = spatial::EntityFields::selected(caps);
    let mut entities = vec![player(own, POSITION.x), player(TARGET, POSITION.x + 1)];
    if fields.display_names {
        for (entity, name) in entities.iter_mut().zip(["Knight", "Ally"]) {
            entity.display_name = Some(
                wire::entity_names::EntityDisplayName::new(name)
                    .map_err(oteryn_session::SessionError::WorldSpatial)?,
            );
        }
    }
    // Each look of the appearance domain has its own reference.
    if caps.contains(&wire::appearance::CAPABILITY_APPEARANCE_V1)
        && let spatial::EntityDetail::Actor { appearance_ref, .. } = &mut entities[1].detail
    {
        *appearance_ref = 2;
    }
    let spatial = spatial::encode_world_spatial_entities_snapshot_with_fields(
        &spatial::WorldSpatialEntitiesSnapshot {
            content_generation: CONTENT,
            actor_position: POSITION,
            own_identity: own.identity,
            entities,
        },
        spatial::EntityFields {
            display_names: fields.display_names,
            health_hidden: fields.health_hidden,
            native_icons: fields.native_icons,
            ..spatial::EntityFields::selected(&[])
        },
        &spatial::EntityLights::new(),
    )
    .map_err(oteryn_session::SessionError::WorldSpatial)?;
    let overlay = wire::world_object::encode_world_object_overlay_snapshot(&[])
        .map_err(oteryn_session::SessionError::WorldObject)?;
    let accepted = wire::encode_server_accepted(&wire::ServerAcceptedValue {
        game_session_id: wire::GameSessionId::decode(&id(3))?,
        world_id: wire::WorldId::decode(&id(4))?,
        channel_id: wire::ChannelId::decode(&id(5))?,
        connection_generation: 1,
        current_server_sequence: 0,
        next_command_id: 1,
        schema_revision: 1,
        selected_capabilities: caps,
    })?;
    let mut domains = vec![DomainSnapshot {
        domain_id: wire::world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
        revision: 1,
        snapshot_type: spatial::SNAPSHOT_TYPE_WORLD_SPATIAL_ENTITIES_V2,
        payload: &spatial,
    }];
    if !caps.contains(&oteryn_protocol_oteryn::world_map::CAPABILITY_WORLD_MAP_VIEW_V1) {
        domains.push(DomainSnapshot {
            domain_id: wire::world_object::STATE_DOMAIN_WORLD_OBJECT_OVERLAY,
            revision: 1,
            snapshot_type: wire::world_object::SNAPSHOT_TYPE_WORLD_OBJECT_OVERLAY_V1,
            payload: &overlay,
        });
    }
    domains.extend_from_slice(extra_domains);
    let frames = wire::encode_single_chunk_snapshot(1, 1, 0, &domains)?;
    let (client, mut peer) = tokio::io::duplex(64 * 1024);
    let server = async {
        let hello = oteryn_session::read_frame(&mut peer).await?;
        let envelope = wire::decode_wire_envelope(&hello)?;
        let offered = envelope.client_bootstrap()?;
        for capability in caps {
            assert!(
                offered.supported_capabilities.contains(capability),
                "the native bootstrap must offer capability {capability}"
            );
        }
        oteryn_session::write_frame(&mut peer, &accepted).await?;
        for frame in frames {
            oteryn_session::write_frame(&mut peer, &frame).await?;
        }
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    // The offer of the native sign-in.
    let mut supported = CLIENT_SUPPORTED_CAPABILITIES.to_vec();
    supported.extend(crate::native_entry::NATIVE_CAPABILITIES);
    supported.sort_unstable();
    let admission = Session::admit(
        client,
        Admission {
            appearance_items: None,
            schema_revision: 1,
            character_id: wire::CharacterId::decode(&own.identity)?,
            admission_material: b"native-battle-vitals-regression",
            client_build_id: "native-battle-vitals-regression",
            supported_capabilities: &supported,
            // The deadline of the real client: a slow client start must not end the session.
            deadline: oteryn_session_tcp::connection::CONNECT_DEADLINE,
        },
    );
    let (session, server) = tokio::join!(admission, server);
    server?;
    Ok((session?, peer))
}

pub(in crate::bevy_shell::game_ui) async fn command(
    peer: &mut (impl tokio::io::AsyncRead + Unpin),
    id: u64,
    kind: u32,
    payload: &[u8],
) -> TestResult {
    let frame = tokio::time::timeout(DEADLINE, async {
        loop {
            let frame = oteryn_session::read_frame(peer).await?;
            let message = wire::decode_wire_envelope(&frame)?.message_type();
            if message != wire::MessageType::LivenessAck {
                return Ok::<_, oteryn_session::SessionError>(frame);
            }
        }
    })
    .await
    .map_err(|_| format!("native command {kind} did not reach the session"))??;
    let command = wire::decode_wire_envelope(&frame)?.client_command(1)?;
    assert_eq!(
        (command.command_id, command.command_type, command.payload),
        (id, kind, payload)
    );
    Ok(())
}

async fn result(peer: &mut DuplexStream, id: u64, sequence: u64, payload: &[u8]) -> TestResult {
    let frame =
        wire::encode_command_result(1, sequence, id, wire::CommandStatus::Accepted, payload)?;
    oteryn_session::write_frame(peer, &frame).await?;
    Ok(())
}

pub(in crate::bevy_shell::game_ui) async fn until(
    app: &mut App,
    stage: &str,
    mut ready: impl FnMut(&mut World) -> bool,
) -> TestResult {
    tokio::time::timeout(DEADLINE, async {
        loop {
            app.update();
            if ready(app.world_mut()) {
                return;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .map_err(|_| format!("native projection did not reach {stage}"))?;
    Ok(())
}

pub(in crate::bevy_shell::game_ui) fn has_text(world: &mut World, text: &str) -> bool {
    world
        .query::<&Text>()
        .iter(world)
        .any(|value| value.0 == text)
}

pub(in crate::bevy_shell::game_ui) fn run(
    f: impl FnOnce() -> TestResult + Send + 'static,
) -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || f().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "native battle/vitals test thread failed")?
        .map_err(Into::into)
}

#[test]
fn gap_0600_player_status_query() -> TestResult {
    run(|| {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(async {
                let (session, mut peer) =
                    admission(zones_nologout::CAPABILITY_PLAYER_STATUS_V1).await?;
                let (mut app, commands, outbox) = super::super::tests::app()?;
                let task = tokio::spawn(crate::play::run_session(session, commands, outbox));
                let answer = |world: &mut World| {
                    world
                        .get_non_send::<HostOwner>()
                        .and_then(|owner| owner.play.as_ref())
                        .and_then(|play| play.link.player_status_panel().1)
                        .map(|(_, status)| oteryn_client_ui::player_status::view::caption(status))
                };
                until(&mut app, "the row of the player", |world| {
                    world
                        .query::<&TargetFrame>()
                        .iter(world)
                        .any(|row| row.0 == TARGET)
                })
                .await?;
                app.world()
                    .non_send::<HostOwner>()
                    .play
                    .as_ref()
                    .ok_or("play")?
                    .link
                    .request_player_status(TARGET);
                let mut payload = TARGET.identity.to_vec();
                payload.extend_from_slice(&TARGET.generation.to_be_bytes());
                command(
                    &mut peer,
                    1,
                    zones_nologout::COMMAND_TYPE_PLAYER_STATUS_QUERY,
                    &payload,
                )
                .await?;
                result(&mut peer, 1, 1, &[2, 1]).await?;
                until(&mut app, "away and no-logout answer", |world| {
                    answer(world) == Some("Away · No logout")
                })
                .await?;

                let leave = spatial::encode_world_spatial_entities_delta(
                    &spatial::WorldSpatialEntitiesDelta {
                        content_generation: CONTENT,
                        actor_position: POSITION,
                        enter: Vec::new(),
                        update: Vec::new(),
                        leave: vec![TARGET],
                    },
                )
                .map_err(oteryn_session::SessionError::WorldSpatial)?;
                let frame = wire::encode_state_delta(
                    1,
                    2,
                    wire::world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
                    1,
                    2,
                    spatial::DELTA_TYPE_WORLD_SPATIAL_ENTITIES_V2,
                    &leave,
                )?;
                oteryn_session::write_frame(&mut peer, &frame).await?;
                until(&mut app, "player status removed on leave", |world| {
                    answer(world).is_none()
                })
                .await?;
                // As in Tibia, a row has no room for it.
                assert!(!has_text(app.world_mut(), "Status"));
                task.abort();
                Ok(())
            })
    })
}

#[test]
fn gap_0605_actor_live_follow_and_mana_shield() -> TestResult {
    run(|| {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(async {
                let (session, mut peer) =
                    admission(actor_spell::CAPABILITY_ACTOR_LIVE_STATE_V1).await?;
                let (mut app, commands, outbox) = super::super::tests::app()?;
                app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::ZERO));
                let task = tokio::spawn(crate::play::run_session(session, commands, outbox));
                until(&mut app, "visible follow row", |world| {
                    world
                        .query::<&TargetFrame>()
                        .iter(world)
                        .any(|row| row.0 == TARGET)
                })
                .await?;
                command(&mut peer, 1, target_move::COMMAND_TYPE_FOLLOW_STATE, &[]).await?;
                let target = attack::encode_attack_target_intent(Some(&TARGET))
                    .map_err(oteryn_session::SessionError::Attack)?;
                result(&mut peer, 1, 1, &target).await?;
                command(
                    &mut peer,
                    2,
                    actor_spell::COMMAND_TYPE_MANA_SHIELD_REMAINING,
                    &[1],
                )
                .await?;
                result(
                    &mut peer,
                    2,
                    2,
                    &[312_u32.to_le_bytes(), 400_u32.to_le_bytes()].concat(),
                )
                .await?;
                until(&mut app, "confirmed follow and shield", |world| {
                    followed(world) && has_text(world, "312/400") && shield_bar(world)
                })
                .await?;

                app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs(12)));
                app.update();
                app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::ZERO));
                command(&mut peer, 3, target_move::COMMAND_TYPE_FOLLOW_STATE, &[]).await?;
                result(&mut peer, 3, 3, &[]).await?;
                command(
                    &mut peer,
                    4,
                    actor_spell::COMMAND_TYPE_MANA_SHIELD_REMAINING,
                    &[1],
                )
                .await?;
                result(&mut peer, 4, 4, &[0; 4]).await?;
                // The condition over the map takes its time to shrink away.
                app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
                    50,
                )));
                until(&mut app, "cleared follow and shield", |world| {
                    !followed(world) && !has_text(world, "312/400") && !shield_bar(world)
                })
                .await?;
                task.abort();
                Ok(())
            })
    })
}

#[test]
fn gap_6371_follow_query_refusal_is_visible() -> TestResult {
    actor_live_refusal(true, "Follow state query was refused.")
}

#[test]
fn gap_6372_mana_shield_query_refusal_is_visible() -> TestResult {
    actor_live_refusal(false, "Mana shield query was refused.")
}

/// Whether the name of the followed creature is green, which is all that its row says of it.
fn followed(world: &mut World) -> bool {
    assert!(!has_text(world, "Following"));
    world
        .query::<(&super::RowCaption, &TextColor)>()
        .iter(world)
        .any(|(row, color)| row.0 == TARGET && color.0 == Color::srgb_u8(0, 255, 0))
}

/// Whether the mana bar shows the shield.
fn shield_bar(world: &mut World) -> bool {
    world
        .query::<(&Name, &Node)>()
        .iter(world)
        .any(|(name, node)| {
            name.as_str() == "Status bar mana shield" && node.display == Display::Flex
        })
}

/// The lines that told the player of nothing at all.
const EMPTY: [&str; 2] = ["No follow target.", "No mana shield remaining."];

fn actor_live_refusal(follow: bool, refusal: &'static str) -> TestResult {
    run(move || {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(async {
                let (session, mut peer) =
                    admission(actor_spell::CAPABILITY_ACTOR_LIVE_STATE_V1).await?;
                let (mut app, commands, outbox) = super::super::tests::app()?;
                app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::ZERO));
                let task = tokio::spawn(crate::play::run_session(session, commands, outbox));
                until(&mut app, "visible follow row", |world| {
                    world
                        .query::<&TargetFrame>()
                        .iter(world)
                        .any(|row| row.0 == TARGET)
                })
                .await?;
                for (id, kind, rejected, payload) in [
                    (1, target_move::COMMAND_TYPE_FOLLOW_STATE, follow, &[][..]),
                    (
                        2,
                        actor_spell::COMMAND_TYPE_MANA_SHIELD_REMAINING,
                        !follow,
                        &[0; 4][..],
                    ),
                ] {
                    let request: &[u8] = if kind == actor_spell::COMMAND_TYPE_MANA_SHIELD_REMAINING
                    {
                        &[1]
                    } else {
                        &[]
                    };
                    command(&mut peer, id, kind, request).await?;
                    if rejected {
                        let frame = wire::encode_command_result(
                            1,
                            id,
                            id,
                            wire::CommandStatus::Rejected,
                            &[],
                        )?;
                        oteryn_session::write_frame(&mut peer, &frame).await?;
                    } else {
                        result(&mut peer, id, id, payload).await?;
                    }
                }
                until(&mut app, refusal, |world| has_text(world, refusal)).await?;
                for empty in EMPTY {
                    assert!(!has_text(app.world_mut(), empty), "{empty}");
                }
                // The next round asks only for what has its answer.
                until(&mut app, "both answers", |world| {
                    world
                        .get_non_send::<HostOwner>()
                        .and_then(|owner| owner.play.as_ref())
                        .map(|play| play.link.actor_live_state())
                        .is_some_and(|state| !state.follow_pending && !state.shield_pending)
                })
                .await?;

                app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs(12)));
                app.update();
                app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::ZERO));
                command(&mut peer, 3, target_move::COMMAND_TYPE_FOLLOW_STATE, &[]).await?;
                result(&mut peer, 3, 3, &[]).await?;
                command(
                    &mut peer,
                    4,
                    actor_spell::COMMAND_TYPE_MANA_SHIELD_REMAINING,
                    &[1],
                )
                .await?;
                result(&mut peer, 4, 4, &[0; 4]).await?;
                until(&mut app, "no line after the good answer", |world| {
                    !has_text(world, refusal)
                })
                .await?;
                for empty in EMPTY {
                    assert!(!has_text(app.world_mut(), empty), "{empty}");
                }
                task.abort();
                Ok(())
            })
    })
}

const HIDDEN_CAPS: &[u32] = &[
    spatial::CAPABILITY_WORLD_SPATIAL_ENTITIES,
    wire::entity_names::CAPABILITY_WORLD_SPATIAL_ENTITIES_V2,
    spatial::CAPABILITY_NATIVE_CREATURE_ICONS_V1,
    spatial::CAPABILITY_CREATURE_HEALTH_HIDDEN_V1,
];

fn monster(
    detail: spatial::EntityDetail,
) -> Result<WorldSpatialEntity, oteryn_session::SessionError> {
    Ok(WorldSpatialEntity {
        entity: EntityRef {
            identity: id(9),
            generation: 3,
        },
        position: oteryn_session::ActorPosition {
            y: POSITION.y + 1,
            ..POSITION
        },
        kind: spatial::EntityKind::Creature,
        motion: None,
        display_name: Some(
            wire::entity_names::EntityDisplayName::new("The Monster")
                .map_err(oteryn_session::SessionError::WorldSpatial)?,
        ),
        detail,
    })
}

async fn monster_delta(
    peer: &mut DuplexStream,
    sequence: u64,
    enter: Vec<WorldSpatialEntity>,
    update: Vec<WorldSpatialEntity>,
) -> TestResult {
    let delta = spatial::encode_world_spatial_entities_delta_with_fields(
        &spatial::WorldSpatialEntitiesDelta {
            content_generation: CONTENT,
            actor_position: POSITION,
            enter,
            update,
            leave: Vec::new(),
        },
        spatial::EntityFields::selected(HIDDEN_CAPS),
        &spatial::EntityLights::new(),
    )
    .map_err(oteryn_session::SessionError::WorldSpatial)?;
    let frame = wire::encode_state_delta(
        1,
        sequence,
        wire::world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
        sequence,
        sequence + 1,
        spatial::DELTA_TYPE_WORLD_SPATIAL_ENTITIES_V2,
        &delta,
    )?;
    oteryn_session::write_frame(peer, &frame).await?;
    Ok(())
}

fn caption(world: &mut World, target: EntityRef) -> Option<String> {
    world
        .query::<(&RowCaption, &Text)>()
        .iter(world)
        .find_map(|(row, text)| (row.0 == target).then(|| text.0.clone()))
}

fn health_fill(world: &mut World, target: EntityRef) -> Option<Val> {
    world
        .query::<(&HealthFill, &Node)>()
        .iter(world)
        .find_map(|(fill, node)| (fill.0 == target).then_some(node.width))
}

/// The world gauges, and the hover tooltip over `target`, after the view took what the session pushed.
fn world_view(
    world: &mut World,
    target: EntityRef,
) -> Result<(Vec<u8>, Option<String>), Box<dyn std::error::Error>> {
    let mut owner = world.non_send_mut::<HostOwner>();
    let play = owner.play.as_mut().ok_or("active play")?;
    play.view
        .tick(&play.link)
        .map_err(|end| format!("view ended: {end:?}"))?;
    let at = play
        .link
        .battle_panel()
        .visible_actors
        .iter()
        .find(|actor| actor.entity == target)
        .ok_or("visible monster")?
        .position;
    let view = play.view.scene().view();
    let [x, y] = view.tile_to_screen(oteryn_renderer::TileCoord::new(at.x, at.y));
    let half = view.tile_px() as f32 / 2.;
    Ok((
        play.view
            .creature_health_bars()
            .iter()
            .map(|bar| bar.health)
            .collect(),
        play.view
            .tooltip_target([x + half, y + half])
            .map(|tip| tip.label),
    ))
}

#[test]
fn hidden_creature_shows_no_name_or_health_until_the_server_reveals_it() -> TestResult {
    run(|| {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(async {
                let (session, mut peer) = admit(HIDDEN_CAPS, &[]).await?;
                let (mut app, commands, outbox) = super::super::tests::app()?;
                let task = tokio::spawn(crate::play::run_session(session, commands, outbox));
                let icons = spatial::NativeCreatureIcons::new(&[spatial::NativeCreatureIcon {
                    category: 0,
                    id: 9,
                    count: 3,
                }])
                .map_err(oteryn_session::SessionError::WorldSpatial)?
                .with_health_hidden();
                let hidden = monster(spatial::EntityDetail::ActorWithIcons {
                    direction: oteryn_session::StepDirection::South,
                    appearance_ref: 1,
                    health_percent: 100,
                    icons,
                })?;
                let target = hidden.entity;
                monster_delta(&mut peer, 1, vec![hidden], Vec::new()).await?;
                until(&mut app, "hidden creature row", |world| {
                    caption(world, target).as_deref() == Some("")
                        && super::marks_tests::shown_icons(world, target) == 1
                })
                .await?;
                let world = app.world_mut();
                assert_eq!(health_fill(world, target), None);
                assert!(health_fill(world, TARGET).is_some());
                assert!(
                    !world
                        .query::<&Text>()
                        .iter(world)
                        .any(|text| text.0.contains("The Monster"))
                );
                let (concealed, tip) = world_view(world, target)?;
                assert_eq!(tip, None);

                let shown = monster(spatial::EntityDetail::Actor {
                    direction: oteryn_session::StepDirection::South,
                    appearance_ref: 1,
                    health_percent: 40,
                })?;
                monster_delta(&mut peer, 2, Vec::new(), vec![shown]).await?;
                until(&mut app, "revealed creature row", |world| {
                    caption(world, target).as_deref() == Some("The Monster")
                })
                .await?;
                let world = app.world_mut();
                assert_eq!(health_fill(world, target), Some(percent(40.)));
                let (revealed, tip) = world_view(world, target)?;
                assert_eq!(tip.as_deref(), Some("The Monster"));
                assert_eq!(revealed.len(), concealed.len() + 1);
                assert!(!concealed.contains(&40) && revealed.contains(&40));
                task.abort();
                Ok(())
            })
    })
}
