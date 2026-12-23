//! RECEIPT-ALL R2: lose the real writer's COMMIT acknowledgement, retain, then resume.
use super::fixture::{Harness, debug, id};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::gameplay_transport::connection::{AdmittedSession, FirstEntryOutcome};
use crate::gameplay_transport::{
    ComposedFreshAdmission, command_write, session_ingress::UseReceipt,
};
use oteryn_protocol_oteryn::world_object::{UseIntent, UseTarget, encode_item_use_intent};

#[derive(Clone, Copy)]
pub(super) enum TerminalOwner {
    Imbuement,
    Transform,
    Essence,
    HouseEssence,
    Lottery,
    DemonicBlood,
}

#[derive(Clone, Copy)]
enum ExchangeMode {
    LostAck,
    Terminal(oteryn_protocol_oteryn::world_object::UseDisposition),
    CursorReadTimeout,
    RetryOnReadFailure,
    RefuseOnReadFailure,
}

#[derive(Clone, Copy)]
pub(super) enum Case {
    Food,
    Condition,
    Essence,
    HouseEssence,
    Rust,
    Terminal(TerminalOwner, bool),
    CursorReadTimeout,
    TransformLock,
    JamBusy,
    InitialReadFailure,
    TempleInitialReadFailure,
    Potion(bool),
    PreRead(u8),
}

pub(super) fn select_capabilities(
    case: Case,
) -> Option<crate::gameplay_transport::capabilities::SelectedCapabilities> {
    use crate::gameplay_transport::capabilities::{
        BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
    };
    // World interaction gates the targeted intents.
    // It is removed unless its map-view dependency (18) survives.
    let interaction = matches!(
        case,
        Case::Rust
            | Case::Terminal(TerminalOwner::Imbuement | TerminalOwner::Transform, _)
    );
    let supported: &[u32] = if interaction {
        &[4, 6, 11, 12, 14, 15, 18, 86]
    } else {
        &[4, 6, 12, 14, 15, 86]
    };
    SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, supported)
}

/// The same booted map and qualified frame used by the carried-conversion fixtures.
fn targeted_room(
    native: &crate::content::native_gameplay::NativeGameplayState,
    room: &crate::content::QualifiedNativeEntryRoom,
    world: crate::foundation::WorldId,
) -> TestResult<crate::content::QualifiedNativeEntryRoom> {
    let index = native.item_index().ok_or("targeted item index")?;
    let reference = |key: &str| index.definition_ref("Item", key, "definition-r1");
    let bag = "oteryn:item.tibia.i2854";
    let oven = "oteryn:item.tibia.i2535";
    let (bytes, pins) = crate::map::boot::tests::bundle_with_item_ids(
        (bag, reference(bag).ok_or("map bag")?.get() - 1),
        (oven, reference(oven).ok_or("map oven")?.get() - 1),
    );
    let base = crate::map::load(&bytes, &pins).map_err(debug)?;
    let map = crate::map::boot::boot(
        &bytes,
        &crate::map::boot::BootPins {
            map_revision: crate::map::overlay::map_revision(&base),
            bundle: pins,
            start: crate::map::overlay::TilePos {
                x: 6,
                y: 0,
                floor: -7,
            },
        },
        world,
        crate::foundation::ChannelId::decode(&id(43)).map_err(debug)?,
        |key| {
            let policy = native.item_policy(key, "definition-r1")?.record();
            let crate::content::ReferenceItemField::Known(physical) = &policy.semantics.physical
            else {
                return None;
            };
            Some(crate::map::facts::ItemDefinition {
                reference: reference(key)?,
                solid: policy.attributes.blocks_movement,
                blocks_projectile: policy.attributes.blocks_projectile.unwrap_or(true),
                pickupable: physical.pickupable == crate::content::ReferenceItemField::Known(true),
                door: false,
            })
        },
    )
    .map_err(debug)?;
    let cells = map.movement_cells(room.movement_cells()).map_err(debug)?;
    super::rust_lottery_fixtures::bundle_action_room(room, &map, world, &cells)
}

