use oteryn_client::play::{FeatureForm, PlayLink, play_channel, run_session};
use oteryn_client_runtime::boss_rewards::{BossRewardsCommand, BossRewardsReply, send};
use oteryn_session::{
    Admission, Recovery, Session, boss_rewards::*, read_frame, test_support::wire, write_frame,
};
use std::time::Duration;
use tokio::io::DuplexStream;
use wire::boss_encounter;

type Error = Box<dyn std::error::Error + Send + Sync>;

const SESSION: [u8; 16] = [50, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, 50];
const DEATH_TEXT: &str = "5e02030405067008800a0b0c0d0e0f5e";
const DEATH: [u8; 16] = [94, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, 94];
const CAPABILITIES: &[u32] = &[4, 6, 117, CAPABILITY_BOSS_REWARDS_V1];
const DEADLINE: Duration = Duration::from_secs(5);

// Reward bodies recorded from lost_take_acknowledgement_replays_after_reconnect_and_fences_the_old_writer.
// The framing below supplies the client-side admission and resume sequences for these bodies.
const BROWSE_REQUEST: &[u8] = &[
    1, 94, 2, 3, 4, 5, 6, 112, 8, 128, 10, 11, 12, 13, 14, 15, 94, 0, 0,
];
const BEFORE_TAKE: &[u8] = &[
    1, 0, 94, 2, 3, 4, 5, 6, 112, 8, 128, 10, 11, 12, 13, 14, 15, 94, 108, 95, 94, 128, 162, 1, 0,
    0, 3, 1, 0, 116, 69, 0, 0, 1, 0, 0, 0, 2, 0, 116, 69, 0, 0, 1, 0, 0, 0, 3, 0, 116, 69, 0, 0, 1,
    0, 0, 0, 0,
];
const TAKE_REQUEST: &[u8] = &[
    1, 94, 2, 3, 4, 5, 6, 112, 8, 128, 10, 11, 12, 13, 14, 15, 94, 1, 0,
];
const TAKE_REPLY: &[u8] = &[1, 0, 1, 0, 0, 0, 0, 0];
const AFTER_TAKE: &[u8] = &[
    1, 0, 94, 2, 3, 4, 5, 6, 112, 8, 128, 10, 11, 12, 13, 14, 15, 94, 108, 95, 94, 128, 162, 1, 0,
    0, 2, 2, 0, 116, 69, 0, 0, 1, 0, 0, 0, 3, 0, 116, 69, 0, 0, 1, 0, 0, 0, 0,
];

#[test]
fn recorded_reward_take_stays_absent_from_browse_after_session_resume() -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            oteryn_client_runtime::ClientRuntime::new()?
                .block_on(async { tokio::time::timeout(DEADLINE, scenario()).await? })
        })?
        .join()
        .map_err(|_| "reward reconnect test panicked")??
}

