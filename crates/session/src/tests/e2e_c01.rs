//! C01 replay owner: `snapshot_state::SnapshotState::decode` in
//! `crates/session/src/snapshot_state.rs` installs domain 10,
//! `Session::apply_state_delta` in `crates/session/src/domain_dispatch.rs` validates/applies its
//! deltas, and `Session::combat_state` exposes the client-visible result.
use super::*;
use oteryn_protocol_oteryn::attack::{self, ActorCombatState, ChaseMode, FightMode, FightModes};

const INITIAL_COMBAT_STATE: ActorCombatState = ActorCombatState {
    target: None,
    modes: FightModes::DEFAULT,
    in_fight: false,
};

const EXPECTED_MODE_DELTA: ActorCombatState = ActorCombatState {
    modes: FightModes {
        fight_mode: FightMode::Offensive,
        chase: ChaseMode::Chase,
        secure: true,
    },
    ..INITIAL_COMBAT_STATE
};

struct Capture {
    snapshot: Vec<u8>,
    delta: Vec<u8>,
    admission_sequence: u64,
    snapshot_revision: u64,
    snapshot_type: u32,
    sequence: u64,
    base_revision: u64,
    new_revision: u64,
    delta_type: u32,
}

fn capture() -> Result<Capture, BoxError> {
    let directory = std::env::var_os("E2E_ALL_CAPTURE_DIR")
        .ok_or("C01 replay requires a live capture directory")?;
    let directory = std::path::Path::new(&directory);
    let expected_head = std::env::var("E2E_ALL_CAPTURE_HEAD")?;
    if expected_head.len() != 40
        || !expected_head.bytes().all(|byte| byte.is_ascii_hexdigit())
        || std::fs::read_to_string(directory.join("c01-head.txt"))? != expected_head
    {
        return Err("C01 replay capture HEAD differs from node boot".into());
    }
    let revisions = std::fs::read_to_string(directory.join("c01-revisions.txt"))?;
    let fields: Vec<_> = revisions.split_ascii_whitespace().collect();
    let [
        admission_sequence,
        snapshot_revision,
        snapshot_type,
        sequence,
        base_revision,
        new_revision,
        delta_type,
    ] = fields.as_slice()
    else {
        return Err("incomplete captured domain-10 revision metadata".into());
    };
    Ok(Capture {
        snapshot: std::fs::read(directory.join("c01-snapshot.bin"))?,
        delta: std::fs::read(directory.join("c01-modes.bin"))?,
        admission_sequence: admission_sequence.parse()?,
        snapshot_revision: snapshot_revision.parse()?,
        snapshot_type: snapshot_type.parse()?,
        sequence: sequence.parse()?,
        base_revision: base_revision.parse()?,
        new_revision: new_revision.parse()?,
        delta_type: delta_type.parse()?,
    })
}

#[test]
fn admission_retains_original_combat_snapshot_bytes() -> Result<(), BoxError> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            block_on(async {
                let canonical = attack::encode_actor_combat_state(&INITIAL_COMBAT_STATE)
                    .map_err(|error| format!("{error:?}"))?;
                let mut payload = canonical.clone();
                // The decoder accepts explicit false for field 5; the encoder omits it.
                payload.extend_from_slice(&[0x28, 0]);
                let (client, mut server) = tokio::io::duplex(64 * 1024);
                let expected_payload = payload.clone();
                let peer = tokio::spawn(async move {
                    join_peer_with(
                        &mut server,
                        CLIENT_SUPPORTED_CAPABILITIES,
                        &[
                            CAPABILITY_WORLD_SPATIAL_ENTITIES,
                            attack::CAPABILITY_ATTACK_V1,
                        ],
                        &[],
                        entity_snapshot(vec![]),
                        &[(
                            attack::STATE_DOMAIN_ACTOR_COMBAT_STATE,
                            7,
                            attack::SNAPSHOT_TYPE_ACTOR_COMBAT_STATE_V1,
                            payload,
                        )],
                    )
                    .await
                });
                let session = Session::admit(client, entity_admission()?).await?;
                peer.await??;
                assert_eq!(session.combat_state(), Some(&INITIAL_COMBAT_STATE));
                let retained = session
                    .combat_admission_snapshot()
                    .ok_or("combat admission snapshot absent")?;
                assert_eq!(retained.payload, expected_payload);
                assert_ne!(retained.payload, canonical);
                assert_eq!(retained.domain_id, attack::STATE_DOMAIN_ACTOR_COMBAT_STATE);
                assert_eq!(
                    retained.snapshot_type,
                    attack::SNAPSHOT_TYPE_ACTOR_COMBAT_STATE_V1
                );
                assert_eq!(retained.revision, 7);
                Ok(())
            })?
        })?
        .join()
        .map_err(|_| "combat admission test thread panicked")?
}

