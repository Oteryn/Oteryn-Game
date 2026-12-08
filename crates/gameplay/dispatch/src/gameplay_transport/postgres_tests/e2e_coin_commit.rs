//! PostgreSQL coin USE continuity at the post-COMMIT boundary.
use super::e2e_coin_restart::{drain_retired_holder, publish_restart_reset};
use super::fixture::{Harness, debug, id, run};
use super::house_transfer_fixtures::{RecoveryIdentifiers, RecoverySource, prepare_owned_session};
use super::item_look_fixtures::seed_main_backpack;
use super::{Dependencies, TestResult, maintain_ready};
use crate::content::native_gameplay::test_support::activated_with_loot_tables;
use crate::durability::coin_exchange::{MAGIC_CONVERTER_ACTIVE, MAGIC_CONVERTER_INACTIVE};
use crate::durability::runtime_scope_assignment::{
    AssignmentCommand, AssignmentOutcome, AssignmentRequest, ControlActor, NodeIncarnationProof,
    OperationKey, RuntimeScopeAssignmentWriter,
};
use crate::foundation::{
    ChannelContentPin, ChannelId, ChannelRuntimeV1, CharacterId, CommandId, CommandRef,
    ExactActorRef, GameSessionId, RuntimeScopeRefV1, ScopeOwnershipGeneration, WorldId,
};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    AdmissionRefusal, AdmittedSession, ConnectionEnd, ControlLossResult, FirstEntryOutcome,
    FreshAdmissionAttempt, FreshAdmissionAuthority, IDLE_LIVENESS, UseCommand, UseOutcome,
    admit_frame, serve_admitted,
};
use crate::gameplay_transport::item_view::{InventoryItems, ItemKey, SessionItemView};
use crate::gameplay_transport::session_ingress::SessionCommands;
use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
use crate::gameplay_transport::world_map::{MapUpdate, MapViewError, SessionMapView};
use crate::gameplay_transport::{
    ComposedFreshAdmission, SecureIdentifiers, item_fence_of,
    world_spatial::{ChannelEntities, WorldSpatialObservation},
};
use oteryn_protocol_oteryn::item_view::{
    ItemEntry, STATE_DOMAIN_CHARACTER_INVENTORY, decode_character_inventory,
};
use oteryn_protocol_oteryn::recovery::{ClientResumeValue, encode_client_resume};
use oteryn_protocol_oteryn::world_object::{
    COMMAND_TYPE_USE_INTENT, UseDisposition, UseIntent, UseTarget, decode_use_result,
    encode_item_use_intent,
};
use oteryn_protocol_oteryn::{
    ClientBootstrapValue, ClientCommandValue, CommandStatus, MessageType, decode_command_result,
    decode_snapshot_chunk, decode_wire_envelope, encode_client_bootstrap, encode_client_command,
};
use serde_json::Value;
use std::num::NonZeroU32;
use std::time::{Duration, Instant};
use tokio::io::{AsyncWriteExt, DuplexStream};

const GOLD: &str = "oteryn:item.tibia.i3031";
const PLATINUM: &str = "oteryn:item.tibia.i3035";
const CRYSTAL: &str = "oteryn:item.tibia.i3043";
const BUNDLE_REQUIRED: &[u32] = &[
    oteryn_protocol_oteryn::world_interaction::CAPABILITY_WORLD_INTERACTION_V1,
    oteryn_protocol_oteryn::world_map::CAPABILITY_WORLD_MAP_VIEW_V1,
    oteryn_protocol_oteryn::capability_tables::CAPABILITY_WORLD_SPATIAL_FIELDS,
];
const SUPPORTED: &[u32] = &[4, 6, 11, 15, 18, 30, 171];
const DEADLINE: Duration = Duration::from_secs(30);

#[test]
fn e2e_coin_exchange_unknown_commit_signed_replay() -> TestResult {
    on_postgres("e2e_coin_exchange", false)
}

#[test]
fn e2e_coin_converter_unknown_commit_fenced_restart() -> TestResult {
    on_postgres("e2e_coin_converter", true)
}

fn on_postgres(label: &'static str, converter: bool) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let started = Instant::now();
    eprintln!("{label} start elapsed_ms=0");
    let worker = std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            run(async |admin| {
                tokio::time::timeout(Duration::from_secs(150), async {
                    let h = Harness::create_with_admission_seed(admin, label, true, false).await?;
                    let result =
                        tokio::time::timeout(Duration::from_secs(120), exercise(&h, converter))
                            .await;
                    let cleanup = h.cleanup().await;
                    result??;
                    cleanup
                })
                .await?
            })
            .map_err(|error| error.to_string())
        })?;
    let result = worker.join();
    eprintln!("{label} end elapsed_ms={}", started.elapsed().as_millis());
    result.map_err(|_| "coin wire test thread panicked")??;
    Ok(())
}

