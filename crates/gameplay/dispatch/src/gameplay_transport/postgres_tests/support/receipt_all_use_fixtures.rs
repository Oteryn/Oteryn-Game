//! RECEIPT-ALL R2: lose the real writer's COMMIT acknowledgement, retain, then resume.
use super::fixture::{Harness, debug, id};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::gameplay_transport::connection::{AdmittedSession, FirstEntryOutcome};
use crate::gameplay_transport::{
    ComposedFreshAdmission, command_write, session_ingress::UseReceipt,
};
use oteryn_protocol_oteryn::world_object::{UseIntent, UseTarget, encode_item_use_intent};

#[derive(Clone, Copy)]
pub(super) enum Case {
    Food,
    Condition,
    Essence,
    HouseEssence,
    Rust,
}

pub(super) fn run(case: Case) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    if matches!(case, Case::HouseEssence) {
        return super::hireling_lifecycle_fixtures::run_case(
            super::hireling_lifecycle_fixtures::Case::EssenceReceipt,
        );
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async move |admin| {
        let h = Harness::create_with_admission_seed(admin, "receipt_all_use", true, false).await?;
        let result = exercise(&h, case).await;
        h.cleanup().await?;
        result
    })
}

async fn exercise(h: &Harness, case: Case) -> TestResult {
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, pin) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(world, "content-1")?;
    let generation = controller.active().ok_or("active generation")?;
    let native = generation.native_gameplay().ok_or("native gameplay")?;
    let frame = pin.frame_binding().digest();
    let room = pin.qualified_room().clone();
    let deps = Dependencies::with_content(
        pin.into_channel_pin(),
        room,
        crate::spell::cast::v1_spell_book().map_err(debug)?,
    )?;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    let quests = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
        .map_err(debug)?;
    owner.quest_catalogue = Some(std::sync::Arc::new(quests.catalogue().clone()));
    deps.initialize(&owner).await;
    let mut admitted = deps.admitted;
    let current =
        crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
            .current_session_at(admitted.game_session_id)
            .await?
            .0;
    admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(
            crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES,
            &[4, 6, 11, 12, 14, 15, 86],
        )
        .ok_or("USE selection")?;
    {
        let mut runtime = deps.runtime.lock().await;
        runtime
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        runtime
            .bind_attacker_lease(
                deps.actor,
                admitted.game_session_id,
                current.current_character_lease(),
            )
            .map_err(debug)?;
    }
    Box::pin(owner.admit_progression_session(&mut admitted)).await;
    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1) ON CONFLICT DO NOTHING")
        .bind(id(41).as_slice()).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).bind(generation.identity().server_artifact_digest().as_slice())
        .bind(generation.identity().client_artifact_digest().as_slice()).bind(frame.as_slice()).execute(&h.pool).await?;
    let key = match case {
        Case::Food => "oteryn:item.tibia.i3578",
        Case::Condition => {
            oteryn_gameplay_progression::condition_potions::ConditionPotion::Transcendence.key()
        }
        Case::Essence | Case::HouseEssence => "oteryn:item.tibia.i43501",
        Case::Rust => "oteryn:item.tibia.i9016",
    };
    let entries = if matches!(case, Case::Rust) {
        vec![(key, 1), ("oteryn:item.tibia.i8894", 1)]
    } else {
        vec![(key, 2)]
    };
    super::item_look_fixtures::seed_main_backpack(h, &entries).await?;
    let index = native.item_index().ok_or("item index")?;
    let definition = index
        .definition_ref("Item", key, index.revision(key).ok_or("revision")?)
        .ok_or("definition")?;
    if matches!(case, Case::Rust) {
        return rust(h, &owner, admitted, definition, index).await;
    }
    let (retained, output, payload) = exchange(h, &owner, admitted, definition, None, true).await?;
    finish_recovery(h, &owner, admitted, retained, output, payload, case, 0).await
}