async fn scenario() -> Result<(), Error> {
    let (client, mut server) = tokio::io::duplex(4096);
    let initial_peer = tokio::spawn(async move {
        let frame = read_frame(&mut server).await?;
        assert_eq!(
            wire::decode_wire_envelope(&frame)?.message_type(),
            wire::MessageType::ClientBootstrap
        );
        let id = wire::GameSessionId::decode(&SESSION)?;
        write_frame(
            &mut server,
            &wire::encode_server_accepted(&wire::ServerAcceptedValue {
                game_session_id: id,
                world_id: wire::WorldId::decode(&SESSION)?,
                channel_id: wire::ChannelId::decode(&SESSION)?,
                connection_generation: 1,
                current_server_sequence: 0,
                next_command_id: 1,
                schema_revision: 1,
                selected_capabilities: CAPABILITIES,
            })?,
        )
        .await?;
        snapshot(&mut server, 1).await?;
        exchange(
            &mut server,
            1,
            1,
            COMMAND_TYPE_BOSS_REWARD_BROWSE,
            BROWSE_REQUEST,
            BEFORE_TAKE,
        )
        .await?;
        exchange(
            &mut server,
            1,
            2,
            COMMAND_TYPE_BOSS_REWARD_TAKE,
            TAKE_REQUEST,
            TAKE_REPLY,
        )
        .await?;
        Ok::<_, Error>(server)
    });
    let mut session = Session::admit(
        client,
        Admission {
            appearance_items: None,
            schema_revision: 1,
            character_id: wire::CharacterId::decode(&SESSION)?,
            admission_material: b"boss-rewards",
            client_build_id: "w03-wire-replay",
            supported_capabilities: CAPABILITIES,
            deadline: DEADLINE,
        },
    )
    .await?;
    let initial = send(
        &mut session,
        &BossRewardsCommand::Browse(BrowseRequest {
            death: DEATH,
            after_ordinal: 0,
        }),
    )
    .await?;
    let Some(BossRewardsReply::Browse(initial)) = initial.reply else {
        return Err("initial reward browse was not accepted".into());
    };
    assert_eq!(initial.status, BossRewardStatus::Ok);
    assert_eq!(
        initial
            .rows
            .iter()
            .map(|row| row.ordinal)
            .collect::<Vec<_>>(),
        [1, 2, 3]
    );
    let receipt = send(
        &mut session,
        &BossRewardsCommand::Take(TakeRequest {
            death: DEATH,
            ordinal: 1,
        }),
    )
    .await?;
    assert_eq!(
        receipt.reply,
        Some(BossRewardsReply::Collect(CollectReply {
            status: BossRewardStatus::Ok,
            moved: 1,
            remaining: 0
        }))
    );
    let previous = session.disconnect();
    drop(initial_peer.await??);

    // The boss window lists the deaths with rewards as soon as it opens.
    let chest = boss_encounter::encode_reward_chest(
        initial.expires_at_unix_ms - 1,
        &[boss_encounter::BossRewardChestEntry {
            death: DEATH,
            boss_key: "oteryn:boss.dragon_lord".into(),
            minted_at_unix_ms: initial.expires_at_unix_ms - boss_encounter::BOSS_REWARD_EXPIRY_MS,
            expires_at_unix_ms: initial.expires_at_unix_ms,
            item_count: 2,
        }],
    )
    .map_err(|error| format!("{error:?}"))?;
    let (client, mut server) = tokio::io::duplex(4096);
    let resume_peer = tokio::spawn(async move {
        let frame = read_frame(&mut server).await?;
        let envelope = wire::decode_wire_envelope(&frame)?;
        let request = envelope.client_resume()?;
        assert_eq!(
            request.game_session_id,
            wire::GameSessionId::decode(&SESSION)?
        );
        assert_eq!(request.last_applied_server_sequence, 3);
        write_frame(
            &mut server,
            &wire::encode_server_resume_accepted(&wire::ServerResumeAcceptedValue {
                game_session_id: request.game_session_id,
                connection_generation: 2,
                current_server_sequence: 3,
                next_command_id: 3,
                schema_revision: 1,
                selected_capabilities: CAPABILITIES,
            })?,
        )
        .await?;
        snapshot(&mut server, 2).await?;
        exchange(
            &mut server,
            2,
            3,
            boss_encounter::COMMAND_TYPE_BOSS_REWARD_OPEN,
            &[],
            &chest,
        )
        .await?;
        for id in [4, 5] {
            exchange(
                &mut server,
                2,
                id,
                COMMAND_TYPE_BOSS_REWARD_BROWSE,
                BROWSE_REQUEST,
                AFTER_TAKE,
            )
            .await?;
        }
        Ok::<_, Error>(server)
    });
    let resumed = Session::resume(
        client,
        previous,
        Recovery {
            reconnect_material: b"boss-rewards-reconnect",
            schema_revision: 1,
            client_build_id: "w03-wire-replay",
            deadline: DEADLINE,
            appearance_items: None,
        },
    )
    .await?;
    let (link, incoming, outbox) = play_channel();
    link.use_shared_frontend();
    let game = tokio::spawn(run_session(resumed, incoming, outbox));
    while !link.boss_rewards_panel().selected || !link.boss_encounter_panel().selected {
        tokio::task::yield_now().await;
    }
    use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};
    assert!(link.boss_rewards_input(&[NormalizedInputEvent::Key {
        code: KeyCode::new(30)?,
        state: ButtonState::Pressed,
        modifiers: Modifiers::one(Modifier::Control).with(Modifier::Shift),
        repeat: false,
    }]));
    let form = FeatureForm::all()
        .iter()
        .copied()
        .find(|form| form.title(&link) == "Boss rewards")
        .ok_or("missing Boss rewards form after reconnect")?;
    let expected = BrowseReply {
        rows: initial.rows[1..].to_vec(),
        ..initial
    };
    for _ in 0..2 {
        assert_eq!(browse_form(&link, form).await?, expected);
    }
    let rewards = link
        .boss_encounter_panel()
        .rewards
        .ok_or("the boss list was not displayed")?;
    assert_eq!(
        rewards
            .entries
            .iter()
            .map(|entry| (entry.death, entry.item_count))
            .collect::<Vec<_>>(),
        [(DEATH, 2)]
    );
    drop(link);
    game.await?;
    drop(resume_peer.await??);
    Ok(())
}