async fn exercise(h: &Harness, converter: bool) -> TestResult {
    let source = RecoverySource::start(h).await?;
    prepare_owned_session(h).await?;
    if converter {
        super::atelier_fixtures::fixture::eligible(&h.pool).await?;
        // Use 99 gold to keep an enabled converter idle throughout the restart.
        seed_main_backpack(h, &[(GOLD, 99), (PLATINUM, 2), (MAGIC_CONVERTER_ACTIVE, 1)]).await?;
    } else {
        seed_main_backpack(h, &[(GOLD, 100)]).await?;
    }
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, pin) = if converter {
        // Fresh entry settles offline training against the Character's content revision.
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(world, "content-1")?
    } else {
        activated_with_loot_tables(world, None)
    };
    let active = controller.active().ok_or("active generation")?;
    let native = active.native_gameplay().ok_or("native generation")?;
    let index = native.item_index().ok_or("item index")?;
    let keys = [
        GOLD,
        PLATINUM,
        CRYSTAL,
        MAGIC_CONVERTER_INACTIVE,
        MAGIC_CONVERTER_ACTIVE,
    ];
    let definition = |key: &str| index.definition_ref("Item", key, "definition-r1");
    let refs = keys.map(definition);
    let [
        Some(gold),
        Some(platinum),
        Some(crystal),
        Some(inactive),
        Some(enabled),
    ] = refs
    else {
        return Err("coin definitions missing".into());
    };
    let refs = [gold, platinum, crystal, inactive, enabled];
    let bag = "oteryn:item.tibia.i2854";
    let (bytes, pins) = crate::map::boot::tests::bundle_with_item_ids(
        (bag, definition(bag).ok_or("backpack definition")?.get() - 1),
        (GOLD, gold.get() - 1),
    );
    let base_map = crate::map::load(&bytes, &pins).map_err(debug)?;
    let map = crate::map::boot::boot(
        &bytes,
        &crate::map::boot::BootPins {
            bundle: pins,
            map_revision: crate::map::overlay::map_revision(&base_map),
            start: crate::map::overlay::TilePos {
                x: 2,
                y: 0,
                floor: -7,
            },
        },
        world,
        ChannelId::decode(&id(43)).map_err(debug)?,
        |key| {
            let policy = native.item_policy(key, "definition-r1")?.record();
            let crate::content::ReferenceItemField::Known(physical) = &policy.semantics.physical
            else {
                return None;
            };
            Some(crate::map::facts::ItemDefinition {
                reference: definition(key)?,
                solid: policy.attributes.blocks_movement,
                blocks_projectile: policy.attributes.blocks_projectile.unwrap_or(true),
                pickupable: physical.pickupable == crate::content::ReferenceItemField::Known(true),
                door: false,
            })
        },
    )
    .map_err(debug)?;
    let room = pin.qualified_room();
    let cells = map.movement_cells(room.movement_cells()).map_err(debug)?;
    let room = if converter {
        room.bundle_view(
            cells.clone(),
            map.frame_binding_digest(world),
            map.map_revision_digest(),
            crate::content::NativeEntryStart {
                x: 2,
                y: 0,
                floor: 7,
            },
        )
        .ok_or("coin bundle entry room")?
    } else {
        room.clone()
    };
    let channel_pin = ChannelContentPin::from_activation(
        world,
        pin.activation_sequence(),
        pin.identity().server_artifact_digest(),
        pin.identity().client_artifact_digest(),
        room.frame_binding().digest(),
        room.map_revision_digest(),
        (2, 0, 7),
    );
    let deps = Dependencies::with_content(channel_pin, room, native.spell_book().clone())?;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(active);
    owner.movement_cells = (&cells).into();
    owner.evidence = &source.evidence;
    sqlx::query(
        "INSERT INTO game_character_equipment_state(character_id,revision)
                 VALUES (encode($1,'hex')::uuid,1) ON CONFLICT DO NOTHING",
    )
    .bind(id(41).as_slice())
    .execute(&h.pool)
    .await?;
    sqlx::query(
        "INSERT INTO game_control_scope_grants VALUES
                 (session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)",
    )
    .bind(id(42).as_slice())
    .bind(id(43).as_slice())
    .execute(&h.pool)
    .await?;
    sqlx::query(
        "SELECT game_content_record_activation(encode($1,'hex')::uuid,
                 encode($2,'hex')::uuid,1,NULL,$3,$4,$5)",
    )
    .bind(id(42).as_slice())
    .bind(id(43).as_slice())
    .bind(pin.identity().server_artifact_digest().as_slice())
    .bind(pin.identity().client_artifact_digest().as_slice())
    .bind(deps.room.frame_binding().digest().as_slice())
    .execute(&h.pool)
    .await?;
    deps.initialize(&owner).await;
    deps.runtime
        .lock()
        .await
        .initialize_first_entry_position(deps.actor)
        .map_err(debug)?;
    let mut admitted = deps.admitted;
    let (current, _) =
        crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
            .current_session_at(admitted.game_session_id)
            .await?;
    admitted.item_fence = Some(item_fence_of(current).ok_or("current item fence")?);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), SUPPORTED)
            .ok_or("coin capabilities")?;
    assert_eq!(
        admitted.continuity.selected_capabilities.as_slice(),
        SUPPORTED
    );
    owner.states.command_ingress.admit(admitted.game_session_id);
    if converter {
        converter_restart(h, &deps, owner, admitted, refs).await
    } else {
        exchange_replay(h, &owner, admitted, refs).await
    }
}

