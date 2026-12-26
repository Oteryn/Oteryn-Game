use super::autowalk_fixtures::{read, send};
use super::full_world_support::*;
use crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES;
use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, IDLE_LIVENESS, serve_admitted,
};
use oteryn_protocol_oteryn::{
    CommandStatus, MessageType, decode_command_result, decode_snapshot_chunk, decode_state_delta,
    decode_wire_envelope,
    item_view::{CAPABILITY_ITEM_VIEW_MOVE_V1, STATE_DOMAIN_OPEN_CONTAINER, decode_open_container},
    world_object::{
        CAPABILITY_ITEM_USE_V1, CAPABILITY_RUNE_USE_V1, COMMAND_TYPE_USE_INTENT, UseDisposition,
        decode_use_result, encode_use_item_intent,
    },
    world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
    world_spatial_entities::{
        CAPABILITY_WORLD_SPATIAL_ENTITIES, EntityDetail, EntityKind,
        decode_world_spatial_entities_snapshot_with_item_handles,
    },
};
use tokio::io::{AsyncWriteExt, DuplexStream};

#[derive(Clone, Copy, PartialEq, Eq)]
enum FirstUse {
    Open,
    RefuseInitialRead,
    StalledRead,
    InvalidateGround,
}

#[test]
fn first_use_opens_published_rat_corpse_with_runes_selected() -> TestResult {
    let Ok(_admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    super::kill_reward_e2e_fixtures::scenario_thread::run("corpse-first-use", || {
        scenario(FirstUse::Open)
    })
}

#[test]
fn corpse_use_recovers_initial_durable_read_failure_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("corpse-first-use-retry", || {
        scenario(FirstUse::RefuseInitialRead)
    })
}

#[test]
fn corpse_use_refuses_a_stalled_durable_read_and_keeps_connection_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("corpse-use-stalled-read", || {
        scenario(FirstUse::StalledRead)
    })
}

#[test]
fn first_command_corpse_use_survives_ground_cache_invalidation() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("corpse-first-use-ground", || {
        scenario(FirstUse::InvalidateGround)
    })
}

fn scenario(first_use: FirstUse) -> TestResult {
    world_scenario!(
        "corpse_first_use",
        |h,
         _request,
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
            step_west(&mut owner, actor, session).await?;
            assert_eq!(step_west(&mut owner, actor, session).await?, TRADE_CELL);
            let rat = {
                let mut runtime = owner.runtime.lock().await;
                let rat = runtime
                    .realize_native_qualification_spawn(
                        pin.clone(),
                        "oteryn:creature.rat",
                        RAT_CELL,
                    )
                    .map_err(debug)?;
                EntityRef {
                    identity: rat.actor.placement_identity(),
                    generation: rat.actor.actor_local_generation(),
                }
            };
            {
                let runtime = owner.runtime.lock().await;
                assert_eq!(
                    owner.states.attack.lock().await.set_target(
                        &runtime,
                        Some(&room),
                        actor,
                        session,
                        owner.owner_now(),
                        Some(rat),
                        1,
                    ),
                    AttackIntentDisposition::Ok
                );
            }
            for _ in 0..64 {
                owner.refresh_attack_weapon(actor, session).await;
                owner.drain_auto_attacks().await;
                if owner
                    .states
                    .attack
                    .lock()
                    .await
                    .kills()
                    .has_session(session)
                {
                    break;
                }
                owner.clock_origin = owner
                    .clock_origin
                    .checked_sub(Duration::from_secs(3))
                    .ok_or("owner clock")?;
            }
            assert!(
                owner
                    .states
                    .attack
                    .lock()
                    .await
                    .kills()
                    .has_session(session)
            );
            for _ in 0..8 {
                if owner.drain_kill_rewards(session).await == DrainOutcome::Drained {
                    break;
                }
            }
            let killed = ledger(&h).await?;
            assert_eq!(killed.corpse_mints, 1);
            let custody = || {
                sqlx::query_as::<_, (String, String)>(
                    "SELECT item_instance_id::text, placement_ordinal::text
                       FROM game_item_corpse_container_entries
                      ORDER BY parent_item_instance_id, placement_ordinal",
                )
                .fetch_all(&h.pool)
            };
            let before = custody().await?;
            let result = use_published_corpse(
                &h.pool,
                &owner,
                admitted,
                usize::try_from(killed.corpse_entries)?,
                first_use,
            )
            .await;
            assert_eq!(custody().await?, before);
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await?;
            result
        }
    )
}

