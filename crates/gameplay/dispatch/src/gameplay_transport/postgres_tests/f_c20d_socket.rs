//! C20d: loss of the refill frame and recovery over the framed transport.
use super::full_world_support::{TestResult, world_scenario};
use super::house_transfer_fixtures::{RecoverySource, resume_same_session};
use crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES;
use crate::gameplay_transport::connection::join_recovery::{JOIN_RECOVERY, JoinRecovery};
use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, ControlLossResult, IDLE_LIVENESS, serve_admitted,
};
use crate::gameplay_transport::tcp_tls::{FAIL_FRAME_WRITE, read_frame};
use oteryn_gameplay_combat::ability::creature_bite::CreatureBiteVitals;
use oteryn_protocol_oteryn::actor_spell::{
    ActorVitals, STATE_DOMAIN_ACTOR_VITALS, decode_actor_vitals, decode_actor_vitals_delta,
};
use oteryn_protocol_oteryn::world_spatial::{
    STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY, decode_world_spatial,
};
use oteryn_protocol_oteryn::{
    MessageType, decode_snapshot_chunk, decode_state_delta, decode_wire_envelope,
};
use std::cell::Cell;
use std::net::Ipv4Addr;
use tokio::net::{TcpListener, TcpStream};

#[test]
fn socket_loss_before_refill_preserves_the_temple_and_one_death_receipt() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "c20d-socket-loss",
        64 << 20,
        scenario,
    )
}

thread_local! {
    static LETHAL_FRAME: Cell<bool> = const { Cell::new(false) };
    static REFILL_INTERRUPTED: Cell<bool> = const { Cell::new(false) };
}

fn vitals_delta(frame: &[u8]) -> TestResult<Option<ActorVitals>> {
    let envelope = decode_wire_envelope(frame).map_err(super::fixture::debug)?;
    if envelope.message_type() != MessageType::StateDelta {
        return Ok(None);
    }
    let delta = decode_state_delta(envelope.payload()).map_err(super::fixture::debug)?;
    if delta.domain_id != STATE_DOMAIN_ACTOR_VITALS {
        return Ok(None);
    }
    Ok(Some(
        decode_actor_vitals_delta(delta.payload, false).map_err(super::fixture::debug)?,
    ))
}

fn interrupt_refill(frame: &[u8]) -> bool {
    if let Ok(Some(vitals)) = vitals_delta(frame) {
        if vitals.health == 0 {
            LETHAL_FRAME.set(true);
        } else if LETHAL_FRAME.get() {
            REFILL_INTERRUPTED.set(true);
            return true;
        }
    }
    false
}

async fn tcp_pair() -> TestResult<(TcpStream, TcpStream)> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
    let (accepted, client) = tokio::try_join!(
        listener.accept(),
        TcpStream::connect(listener.local_addr()?)
    )?;
    Ok((accepted.0, client))
}

async fn read_join_commit(peer: &mut TcpStream) -> TestResult {
    loop {
        let frame = read_frame(peer).await?;
        let envelope = decode_wire_envelope(&frame).map_err(super::fixture::debug)?;
        if envelope.message_type() == MessageType::SnapshotCommit {
            return Ok(());
        }
        assert_ne!(envelope.message_type(), MessageType::ProtocolError);
    }
}

async fn read_successor_snapshot(
    peer: &mut TcpStream,
    successor: AdmittedSession,
) -> TestResult<(Vec<u8>, Vec<u8>)> {
    let mut position = None;
    let mut vitals = None;
    loop {
        let frame = read_frame(peer).await?;
        let envelope = decode_wire_envelope(&frame).map_err(super::fixture::debug)?;
        assert_eq!(
            envelope.connection_generation(),
            successor.continuity.connection_generation
        );
        match envelope.message_type() {
            MessageType::SnapshotChunk => {
                for domain in decode_snapshot_chunk(envelope.payload())?.1 {
                    match domain.domain_id {
                        STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY => {
                            assert!(position.replace(domain.payload.to_vec()).is_none());
                        }
                        STATE_DOMAIN_ACTOR_VITALS => {
                            assert!(vitals.replace(domain.payload.to_vec()).is_none());
                        }
                        _ => {}
                    }
                }
            }
            MessageType::SnapshotCommit => {
                return Ok((
                    position.ok_or("successor spatial snapshot")?,
                    vitals.ok_or("successor vitals snapshot")?,
                ));
            }
            MessageType::ProtocolError => return Err("successor protocol error".into()),
            _ => {}
        }
    }
}