async fn snapshot(client: &mut DuplexStream) -> TestResult<Vec<Vec<u8>>> {
    let mut chunks = Vec::new();
    loop {
        let frame = read_frame(client).await?;
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        match envelope.message_type() {
            MessageType::SnapshotChunk => chunks.push(envelope.payload().to_vec()),
            MessageType::SnapshotCommit => return Ok(chunks),
            _ => {}
        }
    }
}

fn inventory(chunks: &[Vec<u8>]) -> TestResult<Vec<ItemEntry>> {
    let mut inventory = None;
    for chunk in chunks {
        let (_, domains) = decode_snapshot_chunk(chunk).map_err(debug)?;
        for domain in domains {
            if domain.domain_id == STATE_DOMAIN_CHARACTER_INVENTORY {
                assert!(inventory.is_none(), "one character inventory snapshot");
                let view = decode_character_inventory(domain.payload).map_err(debug)?;
                assert!(view.main_backpack.is_some());
                inventory = Some(view.entries);
            }
        }
    }
    inventory.ok_or_else(|| "snapshot lacks inventory domain".into())
}

fn counts(items: &[ItemEntry], refs: [NonZeroU32; 5]) -> [u32; 5] {
    refs.map(|reference| {
        items
            .iter()
            .filter(|item| item.item_definition_ref == reference)
            .map(|item| item.count.get())
            .sum()
    })
}

#[derive(Debug, PartialEq, Eq)]
struct Durable {
    counts: [i64; 5],
    carried: Vec<Value>,
    instances: Vec<Value>,
    audit: Vec<Value>,
    exchanges: Vec<Value>,
    toggles: Vec<Value>,
}

impl Durable {
    fn value(&self) -> i64 {
        self.counts[0] + 100 * self.counts[1] + 10_000 * self.counts[2]
    }
}