pub(super) fn run(case: Case) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    if let Case::Terminal(TerminalOwner::HouseEssence, refused) = case {
        return super::hireling_lifecycle_fixtures::run_case(
            super::hireling_lifecycle_fixtures::Case::EssenceTerminal { refused },
        );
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
    let selected = select_capabilities(case).ok_or("USE selection")?;
    let with_map =
        selected.contains(oteryn_protocol_oteryn::world_map::CAPABILITY_WORLD_MAP_VIEW_V1);
    let room = if with_map {
        targeted_room(native, pin.qualified_room(), world)?
    } else {
        pin.qualified_room().clone()
    };
    let frame = room.frame_binding().digest();
    let channel_pin = if with_map {
        let start = room.entry_start();
        crate::foundation::ChannelContentPin::from_activation(
            world,
            pin.activation_sequence(),
            pin.identity().server_artifact_digest(),
            pin.identity().client_artifact_digest(),
            frame,
            room.map_revision_digest(),
            (start.x, start.y, start.floor),
        )
    } else {
        pin.into_channel_pin()
    };
    let mut deps = Dependencies::with_content(
        channel_pin,
        room.clone(),
        crate::spell::cast::v1_spell_book().map_err(debug)?,
    )?;
    if with_map {
        deps.combat_room = Some(room.clone());
    }
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    if with_map {
        owner.movement_cells = room.movement_cells().into();
    }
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
    admitted.continuity.selected_capabilities = selected;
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
    if matches!(case, Case::JamBusy) {
        let wire = vec![1, 2, 3];
        let (stream, reference) = super::item_mutation_receipt::reserve(&owner, &admitted, &wire)?;
        let command = crate::gameplay_transport::connection::UseCommand {
            game_session_id: admitted.game_session_id,
            command_id: reference.command_id().get(),
            item_fence: admitted.item_fence,
        };
        let permit = owner
            .optional_spell_lane_permit()
            .await
            .ok_or("jam permit")?;
        let held = crate::gameplay_transport::fixture_checkout(h.root.checkout_semantic_pass())
            .map_err(debug)?;
        let result = owner.commit_agent_jam(&permit, command, id(71), wire).await;
        assert!(matches!(result, Err(Some(_))), "checkout must be busy");
        assert!(
            !owner.states.command_ingress.awaiting_use_receipt(reference),
            "a refused checkout cannot leave a transform owner pending"
        );
        drop((held, permit, stream));
        return Ok(());
    }
    if matches!(case, Case::TransformLock) {
        return transform_read_waits(h, &owner, admitted).await;
    }
    if matches!(case, Case::Potion(true)) {
        let fence = admitted.item_fence.ok_or("potion fence")?;
        let record = crate::durability::tibiadrome::Record {
            active: true,
            session: *admitted.game_session_id.as_bytes(),
            generation: fence.scope_ownership_generation.get(),
            ..Default::default()
        };
        sqlx::query("INSERT INTO game_character_tibiadrome(character_id,body) VALUES(encode($1,'hex')::uuid,$2)")
            .bind(id(41).as_slice()).bind(serde_json::to_value(record)?).execute(&h.pool).await?;
    }
    let key = match case {
        Case::Food | Case::TransformLock | Case::JamBusy | Case::InitialReadFailure => {
            "oteryn:item.tibia.i3578"
        }
        Case::TempleInitialReadFailure => crate::durability::item_use::temple_scroll::TEMPLE_SCROLL_KEY,
        Case::Potion(_) => "oteryn:item.tibia.i266",
        Case::PreRead(0) => "oteryn:item.tibia.i3155",
        Case::PreRead(1) => "oteryn:item.tibia.i3031",
        Case::PreRead(2) => crate::durability::consume_transform::CRYSTAL_PACKAGE,
        Case::PreRead(_) => "oteryn:item.tibia.i23734",
        Case::Condition => {
            oteryn_gameplay_progression::condition_potions::ConditionPotion::Transcendence.key()
        }
        Case::CursorReadTimeout
        | Case::Terminal(TerminalOwner::Essence | TerminalOwner::HouseEssence, _)
        | Case::Essence
        | Case::HouseEssence => "oteryn:item.tibia.i43501",
        Case::Rust | Case::Terminal(TerminalOwner::Transform, _) => "oteryn:item.tibia.i9016",
        Case::Terminal(TerminalOwner::Imbuement, _) => "oteryn:item.tibia.i53769",
        Case::Terminal(TerminalOwner::Lottery, _) => "oteryn:item.tibia.i5957",
        Case::Terminal(TerminalOwner::DemonicBlood, _) => "oteryn:item.tibia.i6558",
    };
    let entries = if matches!(
        case,
        Case::TempleInitialReadFailure
            | Case::Terminal(TerminalOwner::Lottery | TerminalOwner::DemonicBlood, _)
    ) {
        vec![(key, 1)]
    } else if matches!(case, Case::Terminal(TerminalOwner::Imbuement, _)) {
        vec![(key, 2), ("oteryn:item.tibia.i3264", 1)]
    } else if matches!(
        case,
        Case::Rust | Case::Terminal(TerminalOwner::Transform, _)
    ) {
        vec![(key, 1), ("oteryn:item.tibia.i8894", 1)]
    } else {
        vec![(key, 2)]
    };
    super::item_look_fixtures::seed_main_backpack(h, &entries).await?;
    if let Case::Terminal(kind, refused) = case {
        return terminal(h, &owner, admitted, kind, refused).await;
    }
    let index = native.item_index().ok_or("item index")?;
    let definition = index
        .definition_ref("Item", key, index.revision(key).ok_or("revision")?)
        .ok_or("definition")?;
    if let Case::PreRead(route) = case {
        let wire = encode_item_use_intent(&UseIntent {
            target: UseTarget::ItemByDefinition(definition),
            use_with: None,
            use_with_map_item: None,
            use_with_position: None,
        })
        .map_err(debug)?;
        let (stream, reference) = super::item_mutation_receipt::reserve(&owner, &admitted, &wire)?;
        let command = crate::gameplay_transport::connection::UseCommand {
            game_session_id: admitted.game_session_id,
            command_id: reference.command_id().get(),
            item_fence: admitted.item_fence,
        };
        let (unavailable, restored) = match route {
            0 => (
                "ALTER TABLE game_durability_fresh_admission_receipts RENAME TO receipt_read_unavailable",
                "ALTER TABLE receipt_read_unavailable RENAME TO game_durability_fresh_admission_receipts",
            ),
            1 => (
                "ALTER TABLE game_item_instances RENAME TO receipt_read_unavailable",
                "ALTER TABLE receipt_read_unavailable RENAME TO game_item_instances",
            ),
            _ => (
                "ALTER TABLE game_item_consume_transform_records RENAME TO receipt_read_unavailable",
                "ALTER TABLE receipt_read_unavailable RENAME TO game_item_consume_transform_records",
            ),
        };
        sqlx::raw_sql(unavailable).execute(&h.pool).await?;
        let action = async {
            let intent = UseIntent {
                target: UseTarget::ItemByDefinition(definition),
                use_with: None,
                use_with_map_item: None,
                use_with_position: None,
            };
            match route {
                0 => {
                    owner
                        .use_legacy_rune(deps.actor, command, intent, None, false, false)
                        .await
                }
                1 => owner
                    .use_coin(
                        deps.actor,
                        command,
                        crate::gameplay_transport::item_view::ItemKey::Instance(id(71)),
                        false,
                    )
                    .await
                    .flatten(),
                2 => Some(
                    owner
                        .use_item_definition(deps.actor, command, definition)
                        .await,
                ),
                _ => owner
                    .use_event_item_impl(deps.actor, command, intent, None, false)
                    .await
                    .map_err(|_| "pre-read entered write recovery")?,
            }
            .ok_or("pre-read must have a sequenced refusal")
        };
        let (result, state) =
            command_write::with_command_write(command_write::ReceiptOutcome::NotIssued, action)
                .await;
        sqlx::raw_sql(restored).execute(&h.pool).await?;
        assert_eq!(
            result?.disposition,
            oteryn_protocol_oteryn::world_object::UseDisposition::Rejected
        );
        assert!(
            matches!(state, command_write::ReceiptOutcome::ReceiptReadFailed(_)),
            "pre-write read provenance: {state:?}"
        );
        assert!(!owner.states.command_ingress.awaiting_use_receipt(reference));
        drop(stream);
        return Ok(());
    }
    if matches!(case, Case::Rust) {
        return rust(h, &owner, admitted, definition, index).await;
    }
    if matches!(case, Case::TempleInitialReadFailure) {
        fail_route_receipt_reads(h).await?;
        let (retained, output, _) = exchange(
            h,
            &owner,
            admitted,
            definition,
            None,
            ExchangeMode::RetryOnReadFailure,
        )
        .await?;
        assert_eq!(
            retained.continuity.next_command_id,
            admitted.continuity.next_command_id,
            "the unreadable Temple receipt must leave its ordinal available for retry"
        );
        assert!(results(&output)?.is_empty(), "Temple USE must disconnect without a result");
        assert_eq!(writes(h).await?, 0);
        return Ok(());
    }
    if matches!(case, Case::InitialReadFailure) {
        return initial_read_failure(h, &owner, admitted, definition).await;
    }
    if matches!(case, Case::CursorReadTimeout) {
        exchange(
            h,
            &owner,
            admitted,
            definition,
            None,
            ExchangeMode::CursorReadTimeout,
        )
        .await?;
        assert_eq!(writes(h).await?, 0, "cursor read never invoked the writer");
        let quantity: i64 = sqlx::query_scalar("SELECT quantity::bigint FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid").bind(id(71).as_slice()).fetch_one(&h.pool).await?;
        assert_eq!(quantity, 2, "cursor timeout did not consume essence");
        return Ok(());
    }
    if matches!(case, Case::Potion(_)) {
        crate::gameplay_transport::actor_spell::tests::wound(
            &mut *owner.states.spell_states.lock().await,
            deps.actor,
            admitted.game_session_id,
            1,
        );
    }
    let (retained, output, payload) =
        exchange(h, &owner, admitted, definition, None, ExchangeMode::LostAck).await?;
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
    assert!(ingress.pending_reconciliation(reference));
    if matches!(case, Case::Rust) {
        let UseReceipt::ConsumeTransform(intent) = receipt else {
            return Err("wrong transform USE recovery owner".into());
        };
        assert_eq!(intent, payload, "canonical owner retains the exact intent");
        assert_eq!(retained.item_fence, admitted.item_fence);
    } else {
        let UseReceipt::Consumable(receipt) = receipt else {
            return Err("wrong USE recovery owner".into());
        };
        assert_eq!(Some(receipt.fence), admitted.item_fence);
        use crate::gameplay_transport::item_use::ConsumableReceipt as C;
        assert!(matches!(
            (&receipt.receipt, case),
            (C::ItemUse(..), Case::Food | Case::Potion(_))
                | (C::ConditionPotion, Case::Condition)
                | (C::RottenEssence(..), Case::Essence | Case::HouseEssence)
        ));
    }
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
    let first_effect = effect_state(h, owner, admitted, case).await?;
    owner
        .recover_pending_use_receipt(&retained)
        .await
        .ok_or("idempotent resume")?;
    assert_eq!(
        effect_state(h, owner, admitted, case).await?,
        first_effect,
        "recovery installs each effect once"
    );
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
    assert_eq!(
        effect_state(h, owner, admitted, case).await?,
        first_effect,
        "wire replay must not restart or duplicate the effect"
    );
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
    let (retained, output, payload) = exchange(
        h,
        owner,
        admitted,
        definition,
        Some(target),
        ExchangeMode::LostAck,
    )
    .await?;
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
    let (retained, output, payload) =
        exchange(h, owner, admitted, definition, None, ExchangeMode::LostAck).await?;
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
    mode: ExchangeMode,
) -> TestResult<(AdmittedSession, Vec<u8>, Vec<u8>)> {
    use crate::gameplay_transport::connection::{IDLE_LIVENESS, serve_admitted};
    use tokio::io::AsyncWriteExt;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let pause = std::sync::Arc::new(command_write::UseWriterPause {
        ready: tokio::sync::Notify::new(),
        resume: tokio::sync::Notify::new(),
        armed: std::sync::atomic::AtomicBool::new(true),
    });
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
        let end = match mode {
            ExchangeMode::LostAck => {
                command_write::with_lost_use_ack(command_write::with_use_writer_pause(
                    std::sync::Arc::clone(&pause),
                    action,
                ))
                .await
            }
            ExchangeMode::Terminal(
                oteryn_protocol_oteryn::world_object::UseDisposition::NotPossible,
            ) => command_write::with_use_writer_pause(std::sync::Arc::clone(&pause), action).await,
            ExchangeMode::Terminal(_)
            | ExchangeMode::RetryOnReadFailure
            | ExchangeMode::RefuseOnReadFailure => action.await,
            ExchangeMode::CursorReadTimeout => {
                let (end, read_failed) = command_write::with_cursor_read_timeout(action).await;
                assert!(read_failed, "cursor timeout must be ReceiptReadFailed");
                end
            }
        };
        if matches!(mode, ExchangeMode::RetryOnReadFailure) {
            assert!(matches!(
                end,
                crate::gameplay_transport::connection::ConnectionEnd::AdmittedThenDisconnected(_)
            ));
        }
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
        let intent = UseIntent {
            target: UseTarget::Item(source.ok_or("source snapshot handle")?),
            use_with: None,
            use_with_map_item: target.map(oteryn_protocol_oteryn::world_object::MapUseTarget::Item),
            use_with_position: None,
        };
        let payload = encode_item_use_intent(&intent).map_err(debug)?;
        assert_eq!(
            oteryn_protocol_oteryn::world_object::decode_use_intent_target(
                admitted.continuity.selected_capabilities.as_slice(),
                &payload,
            )
            .map_err(debug)?,
            intent,
            "the negotiated USE codec must admit the fixture's complete intent"
        );
        h.root.maintain_ready_once().await.map_err(debug)?;
        let holder = if matches!(
            mode,
            ExchangeMode::RetryOnReadFailure | ExchangeMode::RefuseOnReadFailure,
        ) {
            None
        } else {
            Some(crate::gameplay_transport::fixture_checkout(h.root.checkout_ready()).map_err(debug)?)
        };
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
        if let Some(mut holder) = holder {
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
        }
        if matches!(mode, ExchangeMode::LostAck) {
            // A ready holder is not evidence that House USE entered its writer.
            // Keep the socket open until the real lost-ack path closes the server.
            tokio::time::timeout(std::time::Duration::from_secs(10), pause.ready.notified())
                .await?;
            let reference = crate::foundation::CommandRef::new(
                admitted.game_session_id,
                crate::foundation::CommandId::new(admitted.continuity.next_command_id)
                    .map_err(debug)?,
            );
            assert!(
                owner.states.command_ingress.awaiting_use_receipt(reference),
                "the real writer must retain its USE owner before losing acknowledgement"
            );
            pause.resume.notify_one();
        }
        if matches!(
            mode,
            ExchangeMode::Terminal(
                oteryn_protocol_oteryn::world_object::UseDisposition::NotPossible
            )
        ) {
            tokio::time::timeout(std::time::Duration::from_secs(10), pause.ready.notified())
                .await?;
            // Transplant only fixture state while the writer is paused. Schedules are
            // immutable in production, so use the same local seeding scope as setup.
            let mut tx = h.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role=replica")
                .execute(&mut *tx)
                .await?;
            let updated = sqlx::query("UPDATE game_spell_item_temporal_schedules SET expires_at_unix_ms=floor(extract(epoch FROM clock_timestamp())*1000)::bigint-1 WHERE item_instance_id=encode($1,'hex')::uuid")
                .bind(id(71).as_slice()).execute(&mut *tx).await?;
            assert_eq!(
                updated.rows_affected(),
                1,
                "expire exactly the prepared scroll"
            );
            tx.commit().await?;
            pause.resume.notify_one();
        }
        if matches!(
            mode,
            ExchangeMode::Terminal(_) | ExchangeMode::CursorReadTimeout | ExchangeMode::RefuseOnReadFailure,
        ) {
            let expected = match mode {
                ExchangeMode::Terminal(value) => value,
                // ReceiptReadFailed uses the shared sequenced USE read-refusal codec.
                ExchangeMode::CursorReadTimeout | ExchangeMode::RefuseOnReadFailure => {
                    oteryn_protocol_oteryn::world_object::UseDisposition::Rejected
                }
                ExchangeMode::LostAck | ExchangeMode::RetryOnReadFailure => {
                    return Err("this exchange expects no terminal reply".into());
                }
            };
            // A stale targeted USE is answered by the map resync control, not by a result
            // (serve/command.rs), and its replay repeats that control.
            let resync = target_definition.is_some()
                && expected == oteryn_protocol_oteryn::world_object::UseDisposition::StaleState;
            let status = if resync {
                read_map_resync(
                    &mut client,
                    &mut output,
                    admitted.continuity.next_command_id,
                )
                .await?;
                oteryn_protocol_oteryn::CommandStatus::Rejected
            } else {
                let (status, disposition) = read_reply(&mut client, &mut output).await?;
                assert_eq!(
                    disposition, expected,
                    "keep the specific definitive disposition"
                );
                status
            };
            assert_ne!(
                status,
                oteryn_protocol_oteryn::CommandStatus::DuplicateReplay
            );
            if matches!(
                mode,
                ExchangeMode::CursorReadTimeout
                    | ExchangeMode::RefuseOnReadFailure
                    | ExchangeMode::Terminal(
                        oteryn_protocol_oteryn::world_object::UseDisposition::Rejected
                    )
            ) {
                assert_eq!(status, oteryn_protocol_oteryn::CommandStatus::Rejected);
            }
            h.root.request_ready();
            h.root.maintain_ready_once().await.map_err(debug)?;
            if matches!(mode, ExchangeMode::Terminal(_) | ExchangeMode::RefuseOnReadFailure) {
                client
                    .write_all(&u32::try_from(frame.len())?.to_be_bytes())
                    .await?;
                client.write_all(&frame).await?;
                if resync {
                    read_map_resync(
                        &mut client,
                        &mut output,
                        admitted.continuity.next_command_id,
                    )
                    .await?;
                } else {
                    let replay = read_reply(&mut client, &mut output).await?;
                    assert_eq!(
                        replay,
                        (
                            oteryn_protocol_oteryn::CommandStatus::DuplicateReplay,
                            expected
                        ),
                        "the cached definitive refusal keeps its specific reason"
                    );
                }
            }
            // The next command uses the same socket and ordinal stream.
            let next_payload = encode_item_use_intent(&UseIntent {
                target: UseTarget::ItemByDefinition(
                    std::num::NonZeroU32::new(u32::MAX).ok_or("invalid definition")?,
                ),
                use_with: None,
                use_with_map_item: None,
                use_with_position: None,
            })
            .map_err(debug)?;
            let next = oteryn_protocol_oteryn::encode_client_command(
                admitted.continuity.connection_generation,
                &oteryn_protocol_oteryn::ClientCommandValue {
                    command_id: admitted.continuity.next_command_id + 1,
                    command_type: oteryn_protocol_oteryn::world_object::COMMAND_TYPE_USE_INTENT,
                    payload: if matches!(mode, ExchangeMode::RefuseOnReadFailure) {
                        &payload
                    } else {
                        &next_payload
                    },
                },
            )
            .map_err(debug)?;
            client
                .write_all(&u32::try_from(next.len())?.to_be_bytes())
                .await?;
            client.write_all(&next).await?;
            let next = read_reply(&mut client, &mut output).await?;
            if matches!(mode, ExchangeMode::RefuseOnReadFailure) {
                assert_eq!(next, (oteryn_protocol_oteryn::CommandStatus::Rejected, expected));
            }
        }
        use tokio::io::AsyncReadExt;
        if matches!(mode, ExchangeMode::LostAck) {
            tokio::time::timeout(std::time::Duration::from_secs(15), async {
                loop {
                    let first = match client.read_u8().await {
                        Ok(first) => first,
                        Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => break,
                        Err(error) => return Err(error.into()),
                    };
                    let mut length = [first, 0, 0, 0];
                    client.read_exact(&mut length[1..]).await?;
                    let mut raw = vec![0; usize::try_from(u32::from_be_bytes(length))?];
                    client.read_exact(&mut raw).await?;
                    output.extend_from_slice(&length);
                    output.extend_from_slice(&raw);
                    assert!(
                        results(&output)?.is_empty(),
                        "uncertain USE must not send a terminal ordinary rejection"
                    );
                }
                Ok::<_, Box<dyn std::error::Error>>(())
            })
            .await??;
        } else if matches!(mode, ExchangeMode::RetryOnReadFailure) {
            use std::io::ErrorKind;
            let response = read_reply(&mut client, &mut output).await;
            match response {
                Ok(reply) => {
                    client.shutdown().await?;
                    return Err(format!("unreadable Temple receipt returned {reply:?} instead of disconnecting").into());
                }
                Err(error) if error.downcast_ref::<std::io::Error>().is_some_and(|error| error.kind() == ErrorKind::UnexpectedEof) => {}
                Err(error) => return Err(error),
            }
        } else {
            client.shutdown().await?;
            client.read_to_end(&mut output).await?;
        }
        Ok::<_, Box<dyn std::error::Error>>((output, payload))
    };
    let (end, driven) = tokio::join!(serving, driving);
    let (output, payload) = driven?;
    Ok((end?, output, payload))
}

