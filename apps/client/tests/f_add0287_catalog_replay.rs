use oteryn_client::play::{play_channel, run_session};
use oteryn_client_ui::spell_action_bar::{ActionBarPanel, slot_labels};
use oteryn_protocol_oteryn as wire;
use oteryn_session::{Admission, Session, SessionEvent, read_frame, write_frame};
use std::time::Duration;
use tokio::io::DuplexStream;
use wire::actor_spell_catalog::{
    CAPABILITY_ACTOR_SPELL_CATALOG_V1, STATE_DOMAIN_ACTOR_SPELL_CATALOG,
};
use wire::presentation::{
    CAPABILITY_PRESENTATION_V1, STATE_DOMAIN_ACTOR_COOLDOWNS, STATE_DOMAIN_WORLD_PRESENTATION,
};
use wire::world_spatial::{ActorPosition, StepDirection};
use wire::world_spatial_entities::{
    CAPABILITY_WORLD_SPATIAL_ENTITIES, EntityDetail, EntityKind, EntityRef,
    WorldSpatialEntitiesSnapshot, WorldSpatialEntity, encode_world_spatial_entities_snapshot,
};

type Error = Box<dyn std::error::Error + Send + Sync>;
const DEADLINE: Duration = Duration::from_secs(5);
const CAPS: [u32; 3] = [
    CAPABILITY_WORLD_SPATIAL_ENTITIES,
    CAPABILITY_PRESENTATION_V1,
    CAPABILITY_ACTOR_SPELL_CATALOG_V1,
];

// Fixed wire payloads keep the replay independent of the catalog and cooldown encoders.
// Light Healing has cast index 19 and belongs to healing group 2.
const BEFORE_GRANT: &[u8] = b"\x0a\x26\x08\x13\x12\x0dLight Healing\x1a\x05exura\x20\x08\x28\x14\x30\x00\x38\x00\x40\x00\x48\x00\x50\x02";
const GRANTED: &[u8] = b"\x0a\x26\x08\x13\x12\x0dLight Healing\x1a\x05exura\x20\x08\x28\x14\x30\x00\x38\x00\x40\x01\x48\x01\x50\x02";
// Replay envelopes carry generation 1 and sequences 2 through 5. Group 2 expires
// at server time 10,100 ms, first observed at 100 ms.
const GRANT_FRAME: &[u8] = b"\x08\x09\x10\x01\x18\x02\x222\x08d\x10\x01\x18\x02 \x01*(\x0a&\x08\x13\x12\x0dLight Healing\x1a\x05exura \x08(\x140\x008\x00@\x01H\x01P\x02";
const COOLDOWN_FRAME: &[u8] = b"\x08\x09\x10\x01\x18\x03\x22\x15\x08\x14\x10\x01\x18\x02 \x01*\x0b\x08d\x22\x07\x08\x02\x10\x02\x18\xf4N";
const UNAVAILABLE_FRAME: &[u8] = b"\x08\x09\x10\x01\x18\x04\x222\x08d\x10\x02\x18\x03 \x01*(\x0a&\x08\x13\x12\x0dLight Healing\x1a\x05exura \x08(\x140\x008\x00@\x01H\x00P\x02";
const COOLDOWN_CLEARED_FRAME: &[u8] =
    b"\x08\x09\x10\x01\x18\x05\x22\x0d\x08\x14\x10\x02\x18\x03 \x01*\x03\x08\xf4N";
const STALE_FRAME: &[u8] = b"\x08\x09\x10\x01\x18\x02\x222\x08d\x10\x01\x18\x02 \x01*(\x0a&\x08\x13\x12\x0dLight Healing\x1a\x05exura \x08(\x140\x008\x00@\x01H\x00P\x02";