async fn durable(h: &Harness) -> TestResult<Durable> {
    let mut read = h.pool.begin().await?;
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY")
        .execute(&mut *read)
        .await?;
    let carried: Vec<Value> = sqlx::query_scalar(
        "SELECT jsonb_build_object('item',to_jsonb(i),'placement',to_jsonb(e),'timed',to_jsonb(t))
           FROM game_item_container_entries e JOIN game_item_instances i USING(item_instance_id)
           LEFT JOIN game_item_timed_states t USING(item_instance_id)
          WHERE e.character_id=encode($1,'hex')::uuid ORDER BY e.item_instance_id",
    )
    .bind(id(41).as_slice())
    .fetch_all(&mut *read)
    .await?;
    let counts = [
        GOLD,
        PLATINUM,
        CRYSTAL,
        MAGIC_CONVERTER_INACTIVE,
        MAGIC_CONVERTER_ACTIVE,
    ]
    .map(|key| {
        carried
            .iter()
            .filter(|row| row["item"]["definition_production_key"] == key)
            .filter_map(|row| row["item"]["quantity"].as_i64())
            .sum()
    });
    let instances = sqlx::query_scalar(
        "SELECT to_jsonb(i) FROM game_item_instances i ORDER BY item_instance_id",
    )
    .fetch_all(&mut *read)
    .await?;
    // The isolated database includes audit rows for retired inputs as well as live items.
    let audit =
        sqlx::query_scalar("SELECT to_jsonb(a) FROM game_item_audit_outbox a ORDER BY event_id")
            .fetch_all(&mut *read)
            .await?;
    let exchanges = sqlx::query_scalar(
        "SELECT to_jsonb(r) FROM game_coin_exchange_receipts r
        WHERE character_id=encode($1,'hex')::uuid ORDER BY game_session_id,command_id",
    )
    .bind(id(41).as_slice())
    .fetch_all(&mut *read)
    .await?;
    let toggles = sqlx::query_scalar("SELECT to_jsonb(w) FROM game_item_timed_state_writes w
        WHERE holder_character_id=encode($1,'hex')::uuid AND cause=9 ORDER BY item_instance_id,expected_revision")
        .bind(id(41).as_slice()).fetch_all(&mut *read).await?;
    read.commit().await?;
    Ok(Durable {
        counts,
        carried,
        instances,
        audit,
        exchanges,
        toggles,
    })
}

enum Reply {
    Suppressed,
    Committed,
}

async fn wire_use(
    owner: &impl FreshAdmissionAuthority,
    admitted: AdmittedSession,
    target: NonZeroU32,
    reply: Reply,
) -> TestResult<(AdmittedSession, Vec<u8>)> {
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serve = async move { serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await };
    let drive = async {
        let items = inventory(&snapshot(&mut client).await?)?;
        let handle = items
            .iter()
            .find(|item| item.item_definition_ref == target)
            .ok_or("USE target missing from snapshot")?
            .handle;
        let payload = encode_item_use_intent(&UseIntent {
            target: UseTarget::Item(handle),
            use_with: None,
            use_with_map_item: None,
            use_with_position: None,
        })
        .map_err(debug)?;
        let ordinal = admitted.continuity.next_command_id;
        let command = encode_client_command(
            admitted.continuity.connection_generation,
            &ClientCommandValue {
                command_id: ordinal,
                command_type: COMMAND_TYPE_USE_INTENT,
                payload: &payload,
            },
        )
        .map_err(debug)?;
        write_frame(&mut client, &command).await?;
        client.shutdown().await?;
        let mut committed = false;
        loop {
            let raw = match read_frame(&mut client).await {
                Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => break,
                other => other?,
            };
            let frame = decode_wire_envelope(&raw).map_err(debug)?;
            if frame.message_type() == MessageType::CommandResult {
                let result = decode_command_result(frame.payload()).map_err(debug)?;
                assert_eq!(result.command_id, ordinal);
                assert!(
                    matches!(reply, Reply::Committed),
                    "lost acknowledgement yielded a terminal result"
                );
                assert!(!committed, "more than one terminal result");
                assert_eq!(result.status, CommandStatus::Accepted);
                assert_eq!(
                    decode_use_result(result.payload).map_err(debug)?,
                    UseDisposition::Committed
                );
                committed = true;
            }
        }
        assert_eq!(committed, matches!(reply, Reply::Committed));
        Ok::<_, Box<dyn std::error::Error>>(payload)
    };
    let (end, wire) =
        tokio::time::timeout(DEADLINE, async { tokio::join!(Box::pin(serve), drive) }).await?;
    let wire = wire?;
    let ConnectionEnd::AdmittedThenDisconnected(lost) = end else {
        return Err(format!("coin first stream ended with {end:?}").into());
    };
    Ok((lost, wire))
}

// The base has no plain-coin storage fault hook. Inject its unknown result at the owner
// boundary, after production dispatch returns a committed result, before routing can send it.
struct LoseExchangeAck<'a, 'b, 'f, 's>(&'a ComposedFreshAdmission<'b, 'f, 's>);

impl FreshAdmissionAuthority for LoseExchangeAck<'_, '_, '_, '_> {
    fn session_commands(&self) -> Option<&SessionCommands> {
        self.0.session_commands()
    }

    fn test_durability_root(&self) -> Option<&crate::durability::DurabilityRoot> {
        self.0.test_durability_root()
    }

    async fn admit(
        &self,
        attempt: FreshAdmissionAttempt<'_>,
    ) -> Result<AdmittedSession, AdmissionRefusal> {
        self.0.admit(attempt).await
    }

    async fn observe(&self, actor: ExactActorRef) -> Option<WorldSpatialObservation> {
        self.0.observe(actor).await
    }

    async fn observe_visible_entities(&self, actor: ExactActorRef) -> Option<ChannelEntities> {
        self.0.observe_visible_entities(actor).await
    }

    async fn observe_character_inventory(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<InventoryItems> {
        self.0.observe_character_inventory(actor, session).await
    }

    async fn observe_world_map(
        &self,
        actor: ExactActorRef,
        view: &mut SessionMapView,
        items: &mut SessionItemView,
    ) -> Option<Result<Option<MapUpdate>, MapViewError>> {
        self.0.observe_world_map(actor, view, items).await
    }

    async fn use_item_completion(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        item: ItemKey,
    ) -> Option<UseOutcome> {
        let result = self.0.use_item_completion(actor, command, item).await;
        assert_eq!(
            result.map(|reply| reply.disposition),
            Some(UseDisposition::Committed)
        );
        None
    }
}

async fn record_loss(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    lost: AdmittedSession,
    ordinal: u64,
) -> TestResult<CommandRef> {
    let reference = CommandRef::new(
        lost.game_session_id,
        CommandId::new(ordinal).map_err(debug)?,
    );
    assert!(
        owner
            .states
            .command_ingress
            .pending_reconciliation(reference)
    );
    maintain_ready(owner.root).await?;
    assert_eq!(
        owner
            .lose_control_for_cause(lost, Duration::ZERO, None)
            .await,
        ControlLossResult::Recorded
    );
    let (state, attempts, _) = reconnect_rows(h, lost.game_session_id).await?;
    assert_eq!(
        (state, attempts),
        (1, 0),
        "production control loss starts a new reconnect epoch"
    );
    Ok(reference)
}

async fn reconnect_rows(h: &Harness, session: GameSessionId) -> TestResult<(i16, i64, Value)> {
    Ok(sqlx::query_as(
        "SELECT session_state,attempt_count::bigint,
        (SELECT coalesce(jsonb_agg(to_jsonb(r) ORDER BY transport_ref),'[]') FROM
         game_durability_transport_ref_reservations r WHERE r.game_session_id=s.game_session_id)
         FROM game_durability_reconnect_sessions s WHERE game_session_id=encode($1,'hex')::uuid",
    )
    .bind(session.as_bytes().as_slice())
    .fetch_one(&h.pool)
    .await?)
}

async fn refuse_resume(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    lost: AdmittedSession,
    nonce: u8,
    token: &str,
) -> TestResult {
    let before = durable(h).await?;
    let reconnect = reconnect_rows(h, lost.game_session_id).await?;
    let frame = encode_client_resume(&ClientResumeValue {
        game_session_id: lost.game_session_id,
        reconnect_material: token.as_bytes(),
        last_applied_server_sequence: lost.continuity.server_sequence,
        schema_revision: 1,
        client_build_id: "coin-e2e",
        supported_capabilities: lost.continuity.selected_capabilities.as_slice(),
    })
    .map_err(debug)?;
    let (mut server, _client) = tokio::io::duplex(1 << 20);
    let result = tokio::time::timeout(
        DEADLINE,
        admit_frame(&mut server, &frame, owner, &RecoveryIdentifiers(nonce)),
    )
    .await?;
    assert!(
        matches!(result, Err(ConnectionEnd::ResumeUnavailable)),
        "{result:?}"
    );
    assert_eq!(
        reconnect_rows(h, lost.game_session_id).await?,
        reconnect,
        "refused resume must preserve the attempt count and transport reservations"
    );
    let reserved: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM game_durability_transport_ref_reservations WHERE transport_ref=$1)",
    ).bind([nonce; 16].as_slice()).fetch_one(&h.pool).await?;
    assert!(!reserved, "refused transport was reserved");
    assert_eq!(
        durable(h).await?,
        before,
        "refused resume changed coin, receipt or audit rows"
    );
    Ok(())
}