async fn writes(h: &Harness) -> TestResult<i64> {
    Ok(sqlx::query_scalar("SELECT (SELECT count(*) FROM game_item_use_records) + (SELECT count(*) FROM game_item_consume_transform_records) + (SELECT count(*) FROM game_tibiadrome_supply_receipts)")
        .fetch_one(&h.pool).await?)
}

pub(super) async fn terminal(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    kind: TerminalOwner,
    refused: bool,
) -> TestResult {
    use oteryn_protocol_oteryn::world_object::UseDisposition as D;
    let native = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .ok_or("native")?;
    let index = native.item_index().ok_or("index")?;
    let (key, target, expected) = match kind {
        TerminalOwner::Imbuement => (
            "oteryn:item.tibia.i53769",
            Some("oteryn:item.tibia.i3264"),
            if refused { D::StaleState } else { D::Committed },
        ),
        TerminalOwner::Transform => (
            "oteryn:item.tibia.i9016",
            Some("oteryn:item.tibia.i8894"),
            if refused { D::Rejected } else { D::Committed },
        ),
        TerminalOwner::Lottery => (
            "oteryn:item.tibia.i5957",
            None,
            if refused { D::Rejected } else { D::Committed },
        ),
        TerminalOwner::DemonicBlood => (
            "oteryn:item.tibia.i6558",
            None,
            if refused { D::Rejected } else { D::Committed },
        ),
        TerminalOwner::Essence | TerminalOwner::HouseEssence => (
            "oteryn:item.tibia.i43501",
            None,
            if refused { D::Rejected } else { D::Committed },
        ),
    };
    assert!(
        !expected.needs_world_interaction()
            || admitted.continuity.selected_capabilities.contains(
                oteryn_protocol_oteryn::world_interaction::CAPABILITY_WORLD_INTERACTION_V1,
            ),
        "the fixture must negotiate its expected definitive USE disposition"
    );
    if refused {
        // Real PostgreSQL errors at the write statement, after route PREPARE.
        let function = if matches!(kind, TerminalOwner::Imbuement) {
            "CREATE FUNCTION receipt_all_refuse_write() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN RAISE EXCEPTION 'receipt_all definitive refusal' USING ERRCODE='23514'; END $$"
        } else {
            "CREATE FUNCTION receipt_all_refuse_write() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN RAISE EXCEPTION 'receipt_all definitive refusal' USING ERRCODE='25P04'; END $$"
        };
        sqlx::raw_sql(function).execute(&h.pool).await?;
        let trigger = match kind {
            TerminalOwner::Imbuement => {
                "CREATE TRIGGER receipt_all_refuse BEFORE INSERT ON game_item_imbuement_item_records FOR EACH ROW EXECUTE FUNCTION receipt_all_refuse_write()"
            }
            TerminalOwner::Transform | TerminalOwner::Lottery | TerminalOwner::DemonicBlood => {
                "CREATE TRIGGER receipt_all_refuse BEFORE INSERT ON game_item_consume_transform_records FOR EACH ROW EXECUTE FUNCTION receipt_all_refuse_write()"
            }
            _ => {
                "CREATE TRIGGER receipt_all_refuse BEFORE INSERT ON game_item_use_records FOR EACH ROW EXECUTE FUNCTION receipt_all_refuse_write()"
            }
        };
        sqlx::raw_sql(trigger).execute(&h.pool).await?;
    }
    let definition = index
        .definition_ref("Item", key, "definition-r1")
        .ok_or("terminal source")?;
    let target = target
        .map(|key| {
            index
                .definition_ref("Item", key, "definition-r1")
                .ok_or("terminal target")
        })
        .transpose()?;
    let (retained, _, _) = exchange(
        h,
        owner,
        admitted,
        definition,
        target,
        ExchangeMode::Terminal(expected),
    )
    .await?;
    if matches!(kind, TerminalOwner::Lottery | TerminalOwner::DemonicBlood) {
        let records: i64 =
            sqlx::query_scalar("SELECT count(*) FROM game_item_consume_transform_records")
                .fetch_one(&h.pool)
                .await?;
        assert_eq!(
            records,
            i64::from(!refused),
            "only the committed command writes a transform receipt"
        );
    }
    assert!(
        owner
            .states
            .command_ingress
            .pending_use_receipt(retained.game_session_id, retained.item_fence)
            .flatten()
            .is_none()
    );
    Ok(())
}