fn id(marker: u8) -> [u8; 16] {
    let mut id = [marker; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    id
}

async fn replay_join(
    peer: &mut DuplexStream,
    generation: u64,
    catalog: &[u8],
) -> Result<(), Error> {
    read_frame(peer).await?;
    write_frame(
        peer,
        &wire::encode_server_accepted(&wire::ServerAcceptedValue {
            game_session_id: wire::GameSessionId::decode(&id(1))?,
            world_id: wire::WorldId::decode(&id(2))?,
            channel_id: wire::ChannelId::decode(&id(3))?,
            connection_generation: generation,
            current_server_sequence: 0,
            next_command_id: 1,
            schema_revision: 1,
            selected_capabilities: &CAPS,
        })?,
    )
    .await?;
    let position = ActorPosition {
        x: 100,
        y: 200,
        floor: 0,
    };
    let spatial = encode_world_spatial_entities_snapshot(&WorldSpatialEntitiesSnapshot {
        content_generation: [0x11; 32],
        actor_position: position,
        own_identity: id(4),
        entities: vec![WorldSpatialEntity {
            motion: None,
            display_name: None,
            kind: EntityKind::Player,
            entity: EntityRef {
                identity: id(4),
                generation: 1,
            },
            position,
            detail: EntityDetail::Actor {
                direction: StepDirection::South,
                appearance_ref: 1,
                health_percent: 100,
            },
        }],
    })
    .map_err(|error| format!("{error:?}"))?;
    let overlay = wire::world_object::encode_world_object_overlay_snapshot(&[])
        .map_err(|error| format!("{error:?}"))?;
    let domains = [
        (1, 2, spatial.as_slice()),
        (2, 1, overlay.as_slice()),
        (STATE_DOMAIN_WORLD_PRESENTATION, 1, &[]),
        (STATE_DOMAIN_ACTOR_COOLDOWNS, 1, &[]),
        (STATE_DOMAIN_ACTOR_SPELL_CATALOG, 1, catalog),
    ]
    .map(|(domain_id, snapshot_type, payload)| wire::DomainSnapshot {
        domain_id,
        revision: 1,
        snapshot_type,
        payload,
    });
    for frame in wire::encode_single_chunk_snapshot(generation, 1, 1, &domains)? {
        write_frame(peer, &frame).await?;
    }
    Ok(())
}

async fn wait_for(mut condition: impl FnMut() -> bool) -> Result<(), Error> {
    tokio::time::timeout(DEADLINE, async {
        while !condition() {
            tokio::task::yield_now().await;
        }
    })
    .await?;
    Ok(())
}

#[test]
fn replayed_grant_and_cooldown_replacements_keep_the_bound_spell_and_update_availability()
-> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async {
                    let (session, mut peer) = admit_replay(1, BEFORE_GRANT).await?;
                    let (mut sampled, mut sampled_peer) = admit_replay(1, BEFORE_GRANT).await?;
                    let snapshot = sampled
                        .actor_cooldown_snapshot()
                        .ok_or("initial cooldowns")?;
                    let now = snapshot.received_at;
                    let mut timers = ActionBarPanel::default();
                    timers.apply_cooldowns(snapshot);
                    let spell_id = 19.try_into()?;
                    assert!(timers.bar.bind(2, Some(spell_id)));
                    let (link, commands, outbox) = play_channel();
                    let runner = tokio::spawn(run_session(session, commands, outbox));
                    wait_for(|| link.spell_catalog_panel().selected).await?;
                    let initial = link.spell_catalog_panel();
                    let spell = initial.catalog.entries().first().ok_or("initial spell")?;
                    assert_eq!(
                        (spell.cast_index, spell.learned, spell.available),
                        (19, false, false)
                    );
                    assert!(link.assign_spell_slot(2, Some(19)));
                    assert_eq!(link.spell_slot_labels()[2], "3: Light Healing\nReady");
                    for (sequence, domain, base, payload) in [
                        (2, STATE_DOMAIN_ACTOR_SPELL_CATALOG, 1, GRANT_FRAME),
                        (3, STATE_DOMAIN_ACTOR_COOLDOWNS, 1, COOLDOWN_FRAME),
                        (4, STATE_DOMAIN_ACTOR_SPELL_CATALOG, 2, UNAVAILABLE_FRAME),
                        (5, STATE_DOMAIN_ACTOR_COOLDOWNS, 2, COOLDOWN_CLEARED_FRAME),
                    ] {
                        write_frame(&mut peer, payload).await?;
                        write_frame(&mut sampled_peer, payload).await?;
                        let events = tokio::time::timeout(DEADLINE, async {
                            while sampled.last_server_sequence() < sequence {
                                sampled.service_liveness(Duration::from_millis(1)).await?;
                            }
                            Ok::<_, Error>(sampled.take_events())
                        })
                        .await??;
                        if domain == STATE_DOMAIN_ACTOR_SPELL_CATALOG {
                            wait_for(|| {
                                link.spell_catalog_panel().catalog.revision() == Some(base + 1)
                            })
                            .await?;
                            let panel = link.spell_catalog_panel();
                            let spell =
                                panel.catalog.entries().first().ok_or("replacement spell")?;
                            assert_eq!(
                                (spell.cast_index, spell.learned, spell.available),
                                (19, true, sequence == 2)
                            );
                            assert!(link.spell_slot_labels()[2].starts_with("3: Light Healing\n"));
                        } else {
                            let [SessionEvent::ActorCooldowns(delta)] = events.as_slice() else {
                                return Err("expected exactly one cooldown publication".into());
                            };
                            let mut update = delta.value.clone();
                            update.received_at = now;
                            timers.apply_cooldowns(&update);
                            if sequence == 3 {
                                assert_eq!(timers.remaining_ms_at(spell_id, &[2], now), 10_000);
                            } else {
                                // Keep the same clock sample, so the prior timer would
                                // still have 10 seconds without the replacement.
                                assert_eq!(timers.remaining_ms_at(spell_id, &[2], now), 0);
                                let catalog = link.spell_catalog_panel().catalog;
                                assert_eq!(
                                    slot_labels(&timers, &catalog)[2],
                                    "3: Light Healing\nReady"
                                );
                            }
                        }
                    }
                    drop(link);
                    tokio::time::timeout(DEADLINE, runner).await??;
                    Ok(())
                })
        })?
        .join()
        .map_err(|_| "spell catalog replay thread panicked")?
}