fn scenario() -> TestResult {
    world_scenario!(
        "c20d_socket_loss",
        |h,
         request,
         seal,
         authority,
         world_id,
         native,
         world,
         cells,
         room,
         pin,
         deps,
         actor,
         session,
         owner,
         fence,
         admitted| {
            let evidence = RecoverySource::start(&h).await?;
            owner.evidence = &evidence.evidence;
            let supported = [67, 199, 382, 503, 584];
            admitted.continuity.selected_capabilities =
                SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, &supported)
                    .ok_or("capability selection")?;
            let death_cell = step_west(&mut owner, actor, session).await?;
            let temple = owner.home_temple(session).await.ok_or("home temple")?;
            assert_ne!(death_cell, temple);

            let (mut server, mut peer) = tcp_pair().await?;
            let serving = async {
                let end = FAIL_FRAME_WRITE
                    .scope(
                        interrupt_refill,
                        serve_admitted(&mut server, admitted, &owner, IDLE_LIVENESS),
                    )
                    .await;
                drop(server);
                end
            };
            let observing = async {
                read_join_commit(&mut peer).await?;
                {
                    let runtime = owner.runtime.lock().await;
                    let mut states = owner.states.spell_states.lock().await;
                    let hit = states
                        .apply_creature_damage_native(
                            &runtime,
                            actor,
                            session,
                            100_000,
                            crate::foundation::owner_timer::SemanticTimeMicros::from_micros(
                                owner.owner_now().get(),
                            ),
                        )
                        .ok_or("lethal hit")?;
                    assert_eq!(hit.damage.health_after, 0);
                }
                loop {
                    let frame = read_frame(&mut peer).await?;
                    if let Some(vitals) = vitals_delta(&frame)? {
                        assert_eq!(vitals.health, 0);
                        return Ok::<_, Box<dyn std::error::Error>>(
                            decode_state_delta(decode_wire_envelope(&frame)?.payload())?
                                .payload
                                .to_vec(),
                        );
                    }
                }
            };
            let (lost, lethal) = tokio::time::timeout(Duration::from_secs(30), async {
                tokio::join!(serving, observing)
            })
            .await?;
            let lethal = lethal?;
            let ConnectionEnd::AdmittedThenDisconnected(lost) = lost else {
                return Err(format!("expected interrupted refill, got {lost:?}").into());
            };
            assert!(
                REFILL_INTERRUPTED.get(),
                "the socket must close at the refill write"
            );
            assert_eq!(position(&owner, actor).await?, temple);
            let current =
                super::death_ml_loss_composed_fixtures::current_fence(&owner, session).await?;
            let saved = h
                .root
                .read_character_last_position(&authority, &h.node, current)
                .await
                .map_err(debug)?
                .ok_or("durable temple before recovery")?;
            assert_eq!(
                (
                    saved.record.cell.x,
                    saved.record.cell.y,
                    saved.record.cell.floor
                ),
                (temple.x, temple.y, temple.floor),
            );
            let receipt = async {
                sqlx::query_scalar::<_, Vec<u8>>(
                    "SELECT uuid_send(death_occurrence_id) FROM game_character_death_receipts                      WHERE character_id = encode($1, 'hex')::uuid",
                )
                .bind(fence.character_id.as_bytes().as_slice())
                .fetch_all(&h.pool)
                .await
            };
            let before = receipt.await?;
            assert_eq!(before.len(), 1);
            assert!(
                h.root
                    .pending_respawn(&authority, &h.node, current)
                    .await
                    .map_err(debug)?
                    .is_none()
            );
            assert_eq!(
                owner
                    .lose_control_for_cause(lost, Duration::ZERO, None)
                    .await,
                ControlLossResult::Recorded,
            );
            let successor =
                resume_same_session(&owner, session, &RecoverySource::token(7)?, 10, &supported)
                    .await?;
            assert_eq!(
                successor.continuity.connection_generation,
                lost.continuity.connection_generation + 1,
            );
            assert!(
                owner
                    .tick_actor_vitals(actor, session, &lost.continuity)
                    .await
                    .is_none()
            );

            let (mut server, mut peer) = tcp_pair().await?;
            let serving = JOIN_RECOVERY.scope(JoinRecovery::default(), async {
                serve_admitted(&mut server, successor, &owner, IDLE_LIVENESS).await
            });
            let observing = async move { read_successor_snapshot(&mut peer, successor).await };
            let (end, snapshot) = tokio::time::timeout(Duration::from_secs(25), async {
                tokio::join!(serving, observing)
            })
            .await?;
            assert!(matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)));
            let (spatial, refill) = snapshot?;
            let observed = decode_world_spatial(&spatial)
                .map_err(debug)?
                .actor_position;
            assert_eq!(
                (observed.x, observed.y, observed.floor),
                (temple.x, temple.y, temple.floor)
            );
            let value = decode_actor_vitals(&refill).map_err(debug)?;
            assert!(value.health > 0);
            assert_eq!(
                (value.health, value.mana),
                (value.max_health, value.max_mana)
            );
            let after: Vec<Vec<u8>> = sqlx::query_scalar(
                "SELECT uuid_send(death_occurrence_id) FROM game_character_death_receipts                  WHERE character_id = encode($1, 'hex')::uuid",
            )
            .bind(fence.character_id.as_bytes().as_slice())
            .fetch_all(&h.pool)
            .await?;
            assert_eq!(after, before);
            eprintln!(
                "C20D_SOCKET_CAPTURE lethal={lethal:02x?} spatial={spatial:02x?} vitals={refill:02x?}"
            );
            drop(owner);
            drop(authority);
            drop(seal);
            drop(request);
            drop(evidence);
            h.cleanup().await?;
            eprintln!(
                "POSTGRES_CASE_COMPLETED socket_loss_before_refill_preserves_the_temple_and_one_death_receipt"
            );
            Ok(())
        }
    )
}