async fn read_reply(
    client: &mut tokio::io::DuplexStream,
    output: &mut Vec<u8>,
) -> TestResult<(
    oteryn_protocol_oteryn::CommandStatus,
    oteryn_protocol_oteryn::world_object::UseDisposition,
)> {
    tokio::time::timeout(std::time::Duration::from_secs(15), async {
        loop {
            let raw = super::item_look_fixtures::read_frame(client).await?;
            let envelope = crate::foundation::decode_wire_envelope(&raw).map_err(debug)?;
            output.extend_from_slice(&u32::try_from(raw.len())?.to_be_bytes());
            output.extend_from_slice(&raw);
            if envelope.message_type() == oteryn_protocol_oteryn::MessageType::CommandResult {
                let reply = oteryn_protocol_oteryn::decode_command_result(envelope.payload())
                    .map_err(debug)?;
                return Ok((
                    reply.status,
                    oteryn_protocol_oteryn::world_object::decode_use_result(reply.payload)
                        .map_err(debug)?,
                ));
            }
        }
    })
    .await?
}

async fn read_map_resync(
    client: &mut tokio::io::DuplexStream,
    output: &mut Vec<u8>,
    command_id: u64,
) -> TestResult {
    tokio::time::timeout(std::time::Duration::from_secs(15), async {
        loop {
            let raw = super::item_look_fixtures::read_frame(client).await?;
            let envelope = crate::foundation::decode_wire_envelope(&raw).map_err(debug)?;
            output.extend_from_slice(&u32::try_from(raw.len())?.to_be_bytes());
            output.extend_from_slice(&raw);
            assert_ne!(
                envelope.message_type(),
                oteryn_protocol_oteryn::MessageType::CommandResult,
                "a stale targeted USE has no result"
            );
            if envelope.message_type() == oteryn_protocol_oteryn::MessageType::ProtocolError {
                let error = oteryn_protocol_oteryn::decode_protocol_error(envelope.payload())
                    .map_err(debug)?;
                assert_eq!(error.related_command_id, command_id);
                assert_eq!(
                    error.error_code,
                    crate::foundation::FoundationProtocolError::StateRevisionMismatch.code()
                );
                assert_eq!(
                    error.disposition,
                    oteryn_protocol_oteryn::ProtocolDisposition::ResyncRequired
                );
                return Ok(());
            }
        }
    })
    .await?
}