async fn refuse_invalid(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    lost: AdmittedSession,
    reference: CommandRef,
) -> TestResult {
    let token = RecoverySource::token(72)?;
    let (claims, signature) = token.rsplit_once('.').ok_or("unsigned recovery material")?;
    let first = if signature.starts_with('A') { 'B' } else { 'A' };
    let invalid = format!("{claims}.{first}{}", &signature[1..]);
    refuse_resume(h, owner, lost, 72, &invalid).await?;
    assert!(
        owner
            .states
            .command_ingress
            .pending_reconciliation(reference)
    );
    Ok(())
}

async fn exchange_replay(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    refs: [NonZeroU32; 5],
) -> TestResult {
    let before = durable(h).await?;
    assert_eq!(before.counts, [100, 0, 0, 0, 0]);
    assert!(before.exchanges.is_empty());
    let reference = CommandRef::new(admitted.game_session_id, CommandId::new(1).map_err(debug)?);
    let fault = LoseExchangeAck(owner);
    let (wire, commits) = crate::durability::coin_exchange::audit_commit_probe::capture(
        owner.root,
        reference,
        wire_use(&fault, admitted, refs[0], Reply::Suppressed),
    )
    .await;
    let (lost, wire) = wire?;
    assert_eq!(commits.overflow, 0);
    assert_eq!(
        commits
            .commits
            .iter()
            .filter(|c| c.phase == "finalization")
            .map(|c| c.outcome)
            .collect::<Vec<_>>(),
        ["Committed"]
    );
    let reference = record_loss(h, owner, lost, 1).await?;
    let committed = durable(h).await?;
    assert_eq!(committed.counts, [0, 1, 0, 0, 0]);
    assert_eq!(committed.value(), before.value());
    // Plain exchange writes its immutable exchange receipt and no item audit event.
    assert_eq!(committed.audit, before.audit);
    assert_exchange(&committed.exchanges, 1, 1, 100, 1);
    refuse_invalid(h, owner, lost, reference).await?;
    let (resumed, chunks) = resume_committed(h, owner, lost, reference, &wire).await?;
    assert_eq!(counts(&inventory(&chunks)?, refs), [0, 1, 0, 0, 0]);
    assert_eq!(
        durable(h).await?,
        committed,
        "the exact replay changed durable effects"
    );
    wire_use(owner, resumed, refs[1], Reply::Committed).await?;
    let reversed = durable(h).await?;
    assert_eq!(reversed.counts, [100, 0, 0, 0, 0]);
    assert_eq!(reversed.value(), before.value());
    assert_eq!(reversed.audit, committed.audit);
    assert_eq!(reversed.exchanges.len(), 2);
    assert_eq!(reversed.exchanges[0], committed.exchanges[0]);
    assert_exchange(&reversed.exchanges[1..], 2, 2, 1, 100);
    Ok(())
}

async fn resume_committed(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    lost: AdmittedSession,
    reference: CommandRef,
    wire: &[u8],
) -> TestResult<(AdmittedSession, Vec<Vec<u8>>)> {
    let (_, _, before) = reconnect_rows(h, lost.game_session_id).await?;
    let (resumed, replay, chunks) =
        super::item_mutation_receipt::resume_replay_command_with_snapshot(
            owner,
            lost,
            reference,
            COMMAND_TYPE_USE_INTENT,
            wire,
            lost.continuity.server_sequence,
        )
        .await?;
    assert_eq!(
        replay,
        oteryn_protocol_oteryn::world_object::encode_use_result(UseDisposition::Committed)
            .map_err(debug)?
    );
    let (state, attempts, after) = reconnect_rows(h, resumed.game_session_id).await?;
    assert_eq!(
        (state, attempts),
        (2, 1),
        "only the signed successor prepared an attempt"
    );
    let before = before.as_array().ok_or("pre-resume reservations")?;
    let after = after.as_array().ok_or("post-resume reservations")?;
    assert_eq!(after.len(), before.len() + 1);
    assert!(before.iter().all(|row| after.contains(row)));
    Ok((resumed, chunks))
}

