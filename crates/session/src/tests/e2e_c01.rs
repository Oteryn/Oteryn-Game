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

fn payloads() -> Result<(Vec<u8>, Vec<u8>, String), BoxError> {
    if let Some(directory) = std::env::var_os("E2E_ALL_CAPTURE_DIR") {
        let directory = std::path::Path::new(&directory);
        return Ok((
            std::fs::read(directory.join("c01-snapshot.bin"))?,
            std::fs::read(directory.join("c01-modes.bin"))?,
            std::fs::read_to_string(directory.join("c01-expected.txt"))?,
        ));
    }
    let changed = ActorCombatState {
        target: None,
        modes: FightModes {
            fight_mode: FightMode::Offensive,
            chase: ChaseMode::Chase,
            secure: true,
        },
        in_fight: false,
    };
    Ok((
        attack::encode_actor_combat_state(&INITIAL_COMBAT_STATE)
            .map_err(|error| format!("{error:?}"))?,
        attack::encode_actor_combat_state(&changed).map_err(|error| format!("{error:?}"))?,
        visible(changed),
    ))
}

fn visible(state: ActorCombatState) -> String {
    format!(
        "{} {} {} {}\n",
        state.modes.fight_mode as u8,
        state.modes.chase as u8,
        u8::from(state.modes.secure),
        u8::from(state.in_fight)
    )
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

#[test]
fn e2e_c01_replays_server_combat_state_and_rejects_invalid_delta() -> Result<(), BoxError> {
    block_on(async {
        let (snapshot, delta, expected) = payloads()?;
        let expected_delta = delta.clone();
        let (client, mut server) = tokio::io::duplex(64 * 1024);
        let (finish, finished) = tokio::sync::oneshot::channel();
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
                    1,
                    attack::SNAPSHOT_TYPE_ACTOR_COMBAT_STATE_V1,
                    snapshot,
                )],
            )
            .await?;
            write_frame(
                &mut server,
                &encode_state_delta(
                    1,
                    41,
                    attack::STATE_DOMAIN_ACTOR_COMBAT_STATE,
                    1,
                    2,
                    attack::DELTA_TYPE_ACTOR_COMBAT_STATE_V1,
                    &delta,
                )?,
            )
            .await?;
            finished.await?;
            Ok::<(), BoxError>(())
        });
        let mut session = Session::admit(client, entity_admission()?).await?;
        let retained = session
            .combat_admission_snapshot()
            .ok_or("combat admission snapshot absent")?;
        let initial = attack::decode_actor_combat_state(&retained.payload)
            .map_err(|error| format!("{error:?}"))?;
        assert_eq!(initial, INITIAL_COMBAT_STATE);
        assert_eq!(session.combat_state(), Some(&initial));

        session.wait_for_events(DEADLINE).await?;
        let applied = *session.combat_state().ok_or("combat state absent")?;
        assert_eq!(visible(applied), expected);
        let retained_delta = session
            .raw_combat_deltas()
            .back()
            .ok_or("combat delta absent")?;
        assert_eq!(retained_delta.payload.as_ref(), expected_delta);

        let malformed = encode_state_delta(
            1,
            42,
            attack::STATE_DOMAIN_ACTOR_COMBAT_STATE,
            2,
            3,
            attack::DELTA_TYPE_ACTOR_COMBAT_STATE_V1,
            &[0xff],
        )?;
        assert!(session.apply_state_delta(42, &malformed).is_err());
        assert_eq!(session.combat_state(), Some(&applied));
        finish.send(()).map_err(|_| "combat replay peer closed")?;
        peer.await??;
        Ok(())
    })?
}