async fn effect_state(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    case: Case,
) -> TestResult<String> {
    if matches!(case, Case::Rust) {
        return Ok(String::new());
    }
    let quantity: i64 = sqlx::query_scalar("SELECT quantity::bigint FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid").bind(id(71).as_slice()).fetch_one(&h.pool).await?;
    if matches!(case, Case::Potion(true)) {
        assert_eq!(quantity, 2, "Tibiadrome preserves the source");
        let runtime = owner.runtime.lock().await;
        let states = owner.states.spell_states.lock().await;
        assert_eq!(
            states
                .get(
                    &runtime,
                    admitted.runtime_actor.ok_or("potion actor")?,
                    admitted.game_session_id
                )
                .ok_or("potion state")?
                .vitals()
                .health,
            1,
            "no late restore"
        );
        return Ok("preserved potion".to_owned());
    }
    assert_eq!(quantity, 1, "one source unit consumed");
    if matches!(case, Case::Potion(false)) {
        let runtime = owner.runtime.lock().await;
        let states = owner.states.spell_states.lock().await;
        assert_eq!(
            states
                .get(
                    &runtime,
                    admitted.runtime_actor.ok_or("potion actor")?,
                    admitted.game_session_id
                )
                .ok_or("potion state")?
                .vitals()
                .health,
            1,
            "no late restore"
        );
        return Ok("spent potion".to_owned());
    }
    if matches!(case, Case::Essence | Case::HouseEssence) {
        let track =
            oteryn_gameplay_quests::quest::rotten_blood::essence("oteryn:item.tibia.i43501")
                .ok_or("essence track")?
                .track;
        let value: i64 = sqlx::query_scalar("SELECT value FROM game_character_quest_tracks WHERE character_id=encode($1,'hex')::uuid AND track_key=$2").bind(id(41).as_slice()).bind(track).fetch_one(&h.pool).await?;
        assert_eq!(value, 1, "the paired quest effect exists exactly once");
        return Ok(value.to_string());
    }
    let interval: Option<(String, String)> = if matches!(case, Case::Condition) {
        Some(sqlx::query_as("SELECT applied_owner_micros::text,expires_owner_micros::text FROM game_item_condition_potion_receipts WHERE condition_key=$1")
            .bind(oteryn_gameplay_progression::condition_potions::ConditionPotion::Transcendence.key()).fetch_one(&h.pool).await?)
    } else {
        None
    };
    let runtime = owner.runtime.lock().await;
    let states = owner.states.spell_states.lock().await;
    let state = states
        .get(
            &runtime,
            admitted.runtime_actor.ok_or("effect actor")?,
            admitted.game_session_id,
        )
        .ok_or("effect state")?;
    if let Some((start, end)) = interval {
        let key =
            oteryn_gameplay_progression::condition_potions::ConditionPotion::Transcendence.key();
        let matches: Vec<_> = state
            .conditions
            .instances()
            .iter()
            .filter(|c| c.definition().key() == key)
            .collect();
        assert_eq!(matches.len(), 1);
        let start = start.parse::<u64>()?;
        assert_eq!(
            matches[0].started_at(),
            start,
            "resume cannot restart the buff"
        );
        assert_eq!(
            end.parse::<u64>()? - start,
            u64::from(oteryn_gameplay_progression::condition_potions::DURATION_MS) * 1000
        );
        assert_ne!(
            state.conditions.skill_adjustments(start),
            Some(Default::default()),
            "the live buff is installed"
        );
        Ok(start.to_string())
    } else {
        let native = owner
            .active_generation
            .and_then(|g| g.native_gameplay())
            .ok_or("native food")?;
        let record = native
            .item_policy("oteryn:item.tibia.i3578", "definition-r1")
            .ok_or("food policy")?
            .record();
        let crate::content::ReferenceItemField::Known(
            crate::content::ReferenceItemConsumption::Food(_),
        ) = &record.semantics.consumption
        else {
            return Err("food consumption".into());
        };
        assert!(
            state
                .conditions
                .get(oteryn_gameplay_domain::domain::condition::ConflictKey::FoodRegeneration)
                .is_none(),
            "ITEM-USE-0: a burn first proven on resume grants no late regeneration"
        );
        Ok("no late food effect".to_owned())
    }
}