#[allow(
    clippy::too_many_arguments,
    reason = "the assertion pairs the original command with its disconnected transport and receipt"
)]
async fn finish_recovery(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    mut retained: AdmittedSession,
    output: Vec<u8>,
    payload: Vec<u8>,
    case: Case,
    baseline: i64,
) -> TestResult {
    let ordinal = admitted.continuity.next_command_id;
    assert!(
        results(&output)?.is_empty(),
        "uncertain USE must not send a terminal ordinary rejection"
    );
    let ingress = &owner.states.command_ingress;
    let (reference, wire, receipt) = ingress
        .pending_use_receipt(retained.game_session_id, retained.item_fence)
        .flatten()
        .ok_or("outstanding USE owner")?;
    assert_eq!(reference.command_id().get(), ordinal);
    assert_eq!(wire, payload);
    let UseReceipt::Consumable(receipt) = receipt else {
        return Err("wrong USE recovery owner".into());
    };
    assert_eq!(Some(receipt.fence), admitted.item_fence);
    assert!(ingress.pending_reconciliation(reference));
    use crate::gameplay_transport::item_use::ConsumableReceipt as C;
    assert!(matches!(
        (&receipt.receipt, case),
        (C::ItemUse(..), Case::Food)
            | (C::ConditionPotion, Case::Condition)
            | (C::RottenEssence(..), Case::Essence | Case::HouseEssence)
            | (C::Transform(_), Case::Rust)
    ));
    let before = writes(h).await?;
    assert_eq!(
        before,
        baseline + 1,
        "the write committed before its acknowledgement was lost"
    );
    h.root.request_ready();
    h.root.maintain_ready_once().await.map_err(debug)?;
    owner
        .recover_pending_use_receipt(&retained)
        .await
        .ok_or("resume receipt")?;
    owner
        .recover_pending_use_receipt(&retained)
        .await
        .ok_or("idempotent resume")?;
    assert!(
        ingress
            .pending_use_receipt(retained.game_session_id, retained.item_fence)
            .flatten()
            .is_none(),
        "resume completes outstanding command"
    );
    ingress
        .recover_trade_continuity(&mut retained)
        .ok_or("resume continuity")?;
    let (_, replay) = if matches!(case, Case::HouseEssence) {
        send_native(
            owner,
            retained,
            ordinal,
            oteryn_protocol_oteryn::world_object::COMMAND_TYPE_USE_INTENT,
            payload,
        )
        .await?
    } else {
        crate::gameplay_transport::item_use::item_use_postgres_tests::wire_dispatch::exchange_retained(owner, retained, [(ordinal, &payload)]).await?
    };
    let results = results(&replay)?;
    assert_eq!(results.len(), 1);
    assert_eq!(
        results[0],
        oteryn_protocol_oteryn::CommandStatus::DuplicateReplay
    );
    assert_eq!(writes(h).await?, before);
    Ok(())
}

fn results(output: &[u8]) -> TestResult<Vec<oteryn_protocol_oteryn::CommandStatus>> {
    let mut at = 0;
    let mut results = Vec::new();
    while at < output.len() {
        let size = u32::from_be_bytes(output[at..at + 4].try_into()?) as usize;
        let envelope = crate::foundation::decode_wire_envelope(&output[at + 4..at + 4 + size])
            .map_err(debug)?;
        if envelope.message_type() == oteryn_protocol_oteryn::MessageType::CommandResult {
            let result =
                oteryn_protocol_oteryn::decode_command_result(envelope.payload()).map_err(debug)?;
            if result.status == oteryn_protocol_oteryn::CommandStatus::DuplicateReplay {
                assert_eq!(
                    oteryn_protocol_oteryn::world_object::decode_use_result(result.payload)
                        .map_err(debug)?,
                    oteryn_protocol_oteryn::world_object::UseDisposition::Committed
                );
            }
            results.push(result.status);
        }
        at += size + 4;
    }
    Ok(results)
}

async fn rust(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    definition: std::num::NonZeroU32,
    index: &crate::content::item_ref::ItemDefinitionIndex,
) -> TestResult {
    let target = index
        .definition_ref("Item", "oteryn:item.tibia.i8894", "definition-r1")
        .ok_or("rust target")?;
    let (retained, output, payload) =
        exchange(h, owner, admitted, definition, Some(target), true).await?;
    finish_recovery(h, owner, admitted, retained, output, payload, Case::Rust, 0).await
}

pub(super) async fn house_receipt(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    let index = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .and_then(|n| n.item_index())
        .ok_or("House index")?;
    let definition = index
        .definition_ref("Item", "oteryn:item.tibia.i43501", "definition-r1")
        .ok_or("House essence")?;
    let baseline = writes(h).await?;
    let (retained, output, payload) = exchange(h, owner, admitted, definition, None, true).await?;
    finish_recovery(
        h,
        owner,
        admitted,
        retained,
        output,
        payload,
        Case::HouseEssence,
        baseline,
    )
    .await
}

async fn send_native(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    command_id: u64,
    kind: u32,
    payload: Vec<u8>,
) -> TestResult<(AdmittedSession, Vec<u8>)> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let frame = oteryn_protocol_oteryn::encode_client_command(
        admitted.continuity.connection_generation,
        &oteryn_protocol_oteryn::ClientCommandValue {
            command_id,
            command_type: kind,
            payload: &payload,
        },
    )
    .map_err(debug)?;
    client
        .write_all(&u32::try_from(frame.len())?.to_be_bytes())
        .await?;
    client.write_all(&frame).await?;
    client.shutdown().await?;
    let end = crate::gameplay_transport::connection::serve_admitted(
        &mut server,
        admitted,
        owner,
        crate::gameplay_transport::connection::IDLE_LIVENESS,
    )
    .await;
    drop(server);
    let retained = retained(end)?;
    let mut output = Vec::new();
    client.read_to_end(&mut output).await?;
    Ok((retained, output))
}