async fn use_published_corpse(
    pool: &sqlx::PgPool,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
    entries: usize,
    first_use: FirstUse,
) -> TestResult {
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        BUNDLE_WORLD_OFFERED_CAPABILITIES,
        &[
            CAPABILITY_WORLD_SPATIAL_ENTITIES,
            CAPABILITY_ITEM_VIEW_MOVE_V1,
            CAPABILITY_ITEM_USE_V1,
            CAPABILITY_RUNE_USE_V1,
        ],
    )
    .ok_or("corpse and rune capabilities")?;
    assert!(
        admitted
            .continuity
            .selected_capabilities
            .contains(CAPABILITY_RUNE_USE_V1)
    );

    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async {
        let serve = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS);
        if first_use == FirstUse::RefuseInitialRead {
            crate::durability::item_transfer::with_refused_first_corpse_read(serve).await
        } else {
            (serve.await, false)
        }
    };
    let drive = async {
        let mut handle = None;
        loop {
            let frame = read(&mut client).await?;
            let envelope = decode_wire_envelope(&frame)?;
            match envelope.message_type() {
                MessageType::SnapshotChunk => {
                    for domain in decode_snapshot_chunk(envelope.payload())?.1 {
                        if domain.domain_id == STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY {
                            let snapshot =
                                decode_world_spatial_entities_snapshot_with_item_handles(
                                    domain.payload,
                                )
                                .map_err(debug)?;
                            handle =
                                snapshot
                                    .entities
                                    .iter()
                                    .find_map(|entry| match entry.detail {
                                        EntityDetail::Object { item_handle, .. }
                                        | EntityDetail::ObjectWithAppearance {
                                            item_handle, ..
                                        } if entry.kind == EntityKind::Corpse => item_handle,
                                        _ => None,
                                    });
                        }
                    }
                }
                MessageType::SnapshotCommit => break,
                _ => {}
            }
        }
        let handle = handle.ok_or("published corpse handle")?;
        if first_use == FirstUse::InvalidateGround {
            // The issued handle must survive invalidation by another Ground writer.
            owner.states.loop_ground.invalidate();
        }
        let payload = encode_use_item_intent(handle);
        let command_id = admitted.continuity.next_command_id;
        assert_use(&mut client, command_id, &payload, UseDisposition::Committed).await?;
        loop {
            let frame = read(&mut client).await?;
            let envelope = decode_wire_envelope(&frame)?;
            if envelope.message_type() == MessageType::StateDelta {
                let delta = decode_state_delta(envelope.payload())?;
                if delta.domain_id == STATE_DOMAIN_OPEN_CONTAINER {
                    let opened = decode_open_container(delta.payload).map_err(debug)?;
                    assert_eq!(opened.container_handle, Some(handle));
                    assert_eq!(opened.entries.len(), entries);
                    break;
                }
            }
        }

        let mut next_command = command_id + 1;
        if first_use == FirstUse::StalledRead {
            let mut blocker = pool.begin().await?;
            sqlx::query("LOCK TABLE game_item_corpse_container_entries IN ACCESS EXCLUSIVE MODE")
                .execute(&mut *blocker)
                .await?;
            assert_use(
                &mut client,
                next_command,
                &payload,
                UseDisposition::Rejected,
            )
            .await?;
            blocker.rollback().await?;
            assert!(owner.root.maintain_ready_once().await?);
            next_command += 1;
            // The same socket and previously issued corpse handle remain valid.
            assert_use(
                &mut client,
                next_command,
                &payload,
                UseDisposition::Committed,
            )
            .await?;
            next_command += 1;
        }

        // Simulate the projection update after the live corpse set loses this corpse.
        owner
            .runtime
            .lock()
            .await
            .retain_live_corpse_items(&std::collections::BTreeSet::new())
            .map_err(debug)?;
        assert_use(
            &mut client,
            next_command,
            &payload,
            UseDisposition::StaleState,
        )
        .await?;
        client.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let ((end, refused), result) = tokio::time::timeout(
        Duration::from_secs(30),
        super::fixture::join_two(serving, drive),
    )
    .await?;
    result?;
    assert_eq!(refused, first_use == FirstUse::RefuseInitialRead);
    assert!(matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)));
    if first_use == FirstUse::StalledRead {
        eprintln!(
            "POSTGRES_CASE_EXECUTED corpse_use_refuses_a_stalled_durable_read_and_keeps_connection_postgres"
        );
    }
    Ok(())
}

async fn assert_use(
    client: &mut DuplexStream,
    id: u64,
    payload: &[u8],
    expected: UseDisposition,
) -> TestResult {
    send(client, id, COMMAND_TYPE_USE_INTENT, payload).await?;
    loop {
        let frame = read(client).await?;
        let envelope = decode_wire_envelope(&frame)?;
        if envelope.message_type() == MessageType::CommandResult {
            let reply = decode_command_result(envelope.payload())?;
            assert_eq!(reply.command_id, id);
            let status = if expected == UseDisposition::Rejected {
                CommandStatus::Rejected
            } else {
                CommandStatus::Accepted
            };
            assert_eq!(reply.status, status);
            assert_eq!(decode_use_result(reply.payload).map_err(debug)?, expected);
            return Ok(());
        }
    }
}