async fn transform_read_waits(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    let fence = admitted.item_fence.ok_or("lock fence")?;
    let command = crate::foundation::CommandRef::new(
        admitted.game_session_id,
        crate::foundation::CommandId::new(1).map_err(debug)?,
    );
    let mut lock = h.pool.begin().await?;
    let blocker: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
        .fetch_one(&mut *lock)
        .await?;
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('oteryn:consume-transform:' || encode($1,'hex') || ':' || $2,0))")
        .bind(command.game_session_id().as_bytes().as_slice()).bind("1").execute(&mut *lock).await?;
    let read = owner
        .root
        .read_consume_transform_receipt(owner.character, fence, command, vec![1]);
    tokio::pin!(read);
    let blocked = async {
        loop {
            let waiting: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM pg_stat_activity WHERE $1=ANY(pg_blocking_pids(pid)))",
            )
            .bind(blocker)
            .fetch_one(&h.pool)
            .await?;
            if waiting {
                return TestResult::Ok(());
            }
            tokio::task::yield_now().await;
        }
    };
    tokio::select! {
        result = &mut read => return Err(format!("receipt reader passed an in-flight writer: {result:?}").into()),
        result = tokio::time::timeout(std::time::Duration::from_secs(10), blocked) => result??,
    }
    lock.rollback().await?;
    assert!(read.await.map_err(debug)?.is_none());
    Ok(())
}

