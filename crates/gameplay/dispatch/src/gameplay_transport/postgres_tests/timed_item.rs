//! ITEM-TIMED-1: admitted session -> real framed dispatch -> durable item/fee -> reload.
use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::foundation::{ChannelContentPin, ExactActorRef, GameSessionId, MessageType};
use crate::gameplay_transport::item_view::{InventoryItems, ItemKey};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::*};
use oteryn_protocol_oteryn::item_view::ItemHandle;
use oteryn_protocol_oteryn::timed_item::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

fn intent_bytes(value: TimedItemIntent) -> TestResult<Vec<u8>> {
    encode_timed_item_intent(value).map_err(debug)
}
fn result_value(bytes: &[u8]) -> TestResult<TimedItemResult> {
    decode_timed_item_result(bytes).map_err(debug)
}

fn command_results(
    bytes: &[u8],
) -> TestResult<Vec<(u64, crate::foundation::CommandStatus, Vec<u8>)>> {
    let mut cursor = 0;
    let mut results = Vec::new();
    while cursor < bytes.len() {
        let length = u32::from_be_bytes(
            bytes
                .get(cursor..cursor + 4)
                .ok_or("truncated framed reply length")?
                .try_into()?,
        ) as usize;
        let end = cursor + 4 + length;
        let frame = crate::foundation::decode_wire_envelope(
            bytes
                .get(cursor + 4..end)
                .ok_or("truncated framed reply")?,
        )?;
        if frame.message_type() == MessageType::CommandResult {
            let result = oteryn_protocol_oteryn::decode_command_result(frame.payload())?;
            results.push((
                result.command_id,
                result.status,
                result.payload.to_vec(),
            ));
        }
        cursor = end;
    }
    Ok(results)
}

#[path = "timed_item/authority.rs"]
mod authority;
#[path = "timed_item/duration.rs"]
mod duration;
#[path = "timed_item/recovery.rs"]
mod recovery;
#[path = "timed_item/repair.rs"]
mod repair;
#[path = "timed_item/standard_use.rs"]
mod standard_use;