#[ignore = "requires the live node-boot replay gate"]
#[test]
fn e2e_c01_replays_server_combat_state_and_rejects_invalid_delta() -> Result<(), BoxError> {
    block_on(async {
        let Capture {
            snapshot,
            delta,
            admission_sequence,
            snapshot_revision,
            snapshot_type,
            sequence,
            base_revision,
            new_revision,
            delta_type,
        } = capture()?;
        assert_eq!(snapshot_type, attack::SNAPSHOT_TYPE_ACTOR_COMBAT_STATE_V1);
        assert_eq!(delta_type, attack::DELTA_TYPE_ACTOR_COMBAT_STATE_V1);
        assert_eq!(base_revision, snapshot_revision);
        assert!(sequence > admission_sequence);
        let (client, mut server) = tokio::io::duplex(64 * 1024);
        let peer = tokio::spawn(async move {
            join_peer_with_spatial_baseline(
                &mut server,
                CLIENT_SUPPORTED_CAPABILITIES,
                &[
                    CAPABILITY_WORLD_SPATIAL_ENTITIES,
                    attack::CAPABILITY_ATTACK_V1,
                ],
                &[],
                entity_snapshot(vec![]),
                &[(
                    attack::STATE_DOMAIN_ACTOR_COMBAT_STATE,
                    snapshot_revision,
                    snapshot_type,
                    snapshot,
                )],
                (5, admission_sequence),
            )
            .await
        });
        let mut session = Session::admit(client, entity_admission()?).await?;
        peer.await??;
        let retained = session
            .combat_admission_snapshot()
            .ok_or("combat admission snapshot absent")?;
        let initial = attack::decode_actor_combat_state(&retained.payload)
            .map_err(|error| format!("{error:?}"))?;
        assert_eq!(initial, INITIAL_COMBAT_STATE);
        assert_eq!(session.combat_state(), Some(&initial));

        // This transcript contains domain 10 only. Other live frames between the
        // snapshot and the captured delta account for gaps in transport sequence.
        let frame = encode_state_delta(
            1,
            sequence,
            attack::STATE_DOMAIN_ACTOR_COMBAT_STATE,
            base_revision,
            new_revision,
            delta_type,
            &delta,
        )?;
        replay_input::apply_frame(&mut session, &frame)?;
        let applied = *session.combat_state().ok_or("combat state absent")?;
        assert_eq!(applied, EXPECTED_MODE_DELTA);
        let retained_delta = session
            .raw_combat_deltas()
            .front()
            .ok_or("first combat delta absent")?;
        assert_eq!(retained_delta.server_sequence, sequence);
        assert_eq!(retained_delta.payload.as_ref(), delta);

        let malformed = encode_state_delta(
            1,
            sequence.checked_add(1).ok_or("sequence exhausted")?,
            attack::STATE_DOMAIN_ACTOR_COMBAT_STATE,
            new_revision,
            new_revision.checked_add(1).ok_or("revision exhausted")?,
            attack::DELTA_TYPE_ACTOR_COMBAT_STATE_V1,
            &[0xff],
        )?;
        assert!(replay_input::apply_frame(&mut session, &malformed).is_err());
        assert_eq!(session.combat_state(), Some(&applied));
        Ok(())
    })?
}