fn retained(
    end: crate::gameplay_transport::connection::ConnectionEnd,
) -> TestResult<AdmittedSession> {
    match end {
        crate::gameplay_transport::connection::ConnectionEnd::AdmittedThenDisconnected(s)
        | crate::gameplay_transport::connection::ConnectionEnd::AdmittedThenClosed(s, _) => Ok(s),
        _ => Err(format!("USE serve ended: {end:?}").into()),
    }
}

/// Resolve real snapshot handles, contend the foreground holder, and wake the real route.
async fn exchange(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    definition: std::num::NonZeroU32,
    target_definition: Option<std::num::NonZeroU32>,
    lose_ack: bool,
) -> TestResult<(AdmittedSession, Vec<u8>, Vec<u8>)> {
    use crate::gameplay_transport::connection::{IDLE_LIVENESS, serve_admitted};
    use tokio::io::AsyncWriteExt;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async {
        let wire_owner =
            crate::gameplay_transport::item_use::item_use_postgres_tests::WireOwner(owner);
        let action = async {
            if matches!(
                admitted.item_fence.map(|f| f.runtime_scope),
                Some(crate::foundation::RuntimeScopeRefV1::Instance { .. })
            ) {
                serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await
            } else {
                serve_admitted(&mut server, admitted, &wire_owner, IDLE_LIVENESS).await
            }
        };
        let end = if lose_ack {
            command_write::with_lost_use_ack(action).await
        } else {
            action.await
        };
        drop(server);
        retained(end)
    };
    let driving = async {
        let mut output = Vec::new();
        let mut source = None;
        let mut target = None;
        loop {
            let raw = super::item_look_fixtures::read_frame(&mut client).await?;
            let envelope = crate::foundation::decode_wire_envelope(&raw).map_err(debug)?;
            if envelope.message_type() == oteryn_protocol_oteryn::MessageType::SnapshotChunk {
                let (_, domains) =
                    oteryn_protocol_oteryn::decode_snapshot_chunk(envelope.payload())
                        .map_err(debug)?;
                for domain in domains {
                    if domain.domain_id
                        == oteryn_protocol_oteryn::item_view::STATE_DOMAIN_CHARACTER_INVENTORY
                    {
                        let inventory = oteryn_protocol_oteryn::item_view::decode_character_inventory_with_equip_drop(domain.payload, admitted.continuity.selected_capabilities.contains(12)).map_err(debug)?;
                        for entry in inventory.entries {
                            if entry.item_definition_ref == definition {
                                source = Some(entry.handle);
                            }
                            if Some(entry.item_definition_ref) == target_definition {
                                target = Some(entry.handle);
                            }
                        }
                    }
                }
            }
            output.extend_from_slice(&u32::try_from(raw.len())?.to_be_bytes());
            output.extend_from_slice(&raw);
            if envelope.message_type() == oteryn_protocol_oteryn::MessageType::SnapshotCommit {
                break;
            }
        }
        let payload = encode_item_use_intent(&UseIntent {
            target: UseTarget::Item(source.ok_or("source snapshot handle")?),
            use_with: None,
            use_with_map_item: target.map(oteryn_protocol_oteryn::world_object::MapUseTarget::Item),
            use_with_position: None,
        })
        .map_err(debug)?;
        h.root.maintain_ready_once().await.map_err(debug)?;
        let mut holder =
            crate::gameplay_transport::fixture_checkout(h.root.checkout_ready()).map_err(debug)?;
        let frame = oteryn_protocol_oteryn::encode_client_command(
            admitted.continuity.connection_generation,
            &oteryn_protocol_oteryn::ClientCommandValue {
                command_id: admitted.continuity.next_command_id,
                command_type: oteryn_protocol_oteryn::world_object::COMMAND_TYPE_USE_INTENT,
                payload: &payload,
            },
        )
        .map_err(debug)?;
        client
            .write_all(&u32::try_from(frame.len())?.to_be_bytes())
            .await?;
        client.write_all(&frame).await?;
        tokio::time::timeout(std::time::Duration::from_secs(10), async {
            while !h.root.has_ready_demand() {
                tokio::task::yield_now().await;
            }
        })
        .await?;
        holder
            .return_to_pool_observed_until(
                std::time::Instant::now() + crate::durability::DB_PASS_DEADLINE,
            )
            .await;
        client.shutdown().await?;
        use tokio::io::AsyncReadExt;
        client.read_to_end(&mut output).await?;
        Ok::<_, Box<dyn std::error::Error>>((output, payload))
    };
    let (end, driven) = tokio::join!(serving, driving);
    let (output, payload) = driven?;
    Ok((end?, output, payload))
}

async fn writes(h: &Harness) -> TestResult<i64> {
    Ok(sqlx::query_scalar("SELECT (SELECT count(*) FROM game_item_use_records) + (SELECT count(*) FROM game_item_consume_transform_records)")
        .fetch_one(&h.pool).await?)
}