struct WireOwner<'a, 'b, 'f, 's>(&'a ComposedFreshAdmission<'b, 'f, 's>);
impl FreshAdmissionAuthority for WireOwner<'_, '_, '_, '_> {
    fn session_commands(
        &self,
    ) -> Option<&crate::gameplay_transport::session_ingress::SessionCommands> {
        self.0.session_commands()
    }
    async fn admit(
        &self,
        _: FreshAdmissionAttempt<'_>,
    ) -> Result<AdmittedSession, AdmissionRefusal> {
        Err(AdmissionRefusal::Rejected)
    }
    async fn observe(
        &self,
        actor: ExactActorRef,
    ) -> Option<crate::gameplay_transport::world_spatial::WorldSpatialObservation> {
        self.0.observe(actor).await
    }
    async fn observe_character_inventory(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<InventoryItems> {
        self.0.observe_character_inventory(actor, session).await
    }
    async fn observe_character_equipment(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<
        Vec<(
            oteryn_protocol_oteryn::item_view::EquipmentSlot,
            crate::gameplay_transport::item_view::ViewItem,
        )>,
    > {
        self.0.observe_character_equipment(actor, session).await
    }
    async fn committed_equipment_move(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
    ) -> crate::gameplay_transport::ReceiptOutcome<oteryn_protocol_oteryn::item_view::ItemMoveOutcome> {
        self.0.committed_equipment_move(actor, command).await
    }
    async fn move_equipment(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        request: crate::gameplay_transport::item_move::EquipmentMove,
    ) -> crate::gameplay_transport::item_move::EquipmentMoveResult {
        self.0.move_equipment(actor, command, request).await
    }
    async fn use_item(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        item: ItemKey,
    ) -> UseOutcome {
        self.0.use_item(actor, command, item).await
    }
    async fn use_item_completion(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        item: ItemKey,
    ) -> Option<UseOutcome> {
        self.0.use_item_completion(actor, command, item).await
    }
    async fn timed_item(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        payload: &[u8],
        target: Option<ItemKey>,
    ) -> Option<Vec<u8>> {
        self.0.timed_item(actor, command, payload, target).await
    }
}

async fn exchange(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    commands: &[(u64, Vec<u8>)],
) -> TestResult<(Vec<Vec<u8>>, AdmittedSession)> {
    exchange_kind(owner, admitted, COMMAND_TYPE_TIMED_ITEM_INTENT, commands).await
}
async fn exchange_kind(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    kind: u32,
    commands: &[(u64, Vec<u8>)],
) -> TestResult<(Vec<Vec<u8>>, AdmittedSession)> {
    let (results, retained) = exchange_results(owner, admitted, kind, commands).await?;
    Ok((
        results.into_iter().map(|(_, payload)| payload).collect(),
        retained,
    ))
}

async fn exchange_results(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    kind: u32,
    commands: &[(u64, Vec<u8>)],
) -> TestResult<(
    Vec<(crate::foundation::CommandStatus, Vec<u8>)>,
    AdmittedSession,
)> {
    assert!(
        commands
            .first()
            .is_some_and(|(id, _)| *id <= admitted.continuity.next_command_id),
        "an exchange may continue at the returned ordinal or replay an earlier one"
    );
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let generation = admitted.continuity.connection_generation;
    for (id, payload) in commands {
        let frame = oteryn_protocol_oteryn::encode_client_command(
            generation,
            &oteryn_protocol_oteryn::ClientCommandValue {
                command_id: *id,
                command_type: kind,
                payload,
            },
        )?;
        client
            .write_all(&u32::try_from(frame.len())?.to_be_bytes())
            .await?;
        client.write_all(&frame).await?;
    }
    client.shutdown().await?;
    let end = serve_admitted(&mut server, admitted, &WireOwner(owner), IDLE_LIVENESS).await;
    let ConnectionEnd::AdmittedThenDisconnected(retained) = end else {
        return Err(format!("exchange ended with {end:?}").into());
    };
    drop(server);
    let mut bytes = Vec::new();
    client.read_to_end(&mut bytes).await?;
    Ok((
        command_results(&bytes)?
            .into_iter()
            .map(|(_, status, payload)| (status, payload))
            .collect(),
        retained,
    ))
}

async fn live_item_handle(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    item: [u8; 16],
) -> TestResult<ItemHandle> {
    let actor = admitted.runtime_actor.ok_or("admitted actor")?;
    let inventory = owner
        .observe_character_inventory(actor, admitted.game_session_id)
        .await
        .ok_or("inventory for live item handle")?;
    let equipment = owner
        .observe_character_equipment(actor, admitted.game_session_id)
        .await
        .ok_or("equipment for live item handle")?;
    let key = ItemKey::Instance(item);
    let offset = inventory
        .main_backpack
        .iter()
        .chain(&inventory.entries)
        .chain(equipment.iter().map(|(_, entry)| entry))
        .position(|entry| entry.key == key)
        .ok_or("item absent from live inventory view")?;
    let handle = admitted
        .continuity
        .item_view
        .handle_counter
        .checked_add(u64::try_from(offset)? + 1)
        .ok_or("item handle overflow")?;
    ItemHandle::new(handle).ok_or_else(|| "zero item handle".into())
}

#[test]
fn n3_timed_item_wire_uses_minimal_capability_and_fresh_repair_handle_postgres() -> TestResult {
    let Ok(_admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else { return Ok(()) };
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    let started = std::time::Instant::now();
    std::thread::Builder::new()
        .stack_size(128 << 20)
        .spawn(|| scenario().map_err(|e| e.to_string()))?
        .join()
        .map_err(|_| "timed item thread")??;
    eprintln!(
        "POSTGRES_CASE_COMPLETED timed_item_wire elapsed={:?}",
        started.elapsed()
    );
    Ok(())
}
fn scenario() -> TestResult {
    scenario_with_lost_ack(false, false, None)
}

pub(super) fn timed_item_lost_ack_scenario() -> TestResult {
    scenario_with_lost_ack(true, false, None)
}

#[derive(Clone, Copy)]
enum TimedRefusalCase {
    PendingReplay,
    NoCharges,
    NestedUse,
}

#[test]
fn timed_clock_release_clears_definitively_refused_replay() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("timed-replay-refusal", || {
        scenario_with_lost_ack(false, true, Some(TimedRefusalCase::PendingReplay))
    })
}

#[test]
fn timed_use_without_charges_never_commits_an_expiry() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("timed-use-no-charges", || {
        scenario_with_lost_ack(false, true, Some(TimedRefusalCase::NoCharges))
    })
}

#[test]
fn ordinary_use_spends_nested_timed_charges_and_replays_the_burn() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("nested-timed-charges", || {
        scenario_with_lost_ack(false, false, Some(TimedRefusalCase::NestedUse))
    })
}