fn assert_exchange(rows: &[Value], ordinal: u64, exchange: u64, spent: u64, minted: u64) {
    assert_eq!(rows.len(), 1);
    let row = &rows[0];
    assert_eq!(row["command_id"], ordinal);
    assert_eq!(row["exchange"], exchange);
    assert_eq!(row["result"], 1);
    for (field, quantity) in [("inputs", spent), ("outputs", minted)] {
        assert_eq!(row[field].as_array().map(Vec::len), Some(1));
        assert_eq!(row[field][0]["count"], quantity);
    }
}

async fn converter_restart(
    h: &Harness,
    deps: &Dependencies,
    owner: ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    refs: [NonZeroU32; 5],
) -> TestResult {
    let before = durable(h).await?;
    assert_eq!(before.counts, [99, 2, 0, 0, 1]);
    assert!(before.toggles.is_empty());
    // A warm signed successor is the positive control for the same converter USE
    // and signed recovery path that will be fenced at the second commit.
    let (warm_loss, warm_wire) =
        crate::durability::coin_exchange::magic_toggle_fault::post_commit_unknown(wire_use(
            &owner,
            admitted,
            refs[4],
            Reply::Suppressed,
        ))
        .await?;
    let warm_ref = record_loss(h, &owner, warm_loss, 1).await?;
    let off = durable(h).await?;
    assert_eq!(off.counts, [99, 2, 0, 1, 0]);
    assert_eq!(off.value(), before.value());
    assert_eq!(off.audit, before.audit);
    assert_eq!(off.toggles.len(), 1);
    assert_eq!(off.exchanges, before.exchanges);
    refuse_invalid(h, &owner, warm_loss, warm_ref).await?;
    let (active, chunks) = resume_committed(h, &owner, warm_loss, warm_ref, &warm_wire).await?;
    assert_eq!(counts(&inventory(&chunks)?, refs), [99, 2, 0, 1, 0]);
    assert_eq!(
        durable(h).await?,
        off,
        "warm converter replay changed durable effects"
    );

    let (lost, _) = crate::durability::coin_exchange::magic_toggle_fault::post_commit_unknown(
        wire_use(&owner, active, refs[3], Reply::Suppressed),
    )
    .await?;
    let reference = record_loss(h, &owner, lost, 2).await?;
    let committed = durable(h).await?;
    assert_eq!(committed.counts, [99, 2, 0, 0, 1]);
    assert_eq!(committed.value(), before.value());
    // Magic toggles use the cause-9 journal and do not enqueue item audit events.
    assert_eq!(committed.audit, off.audit);
    assert_eq!(committed.exchanges, off.exchanges);
    assert_eq!(committed.toggles.len(), 2);
    assert_eq!(committed.toggles[0], off.toggles[0]);
    let transaction = crate::gameplay_transport::npc_trade_command::derived(
        b"oteryn:magic-converter-toggle:v1",
        lost.game_session_id,
        2,
    );
    let receipt = &committed.toggles[1];
    assert_eq!(
        receipt["transaction_id"],
        crate::gameplay_transport::canonical_uuid(&transaction)
    );
    assert_eq!(
        receipt["definition_before_production_key"],
        MAGIC_CONVERTER_INACTIVE
    );
    assert_eq!(
        receipt["definition_after_production_key"],
        MAGIC_CONVERTER_ACTIVE
    );
    assert_eq!(receipt["charges_before"], 500);
    assert_eq!(receipt["charges_after"], 500);
    let converter = committed
        .carried
        .iter()
        .find(|row| row["item"]["definition_production_key"] == MAGIC_CONVERTER_ACTIVE)
        .ok_or("enabled converter custody")?;
    assert_eq!(
        converter["item"]["item_instance_id"],
        receipt["item_instance_id"]
    );
    assert_eq!(converter["timed"]["charges"], 500);
    assert_eq!(converter["timed"]["state_revision"], 2);
    refuse_invalid(h, &owner, lost, reference).await?;

    let evidence = owner.evidence;
    let cells = owner.movement_cells.clone();
    let active_generation = owner.active_generation;
    let authority = owner.character;
    drop(owner);
    let reset = publish_restart_reset(h, &deps.room).await?;
    let (node, assignment) = replace_channel(h, deps).await?;
    let generation = assignment.ownership_generation;
    let mut restarted = deps.owner_from(&h.root, &node, authority);
    restarted.active_generation = active_generation;
    restarted.evidence = evidence;
    restarted.movement_cells = cells;
    let scope = RuntimeScopeRefV1::channel(lost.world_id, lost.channel_id);
    restarted.required_capabilities =
        crate::gameplay_transport::world_required_capabilities::BoundRequiredCapabilities::for_channel_boot(
            BUNDLE_REQUIRED, scope, generation, "policy-1", restarted.offered_capabilities(),
        ).map_err(debug)?;
    assert_eq!(
        durable(h).await?,
        committed,
        "scope replacement changed durable coin state"
    );
    assert_eq!(
        lost.item_fence
            .ok_or("predecessor fence")?
            .scope_ownership_generation
            .get(),
        1
    );
    assert!(
        deps.runtime
            .lock()
            .await
            .player_control_facts(
                lost.runtime_actor.ok_or("predecessor actor")?,
                lost.game_session_id,
            )
            .is_err()
    );
    assert!(
        !restarted
            .states
            .command_ingress
            .pending_reconciliation(reference)
    );
    // FND-04B s22. The old ordinal belongs to the fenced runtime. Its signed resume
    // fails closed and the new runtime publishes state through a separate fresh login.
    refuse_resume(h, &restarted, lost, 83, &RecoverySource::token(83)?).await?;
    restarted.reset_epoch =
        drain_retired_holder(h, &restarted, &reset, &deps.room, lost.game_session_id).await?;
    assert_eq!(restarted.reset_epoch, 1);
    let (state, _, _) = reconnect_rows(h, lost.game_session_id).await?;
    assert_eq!(state, 3, "the drain must terminalize the predecessor");
    assert_eq!(
        durable(h).await?,
        committed,
        "retired-holder drain changed coin state"
    );
    h.root.claim_native_admission_source_custody(&node).await?;
    publish_replacement_ready(h, &node, scope, generation).await?;
    {
        let mut runtime = deps.runtime.lock().await;
        let pin = runtime.content_pin();
        let start = pin.entry_start();
        let reset_pin = ChannelContentPin::from_activation(
            pin.world_id(),
            pin.activation_sequence() + 1,
            pin.server_artifact_digest(),
            pin.client_artifact_digest(),
            pin.frame_binding_digest(),
            pin.map_revision_digest(),
            (start.x, start.y, start.floor),
        );
        *runtime = replacement_runtime(&assignment, &node, reset_pin)?;
        use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt as _;
        active_generation
            .and_then(|active| active.native_gameplay())
            .ok_or("replacement native gameplay")?
            .install_companion_policies(&mut runtime)
            .map_err(debug)?;
    }
    let fresh = fresh_snapshot(&restarted, generation).await;
    assert_eq!(
        durable(h).await?,
        committed,
        "fresh admission changed durable coin state"
    );
    if fresh.is_err() {
        let claims: (i16, String, bool, bool) = sqlx::query_as(
            "SELECT s.session_state,s.scope_ownership_generation::text,
                    EXISTS (SELECT 1 FROM game_durability_admission_account_guards a
                            WHERE a.holder_game_session_id=s.game_session_id),
                    EXISTS (SELECT 1 FROM game_durability_admission_character_guards c
                            WHERE c.holder_game_session_id=s.game_session_id)
             FROM game_durability_reconnect_sessions s
             WHERE s.game_session_id=encode($1,'hex')::uuid",
        )
        .bind(lost.game_session_id.as_bytes().as_slice())
        .fetch_one(&h.pool)
        .await?;
        eprintln!(
            "post-grace login predecessor state={} scope_generation={} account_claim={} character_claim={}",
            claims.0, claims.1, claims.2, claims.3,
        );
    }
    let (fresh, chunks) = fresh?;
    assert_ne!(fresh.game_session_id, lost.game_session_id);
    assert_eq!(fresh.continuity.next_command_id, 1);
    assert_eq!(
        fresh
            .item_fence
            .ok_or("fresh item fence")?
            .scope_ownership_generation
            .get(),
        generation
    );
    assert_eq!(counts(&inventory(&chunks)?, refs), [99, 2, 0, 0, 1]);
    Ok(())
}