async fn browse_form(link: &PlayLink, form: FeatureForm) -> Result<BrowseReply, Error> {
    let button = link
        .feature_form_view(form)
        .buttons
        .iter()
        .position(|label| *label == "Browse")
        .ok_or("missing Browse button")?;
    link.feature_form_submit(form, button, vec![DEATH_TEXT.into(), "1".into()]);
    loop {
        let panel = link.boss_rewards_panel();
        if !panel.pending {
            return panel
                .browse
                .ok_or_else(|| "reward browse was not displayed".into());
        }
        tokio::task::yield_now().await;
    }
}

async fn exchange(
    peer: &mut DuplexStream,
    generation: u64,
    id: u64,
    kind: u32,
    request: &[u8],
    reply: &[u8],
) -> Result<(), Error> {
    let frame = read_frame(peer).await?;
    let command = wire::decode_wire_envelope(&frame)?.client_command(generation)?;
    assert_eq!(command.command_id, id);
    assert_eq!(command.command_type, kind);
    assert_eq!(command.payload, request);
    write_frame(
        peer,
        &wire::encode_command_result(generation, id + 1, id, wire::CommandStatus::Accepted, reply)?,
    )
    .await?;
    Ok(())
}

async fn snapshot(peer: &mut DuplexStream, generation: u64) -> Result<(), Error> {
    let identity = SESSION;
    use oteryn_session::test_support::wire::{
        self, DomainSnapshot, world_object, world_spatial,
        world_spatial_entities::{
            self, EntityDetail, EntityKind, EntityRef, WorldSpatialEntitiesSnapshot,
            WorldSpatialEntity,
        },
    };
    let spatial = world_spatial_entities::encode_world_spatial_entities_snapshot(
        &WorldSpatialEntitiesSnapshot {
            content_generation: [1; 32],
            actor_position: world_spatial::ActorPosition {
                x: 100,
                y: 100,
                floor: 7,
            },
            own_identity: identity,
            entities: vec![WorldSpatialEntity {
                motion: None,
                entity: EntityRef {
                    identity,
                    generation: 1,
                },
                kind: EntityKind::Player,
                display_name: None,
                position: world_spatial::ActorPosition {
                    x: 100,
                    y: 100,
                    floor: 7,
                },
                detail: EntityDetail::Actor {
                    direction: world_spatial::StepDirection::South,
                    appearance_ref: 1,
                    health_percent: 100,
                },
            }],
        },
    )
    .map_err(|error| format!("{error:?}"))?;
    let overlay = world_object::encode_world_object_overlay_snapshot(&[])
        .map_err(|error| format!("{error:?}"))?;
    for frame in wire::encode_single_chunk_snapshot(
        generation,
        generation,
        if generation == 1 { 1 } else { 3 },
        &[
            DomainSnapshot {
                domain_id: world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
                revision: 1,
                snapshot_type: world_spatial_entities::SNAPSHOT_TYPE_WORLD_SPATIAL_ENTITIES_V2,
                payload: &spatial,
            },
            DomainSnapshot {
                domain_id: world_object::STATE_DOMAIN_WORLD_OBJECT_OVERLAY,
                revision: 1,
                snapshot_type: world_object::SNAPSHOT_TYPE_WORLD_OBJECT_OVERLAY_V1,
                payload: &overlay,
            },
        ],
    )? {
        write_frame(peer, &frame).await?;
    }
    Ok(())
}