async fn admit_replay(
    generation: u64,
    catalog: &[u8],
) -> Result<(Session<DuplexStream>, DuplexStream), Error> {
    let (client, mut peer) = tokio::io::duplex(64 * 1024);
    let (joined, session) = tokio::join!(
        replay_join(&mut peer, generation, catalog),
        Session::admit(
            client,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: wire::CharacterId::decode(&id(4))?,
                admission_material: b"spell-catalog-replay",
                client_build_id: "spell-catalog-replay",
                supported_capabilities: &CAPS,
                deadline: DEADLINE,
            }
        )
    );
    joined?;
    Ok((session?, peer))
}

#[test]
fn old_generation_catalog_replacement_cannot_overwrite_the_new_connection_snapshot()
-> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async {
                    let (mut session, mut peer) = admit_replay(2, GRANTED).await?;
                    write_frame(&mut peer, STALE_FRAME).await?;
                    assert!(matches!(
                        session
                            .read_gated_delta(STATE_DOMAIN_ACTOR_SPELL_CATALOG, 1)
                            .await,
                        Err(oteryn_session::SessionError::ConnectionGenerationMismatch {
                            expected: 2,
                            actual: 1
                        })
                    ));
                    let snapshot = session
                        .gated_snapshot(STATE_DOMAIN_ACTOR_SPELL_CATALOG)
                        .ok_or("generation 2 catalog snapshot")?;
                    assert_eq!(
                        (snapshot.revision, snapshot.payload.as_slice()),
                        (1, GRANTED)
                    );
                    assert_eq!(session.last_server_sequence(), 1);
                    Ok(())
                })
        })?
        .join()
        .map_err(|_| "stale spell catalog frame thread panicked")?
}