async fn replace_channel(
    h: &Harness,
    deps: &Dependencies,
) -> TestResult<(
    NodeIncarnationProof,
    crate::durability::runtime_scope_assignment::RuntimeScopeAssignment,
)> {
    let scope = RuntimeScopeRefV1::channel(deps.admitted.world_id, deps.admitted.channel_id);
    h.root
        .revoke_node_registration(h.node.fact())
        .await
        .map_err(debug)?;
    let node = crate::bestiary_postgres_harness::register(&h.root, 2).await?;
    assert_ne!(h.node.fact(), node.fact());
    sqlx::query(
        "INSERT INTO game_control_scope_grants VALUES
                 (session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,2)",
    )
    .bind(id(42).as_slice())
    .bind(id(43).as_slice())
    .execute(&h.pool)
    .await?;
    let predecessor = h
        .root
        .read_runtime_scope_predecessor(scope)
        .await
        .map_err(debug)?
        .ok_or("predecessor Channel assignment")?;
    let writer = RuntimeScopeAssignmentWriter::open(h.root.clone(), "sequencer-writer")
        .await
        .map_err(debug)?;
    let outcome = writer
        .submit(&AssignmentRequest {
            operation_key: OperationKey::from_bytes([93; 32]),
            actor: ControlActor::new("oteryn_test_admin").map_err(debug)?,
            command: AssignmentCommand::Replace {
                scope,
                predecessor,
                target: node.fact(),
            },
        })
        .await
        .map_err(debug)?;
    let AssignmentOutcome::Committed(receipt) = outcome else {
        return Err(format!("coin Channel replacement failed: {outcome:?}").into());
    };
    let assignment = receipt.assignment;
    let generation = assignment.ownership_generation;
    assert_eq!(generation, 2);
    let mut runtime = deps.runtime.lock().await;
    *runtime = replacement_runtime(&assignment, &node, runtime.content_pin().clone())?;
    drop(runtime);
    let generation_fence = ScopeOwnershipGeneration::new(generation).map_err(debug)?;
    let content = crate::world_runtime::ReferenceContentGeneration::from_content(deps.room.door())
        .map_err(debug)?;
    let fence = crate::world_runtime::ScopeContentGenerationFence::for_test(
        scope,
        generation_fence,
        content,
    );
    *deps.door.lock().await = crate::world_runtime::bind_native_entry_door(
        deps.room.door(),
        &fence,
        scope,
        generation_fence,
    )
    .map_err(debug)?;
    Ok((node, assignment))
}

