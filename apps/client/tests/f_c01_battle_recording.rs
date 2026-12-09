use oteryn_client::play::{play_channel, run_session};
use oteryn_client_ui::battle::Action;
use oteryn_protocol_oteryn as wire;
use oteryn_protocol_oteryn::attack::{ActorCombatState, ChaseMode, FightModes};
use oteryn_protocol_oteryn::world_spatial_entities as spatial;
use oteryn_session::{Admission, Session, read_frame, write_frame};
use std::time::Duration;
use tokio::io::DuplexStream;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error + Send + Sync>>;
const CAPABILITIES: &[u32] = &[6, 17];
const TARGET: spatial::EntityRef = spatial::EntityRef {
    identity: [7; 16],
    generation: 3,
};
const REFUSED: spatial::EntityRef = spatial::EntityRef {
    identity: [8; 16],
    generation: 2,
};
const CHASE: FightModes = FightModes {
    chase: ChaseMode::Chase,
    ..FightModes::DEFAULT
};
const INITIAL: ActorCombatState = ActorCombatState {
    target: None,
    modes: FightModes::DEFAULT,
    in_fight: false,
};

fn id(marker: u8) -> [u8; 16] {
    let mut id = [marker; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    id
}

async fn startup(peer: &mut DuplexStream) -> TestResult {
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
            selected_capabilities: CAPABILITIES,
        })?,
    )
    .await?;
    let position = wire::world_spatial::ActorPosition {
        x: 100,
        y: 200,
        floor: 7,
    };
    let own = spatial::WorldSpatialEntity {
        entity: spatial::EntityRef {
            identity: [5; 16],
            generation: 1,
        },
        kind: spatial::EntityKind::Player,
        display_name: None,
        position,
        motion: None,
        detail: spatial::EntityDetail::Actor {
            direction: wire::world_spatial::StepDirection::South,
            appearance_ref: 1,
            health_percent: 100,
        },
    };
    let actor = |entity, x| spatial::WorldSpatialEntity {
        entity,
        kind: spatial::EntityKind::Creature,
        position: wire::world_spatial::ActorPosition { x, ..position },
        ..own
    };
    let visibility =
        spatial::encode_world_spatial_entities_snapshot(&spatial::WorldSpatialEntitiesSnapshot {
            content_generation: [1; 32],
            actor_position: position,
            own_identity: own.entity.identity,
            entities: vec![own, actor(TARGET, 101), actor(REFUSED, 102)],
        })
        .map_err(|error| format!("{error:?}"))?;
    let overlay = wire::world_object::encode_world_object_overlay_snapshot(&[])
        .map_err(|error| format!("{error:?}"))?;
    for frame in wire::encode_single_chunk_snapshot(
        1,
        1,
        10,
        &[
            wire::DomainSnapshot {
                domain_id: 1,
                revision: 1,
                snapshot_type: 2,
                payload: &visibility,
            },
            wire::DomainSnapshot {
                domain_id: 2,
                revision: 1,
                snapshot_type: 1,
                payload: &overlay,
            },
            wire::DomainSnapshot {
                domain_id: 10,
                revision: 1,
                snapshot_type: 1,
                payload: &[16, 1, 24, 1, 32, 1, 40, 0],
            },
        ],
    )? {
        write_frame(peer, &frame).await?;
    }
    Ok(())
}

#[test]
fn recorded_mode_target_refusal_and_stop_reconcile_the_battle_panel() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async { tokio::time::timeout(Duration::from_secs(10), replay()).await? })
        })?
        .join()
        .map_err(|_| "battle recording thread panicked")?
}

async fn replay() -> TestResult {
    let (client, mut peer) = tokio::io::duplex(64 * 1024);
    let (startup, session) = tokio::join!(
        startup(&mut peer),
        Session::admit(
            client,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: wire::CharacterId::decode(&id(4))?,
                admission_material: b"c01-battle-fixture",
                client_build_id: "c01-battle-wire-test",
                supported_capabilities: CAPABILITIES,
                deadline: Duration::from_secs(5),
            }
        )
    );
    startup?;
    let (link, commands, outbox) = play_channel();
    let task = tokio::spawn(run_session(session?, commands, outbox));
    while link.battle_panel().combat.is_none()
        || !link
            .battle_panel()
            .rows
            .iter()
            .any(|row| row.entity == REFUSED)
    {
        tokio::task::yield_now().await;
    }
    assert_eq!(link.battle_panel().combat, Some(INITIAL));

    // Frozen protocol-v1 payloads for a mode change, a target, a raced refusal and a stop.
    // Envelope encoding supplies the live sequence and domain revisions during replay.
    let target = [
        10, 20, 10, 16, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 16, 3,
    ];
    let refused = [
        10, 20, 10, 16, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 16, 2,
    ];
    let chasing = [16, 1, 24, 2, 32, 1, 40, 0];
    let fighting = [target.as_slice(), &[16, 1, 24, 2, 32, 1, 40, 1]].concat();
    let stopped = [16, 1, 24, 2, 32, 1, 40, 1];
    let exchanges = [
        (
            Action::Chase(ChaseMode::Chase),
            12,
            &[8, 1, 16, 2, 24, 1][..],
            Some(chasing.as_slice()),
            1,
            "Combat modes updated",
            None,
            false,
        ),
        (
            Action::Attack(TARGET),
            11,
            target.as_slice(),
            Some(fighting.as_slice()),
            1,
            "Attacking",
            Some(TARGET),
            true,
        ),
        (
            Action::Attack(REFUSED),
            11,
            refused.as_slice(),
            None,
            2,
            "Target not visible",
            Some(TARGET),
            true,
        ),
        (
            Action::Stop,
            11,
            &[][..],
            Some(stopped.as_slice()),
            1,
            "Attack stopped",
            None,
            true,
        ),
    ];
    let mut sequence = 10;
    let mut revision = 1;
    for (index, (action, kind, payload, delta, disposition, feedback, target, in_fight)) in
        exchanges.into_iter().enumerate()
    {
        link.battle_request(action);
        assert!(link.battle_panel().pending);
        let frame = read_frame(&mut peer).await?;
        let command = wire::decode_wire_envelope(&frame)?.client_command(1)?;
        let command_id = u64::try_from(index)? + 1;
        assert_eq!(
            (command.command_id, command.command_type, command.payload),
            (command_id, kind, payload)
        );
        sequence += 1;
        write_frame(
            &mut peer,
            &wire::encode_command_result(
                1,
                sequence,
                command_id,
                wire::CommandStatus::Accepted,
                &[8, disposition],
            )?,
        )
        .await?;
        if let Some(delta) = delta {
            sequence += 1;
            write_frame(
                &mut peer,
                &wire::encode_state_delta(1, sequence, 10, revision, revision + 1, 1, delta)?,
            )
            .await?;
            revision += 1;
        }
        while link.battle_panel().pending {
            tokio::task::yield_now().await;
        }
        let panel = link.battle_panel();
        assert_eq!(panel.feedback, Some(feedback));
        assert_eq!(
            panel.combat,
            Some(ActorCombatState {
                target,
                modes: CHASE,
                in_fight
            })
        );
    }
    drop(link);
    task.await?;
    Ok(())
}