fn scenario_with_lost_ack(
    lost_ack: bool,
    equipped_checkpoint: bool,
    refusal: Option<TimedRefusalCase>,
) -> TestResult {
    run(async |admin| {
        let h = Harness::create_with_admission_seed(admin, "timed_item_wire", true, false).await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let recovery = if lost_ack {
            Some(super::house_transfer_fixtures::RecoverySource::start(&h).await?)
        } else {
            None
        };
        let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
        let (controller, pin) =
            crate::content::native_gameplay::test_support::activated_with_loot_tables(world, None);
        let active = controller.active().ok_or("active")?;
        let native = active.native_gameplay().ok_or("native")?;
        assert!(
            crate::gameplay_transport::world_required_capabilities::offered_for_scope(
                true,
                Some(active)
            )
            .iter()
            .any(|offer| offer.id == CAPABILITY_TIMED_ITEM_V1)
        );
        assert!(
            crate::gameplay_transport::world_required_capabilities::offered_for_scope(true, None)
                .iter()
                .all(|offer| offer.id != CAPABILITY_TIMED_ITEM_V1)
        );
        let index = native.item_index().ok_or("index")?;
        let channel_pin = ChannelContentPin::from_activation(
            world,
            pin.activation_sequence(),
            pin.identity().server_artifact_digest(),
            pin.identity().client_artifact_digest(),
            pin.frame_binding().digest(),
            pin.qualified_room().map_revision_digest(),
            (2, 0, 7),
        );
        let deps = Dependencies::with_content(
            channel_pin,
            crate::content::qualify_native_entry_room(world).map_err(debug)?,
            crate::spell::cast::v1_spell_book().map_err(debug)?,
        )?;
        deps.runtime
            .lock()
            .await
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        let mut owner = deps.owner(&h, &authority);
        if let Some(recovery) = &recovery {
            owner.evidence = &recovery.evidence;
        }
        owner.active_generation = Some(active);
        deps.initialize(&owner).await;
        let session = deps.admitted.game_session_id;
        let (current, _) =
            crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
                .current_session_at(session)
                .await?;
        deps.runtime
            .lock()
            .await
            .bind_attacker_lease(deps.actor, session, current.current_character_lease())
            .map_err(debug)?;
        let fence = owner
            .current_quest_fence(session)
            .await
            .map_err(|_| "fence")?
            .ok_or("current")?;
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        for (seed, key, quantity) in [
            (70, "oteryn:item.tibia.i2854", 1_i64),
            (80, "oteryn:item.tibia.i6530", 1),
            (90, "oteryn:item.tibia.i6529", 1),
            (100, "oteryn:item.tibia.i3081", 1),
            (110, "oteryn:item.tibia.i3043", 2),
        ] {
            sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item',$3,$4,$5,1,encode($6,'hex')::uuid)")
                .bind(id(seed).as_slice()).bind(id(42).as_slice()).bind(key).bind(index.revision(key).ok_or("item revision")?).bind(quantity).bind(id(seed+1).as_slice()).execute(&mut *tx).await?;
        }
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)").bind(id(41).as_slice()).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_item_container_slots(character_id,item_instance_id,world_id,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid)")
            .bind(id(41).as_slice()).bind(id(70).as_slice()).bind(id(42).as_slice()).bind(id(72).as_slice()).execute(&mut *tx).await?;
        for (seed, ordinal) in [(80, 1_i64), (90, 2), (100, 3), (110, 4)] {
            if equipped_checkpoint && seed == 90 {
                continue;
            }
            sqlx::query("INSERT INTO game_item_container_entries(character_id,parent_item_instance_id,item_instance_id,world_id,placement_ordinal,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid,$5::text::numeric,encode($6,'hex')::uuid)")
                .bind(id(41).as_slice()).bind(id(70).as_slice()).bind(id(seed).as_slice()).bind(id(42).as_slice()).bind(ordinal.to_string()).bind(id(seed+2).as_slice()).execute(&mut *tx).await?;
        }
        if equipped_checkpoint {
            sqlx::query("INSERT INTO game_character_equipment_slots(character_id,slot,item_instance_id,world_id,placed_transaction_id) VALUES(encode($1,'hex')::uuid,4,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid)")
                .bind(id(41).as_slice()).bind(id(90).as_slice()).bind(id(42).as_slice()).bind(id(92).as_slice()).execute(&mut *tx).await?;
        }
        tx.commit().await?;
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)").bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)").bind(id(42).as_slice()).bind(id(43).as_slice()).bind(active.identity().server_artifact_digest().as_slice()).bind(active.identity().client_artifact_digest().as_slice()).bind(pin.frame_binding().digest().as_slice()).execute(&h.pool).await?;

        let selected = crate::gameplay_transport::capabilities::SelectedCapabilities::select(
            crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES,
            &[4, 6, 12, 15, CAPABILITY_TIMED_ITEM_V1],
        )
        .ok_or("selection")?;
        let admitted = AdmittedSession {
            item_fence: Some(fence.item_fence()),
            first_entry: FirstEntryOutcome::Positioned,
            continuity: SessionContinuity {
                selected_capabilities: selected,
                ..SessionContinuity::FRESH
            },
            ..deps.admitted
        };
        if let Some(refusal) = refusal {
            match refusal {
                TimedRefusalCase::NestedUse => standard_use::nested_charges(&owner, &h, admitted).await?,
                _ => recovery::exercise_refusal(&owner, &h, admitted, refusal).await?,
            }
            drop(owner);
            drop(authority);
            drop(seal);
            return h.cleanup().await;
        }
        authority::exercise(&owner, &h, admitted, !equipped_checkpoint).await?;
        if equipped_checkpoint {
            let permit = owner.optional_spell_lane_permit().await.ok_or("spell lane")?;
            assert!(owner.checkpoint_timed_equipment(deps.actor, session, false).await);
            drop(permit);
        }
        let intent = TimedItemIntent {
            action: TimedAction::Use,
            target: live_item_handle(&owner, &admitted, id(100)).await?,
            expected_revision: 0,
            npc: None,
        };
        let payload = intent_bytes(intent)?;
        if lost_ack {
            use crate::foundation::{CommandId, CommandRef};
            use crate::gameplay_transport::session_ingress::{TimedReply, UseReceipt};
            use sha2::{Digest, Sha256};

            let last_sequence = admitted.continuity.server_sequence;
            let (mut server, mut client) = tokio::io::duplex(1 << 20);
            let frame = oteryn_protocol_oteryn::encode_client_command(
                1,
                &oteryn_protocol_oteryn::ClientCommandValue {
                    command_id: 1,
                    command_type: COMMAND_TYPE_TIMED_ITEM_INTENT,
                    payload: &payload,
                },
            )?;
            client.write_all(&u32::try_from(frame.len())?.to_be_bytes()).await?;
            client.write_all(&frame).await?;
            client.shutdown().await?;
            let end = crate::gameplay_transport::timed_item::TIMED_ITEM_LOST_ACK
                .scope(
                    (),
                    serve_admitted(&mut server, admitted, &WireOwner(&owner), IDLE_LIVENESS),
                )
                .await;
            let ConnectionEnd::AdmittedThenDisconnected(lost) = end else {
                return Err(format!("lost timed acknowledgement ended with {end:?}").into());
            };
            drop(server);
            let mut first_stream = Vec::new();
            client.read_to_end(&mut first_stream).await?;
            assert!(
                command_results(&first_stream)?
                    .iter()
                    .all(|(command_id, _, _)| *command_id != 1),
                "the first stream must contain no terminal result for timed command 1"
            );
            let reference = CommandRef::new(lost.game_session_id, CommandId::new(1).map_err(debug)?);
            let transaction = crate::gameplay_transport::npc_trade_command::derived(
                b"oteryn:timed-command:v1",
                lost.game_session_id,
                1,
            );
            let binding: [u8; 32] = Sha256::digest(&payload).into();
            let timed_key = "oteryn:item.tibia.i3081";
            let timed_item = id(100);
            let definition = crate::durability::item_mint::TypedDefinitionRef {
                family: "Item".into(),
                production_key: timed_key.into(),
                revision_ref: index
                    .revision(timed_key)
                    .ok_or("timed item revision")?
                    .into(),
            };
            let (definition, target) =
                crate::gameplay_transport::timed_item::facts(native, &definition)
                    .ok_or("timed item facts")?;
            if !equipped_checkpoint {
                owner.states.timed_items.sessions.lock().await
                .entry(lost.game_session_id).or_default().items.insert(
                    timed_item,
                    crate::gameplay_transport::timed_item::ItemClock {
                        at_ms: 0,
                        pending: Some((
                            crate::durability::item_timed_runtime::TimedRequest {
                                transaction_id: transaction,
                                content_digest: native.source_digest(),
                                event_id: crate::gameplay_transport::npc_trade_command::derived(
                                    b"oteryn:timed-event:v1",
                                    lost.game_session_id,
                                    1,
                                ),
                                binding,
                                item: timed_item,
                                expected_revision: 0,
                                definition,
                                target,
                                operation: crate::durability::item_timed_runtime::TimedOperation::Use {
                                    elapsed_ms: 0 },
                                occurred_at_unix_ms: 1,
                            },
                            1,
                        )),
                        ..Default::default()
                    },
                );
            }
            let ingress = &owner.owners.states.command_ingress;
            assert!(ingress.pending_reconciliation(reference));
            let (pending, original, receipt) = ingress.pending_use_receipt(lost.game_session_id, lost.item_fence).flatten().ok_or("timed receipt")?;
            assert_eq!(pending, reference);
            assert_eq!(original, payload);
            assert!(matches!(receipt, UseReceipt::TimedItem { transaction: retained_transaction, binding: retained_binding, reply: TimedReply::Standalone } if retained_transaction == transaction && retained_binding == binding));
            owner.root.await_ready().await?;
            assert_eq!(
                owner
                    .lose_control_for_cause(lost, std::time::Duration::ZERO, None)
                    .await,
                ControlLossResult::Recorded
            );
            if equipped_checkpoint {
                owner.owners.clock_origin -= std::time::Duration::from_millis(60_001);
            }
            use crate::gameplay_transport::resume::{PREPARE_TEST_BARRIER, PrepareTestBarrier};
            let barrier = std::sync::Arc::new(PrepareTestBarrier {
                pause_before_house_placement: true,
                ..PrepareTestBarrier::default()
            });
            // Let the valid replacement authenticate before the fixture starts the owner
            // tick. The checkpoint then runs inside the recovery window, ahead of the
            // receipt read, without racing the fixture peer's initial evidence publication.
            let checkpoint = async {
                barrier.ready.notified().await;
                owner.tick_timed_items().await;
                owner.root.await_ready().await?;
                barrier.release.notify_one();
                Ok::<_, Box<dyn std::error::Error>>(())
            };
            let resume = PREPARE_TEST_BARRIER.scope(
                barrier.clone(),
                super::item_mutation_receipt::resume_replay_command(
                    &owner,
                    lost,
                    reference,
                    COMMAND_TYPE_TIMED_ITEM_INTENT,
                    &payload,
                    last_sequence,
                ),
            );
            let ((), (resumed, replay)) =
                tokio::time::timeout(std::time::Duration::from_secs(10), async {
                    tokio::try_join!(checkpoint, resume)
                })
                .await
                .map_err(|_| "timed checkpoint/authenticated recovery interleaving timed out")??;
            assert_eq!(resumed.continuity.next_command_id, 2);
            assert!(!ingress.pending_reconciliation(reference));
            assert_eq!(result_value(&replay)?.disposition, TimedDisposition::Ok);
            assert_eq!(
                sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_item_timed_commands WHERE session_id=encode($1,'hex')::uuid AND transaction_id=encode($2,'hex')::uuid")
                    .bind(lost.game_session_id.as_bytes().as_slice())
                    .bind(transaction.as_slice())
                    .fetch_one(&h.pool).await?,
                1,
                "authenticated recovery observes the committed receipt"
            );
            assert_eq!(
                sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_item_timed_state_writes WHERE item_instance_id=encode($1,'hex')::uuid")
                    .bind(timed_item.as_slice()).fetch_one(&h.pool).await?,
                1
            );
            let (charges, remaining, revision) = sqlx::query_as::<_, (Option<i32>, Option<i64>, String)>(
                "SELECT charges,remaining_ms,state_revision::text FROM game_item_timed_states WHERE item_instance_id=encode($1,'hex')::uuid"
            ).bind(timed_item.as_slice()).fetch_one(&h.pool).await?;
            assert_eq!((charges, remaining), (Some(4), None));
            assert_eq!(revision, "1");
            if equipped_checkpoint {
                let (charges, remaining, revision, writes): (Option<i32>, Option<i64>, String, i64) =
                    sqlx::query_as("SELECT charges, remaining_ms, state_revision::text, (SELECT count(*) FROM game_item_timed_state_writes w WHERE w.item_instance_id=s.item_instance_id) FROM game_item_timed_states s WHERE item_instance_id=encode($1,'hex')::uuid")
                        .bind(id(90).as_slice()).fetch_one(&h.pool).await?;
                assert_eq!(charges, None);
                assert!(remaining.is_some_and(|remaining| remaining < 14_400_000));
                assert_eq!(revision, "1");
                assert_eq!(writes, 1, "the equipped item is checkpointed exactly once");
            }
            eprintln!("TIMED_ITEM_LOST_ACK_OK equipped_checkpoint={equipped_checkpoint} transaction_count=1 write_count=1 charges=4");
            return Ok(());
        }
        let (results, admitted) = exchange(&owner, admitted, &[(1, payload.clone())]).await?;
        assert_eq!(results.len(), 1, "real wire result");
        let result = result_value(&results[0])?;
        assert_eq!(result.disposition, TimedDisposition::Ok);
        assert_eq!(result.charges, Some(4));
        assert_eq!(result.revision, 1);
        // Reconstruct the runtime owner while retaining the Channel-owned command ledger.
        let states = owner.states.clone();
        drop(owner);
        let mut owner = deps.owner(&h, &authority);
        owner.states = states;
        owner.active_generation = Some(active);
        deps.initialize(&owner).await;
        let (replay, admitted) = exchange(&owner, admitted, &[(1, payload)]).await?;
        assert_eq!(
            replay, results,
            "committed command replays after owner restart"
        );
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM game_item_timed_state_writes")
            .fetch_one(&h.pool)
            .await?;
        assert_eq!(count, 1);
        let mut without = admitted;
        without.continuity.selected_capabilities =
            crate::gameplay_transport::capabilities::SelectedCapabilities::NONE;
        let (unsupported, mut admitted) =
            exchange(&owner, without, &[(2, intent_bytes(intent)?)]).await?;
        assert_eq!(unsupported, [Vec::<u8>::new()]);
        admitted.continuity.selected_capabilities = selected;
        // Stale expected row cannot spend another charge.
        let stale_intent = TimedItemIntent {
            target: live_item_handle(&owner, &admitted, id(100)).await?,
            ..intent
        };
        let (stale, admitted) = exchange(&owner, admitted, &[(3, intent_bytes(stale_intent)?)]).await?;
        assert_eq!(
            result_value(&stale[0])?.disposition,
            TimedDisposition::Stale
        );
        owner.clock_origin -= std::time::Duration::from_secs(1);
        let receipts_before: i64 = sqlx::query_scalar("SELECT count(*) FROM game_item_timed_commands")
            .fetch_one(&h.pool)
            .await?;
        let (unknown, admitted) = exchange_results(
            &owner,
            admitted,
            COMMAND_TYPE_TIMED_ITEM_INTENT,
            &[(
                4,
                intent_bytes(TimedItemIntent {
                    action: TimedAction::Inspect,
                    target: ItemHandle::MAX,
                    ..stale_intent
                })?,
            )],
        )
        .await?;
        let [(status, payload)] = unknown.as_slice() else {
            return Err("expected one result for Inspect of an unknown handle".into());
        };
        assert_eq!(
            *status,
            crate::foundation::CommandStatus::Accepted,
            "unknown Inspect target returns a typed result"
        );
        assert_eq!(
            result_value(payload)?,
            TimedItemResult::refused(TimedDisposition::Stale)
        );
        let inspect_intent = TimedItemIntent {
            action: TimedAction::Inspect,
            target: live_item_handle(&owner, &admitted, id(100)).await?,
            ..intent
        };
        let (inspected, admitted) = exchange(
            &owner,
            admitted,
            &[(
                5,
                intent_bytes(inspect_intent)?,
            )],
        )
        .await?;
        assert_eq!(result_value(&inspected[0])?.charges, Some(4));
        assert_eq!(result_value(&inspected[0])?.revision, 1);
        let receipts_after: i64 = sqlx::query_scalar("SELECT count(*) FROM game_item_timed_commands")
            .fetch_one(&h.pool)
            .await?;
        assert_eq!(receipts_after, receipts_before, "Inspect leaves no timed command receipt");
        // Exhaust the remaining charges through command bytes, including the final durable burn.
        let use_target = live_item_handle(&owner, &admitted, id(100)).await?;
        let commands = (1..=4)
            .map(|revision| {
                Ok((
                    revision + 5,
                    intent_bytes(TimedItemIntent {
                        target: use_target,
                        expected_revision: revision,
                        ..intent
                    })?,
                ))
            })
            .collect::<TestResult<Vec<_>>>()?;
        let (spent, admitted) = exchange(&owner, admitted, &commands).await?;
        assert_eq!(spent.len(), 4);
        assert!(result_value(&spent[3])?.retired);
        let lifecycle:i16=sqlx::query_scalar("SELECT lifecycle FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid").bind(id(100).as_slice()).fetch_one(&h.pool).await?;
        assert_eq!(lifecycle, 2);
        recovery::exercise(&owner, &h, admitted, &commands[3].1).await?;
        let (aldo, admitted) = repair::exercise(&mut owner, &h, &deps, admitted).await?;
        let admitted = duration::exercise(&mut owner, &h, admitted).await?;
        let equipment_admitted = standard_use::exercise(&owner, &h, admitted).await?;
        authority::concurrency(&owner, &h, equipment_admitted)
            .await
            .map_err(|error| format!("timed concurrency: {error}"))?;
        duration::expired_boots_refusals(&mut owner, &h, equipment_admitted, aldo).await?;
        drop(owner);
        drop(authority);
        let reopened = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(|error| format!("restart authority: {error:?}"))?;
        let repaired = h
            .root
            .read_timed_row(&reopened, &h.node, fence, id(80))
            .await
            .map_err(debug)?
            .ok_or("repaired reload")?;
        assert_eq!(
            repaired.values.and_then(|values| values.remaining_ms()),
            Some(14_400_000)
        );
        drop(reopened);
        drop(seal);
        h.cleanup().await
    })
}

#[test]
fn n3_custody_checkpoint_orders_with_authenticated_recovery_postgres() -> super::TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .name("timed-item-lost-ack".into())
        .stack_size(64 << 20)
        .spawn(|| {
            timed_item_lost_ack_scenario()
                .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "timed-item lost-ack scenario panicked")?
        .map_err(Into::into)
}

#[test]
fn n3_equipped_checkpoint_orders_with_authenticated_recovery_postgres() -> super::TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .name("timed-equipped-lost-ack".into())
        .stack_size(64 << 20)
        .spawn(|| scenario_with_lost_ack(true, true, None).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "timed equipped lost-ack scenario panicked")?
        .map_err(Into::into)
}