pub(super) async fn initial_read_failure(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    definition: std::num::NonZeroU32,
) -> TestResult {
    assert_eq!(writes(h).await?, 0, "fresh receipt failure fixture has no prior use");
    fail_route_receipt_reads(h).await?;
    let (retained, _, _) = exchange(
        h,
        owner,
        admitted,
        definition,
        None,
        ExchangeMode::RefuseOnReadFailure,
    )
    .await?;
    assert_eq!(retained.continuity.next_command_id, admitted.continuity.next_command_id + 2);
    assert_eq!(writes(h).await?, 0, "receipt read failure issued no write");
    Ok(())
}

pub(super) async fn fail_route_receipt_reads(h: &Harness) -> TestResult {
    sqlx::raw_sql("CREATE OR REPLACE FUNCTION game_item_route_receipt(p_session UUID,p_command NUMERIC,p_character UUID,p_world UUID,p_channel UUID,p_instance UUID,p_connection NUMERIC,p_lease NUMERIC,p_scope NUMERIC,p_fence BYTEA,p_command_type BIGINT,p_wire BYTEA) RETURNS TABLE(kind TEXT,payload BYTEA,effects JSONB,recipe TEXT) LANGUAGE plpgsql AS $$ BEGIN RAISE EXCEPTION 'receipt read unavailable' USING ERRCODE='57014'; END $$;").execute(&h.pool).await?;
    Ok(())
}