fn replacement_runtime(
    assignment: &crate::durability::runtime_scope_assignment::RuntimeScopeAssignment,
    node: &NodeIncarnationProof,
    pin: ChannelContentPin,
) -> TestResult<ChannelRuntimeV1> {
    ChannelRuntimeV1::from_committed_assignment(
        pin.world_id(),
        assignment.scope.channel_id().ok_or("replacement Channel")?,
        node.fact().node_id(),
        node.fact().registration_revision(),
        assignment.ownership_generation,
        assignment.source_revision,
        &assignment.decision_identity,
        2,
        pin,
    )
    .map_err(debug)
}

async fn publish_replacement_ready(
    h: &Harness,
    node: &NodeIncarnationProof,
    scope: RuntimeScopeRefV1,
    generation: u64,
) -> TestResult {
    use crate::durability::admission_authority_guards::{
        AdmissionGuardStore, GuardPublicationDisposition,
    };
    use crate::foundation::admission_authority_publication::{
        AdmissionAuthorityGuardKeyV1, AdmissionAuthorityGuardStateV1,
        AdmissionAuthorityPublicationV1, AdmissionPublicationPreconditionV1,
    };
    let key = AdmissionAuthorityGuardKeyV1::Runtime(scope);
    let previous = AdmissionGuardStore::from_root(h.root.clone())
        .load(std::slice::from_ref(&key))
        .await?
        .pop()
        .flatten()
        .ok_or("fenced readiness")?;
    let now = sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
        .fetch_one(&h.pool)
        .await?;
    let mut publisher = super::fresh_fixture::fresh::Source::new(now)?;
    publisher.rows.retain(|row| row.key == key);
    let row = publisher.rows.first_mut().ok_or("replacement readiness")?;
    let AdmissionAuthorityGuardStateV1::Runtime {
        ownership_generation,
        ..
    } = &mut row.state
    else {
        return Err("wrong replacement readiness kind".into());
    };
    *ownership_generation = generation;
    row.precondition = AdmissionPublicationPreconditionV1::CompareAndSet {
        expected_publication_revision: previous.publication_revision,
    };
    row.publication_revision = previous.publication_revision + 1;
    row.source.source_revision = previous.source.source_revision + 1;
    row.source.decision_identity = "coin-restart-runtime-ready".into();
    let publication = AdmissionAuthorityPublicationV1::prepare(&publisher, now).map_err(debug)?;
    assert_eq!(
        h.root
            .publish_runtime_readiness(node, &publication)
            .await
            .map_err(debug)?,
        GuardPublicationDisposition::Applied
    );

    Ok(())
}

async fn fresh_snapshot(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    generation: u64,
) -> TestResult<(AdmittedSession, Vec<Vec<u8>>)> {
    let token = RecoverySource::fresh_token_for_generation(94, id(40), id(41), generation)?;
    let frame = encode_client_bootstrap(&ClientBootstrapValue {
        schema_revision: 1,
        character_id: CharacterId::decode(&id(41)).map_err(debug)?,
        admission_material: token.as_bytes(),
        client_build_id: "coin-e2e",
        supported_capabilities: SUPPORTED,
    })
    .map_err(debug)?;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async {
        let wire = read_frame(&mut server).await?;
        let admitted = admit_frame(&mut server, &wire, owner, &SecureIdentifiers)
            .await
            .map_err(debug)?;
        assert_eq!(admitted.first_entry, FirstEntryOutcome::Positioned);
        let end = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await;
        assert!(
            matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)),
            "{end:?}"
        );
        Ok::<_, Box<dyn std::error::Error>>(admitted)
    };
    let driving = async {
        write_frame(&mut client, &frame).await?;
        let chunks = snapshot(&mut client).await?;
        client.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(chunks)
    };
    tokio::time::timeout(DEADLINE, async {
        tokio::try_join!(Box::pin(serving), driving)
    })
    .await?
}
