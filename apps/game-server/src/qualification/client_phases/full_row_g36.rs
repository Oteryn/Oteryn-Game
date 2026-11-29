//! G36 drives the authored Soulpit obelisk and checks the durable Soul Core debit.
use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_protocol_oteryn::refusal_detail::{RefusalDetail, split_refusal_detail};
use oteryn_protocol_oteryn::world_object::{
    self, MapUseTarget, UseDisposition, UseIntent, UseTarget, WorldObjectTarget,
};

const OBELISK: (u16, u16, i8) = (32375, 31157, -8);
const ENTRY_SLOT: (u16, u16, i8) = (32375, 31158, -8);
const CORE: u32 = 47381;
const INSTANCE: &str = "01934f10-7c05-7020-805b-3b1122334420";
const ARENA_ENTRY: (u16, u16, i8) = (32373, 31151, -8);
const LOBBY_RETURN: (u16, u16, i8) = (32373, 31158, -8);
const OBELISK_KEY: &str = "oteryn:item.tibia.i47367";

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let result =
        verdict::indexed_timeout(Duration::from_secs(150), verdict::observe(journey(clients)))
            .await;
    let (status, detail) = match result {
        Ok(Ok(())) => (
            "PASS",
            "verified-refusals-instance-entry-and-persisted-core-debit".to_owned(),
        ),
        Ok(Err(error)) => ("FAIL", token(&error.to_string())),
        Err(_) => ("FAIL", "step=journey;observed=timeout".to_owned()),
    };
    evidence(&format!(
        "e2e_all scenario=G36.full status={status} seconds={:.3} evidence={detail}",
        started.elapsed().as_secs_f64()
    ));
}

fn token(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join("-")
}

/// The refusal the owner must answer for a core-less character.
fn expected_refusal(at_entry_slot: bool) -> UseDisposition {
    if at_entry_slot {
        UseDisposition::StaleState
    } else {
        UseDisposition::TooFar
    }
}

/// Bundle placement key of the obelisk's base entry: tile x, y, depth and item ordinal.
fn placement_key(x: u16, y: u16, floor: i8, ordinal: u8) -> Option<u64> {
    let depth = u8::try_from(-i16::from(floor)).ok()?;
    Some(u64::from(x) << 32 | u64::from(y) << 16 | u64::from(depth) << 8 | u64::from(ordinal))
}

fn obelisk_ordinal(bytes: &[u8]) -> TestResult<Option<u8>> {
    let mut found = None;
    oteryn_world_bundle::bundle::visit(bytes, |manifest, sector| {
        if sector.floor != OBELISK.2 {
            return Ok(());
        }
        for tile in sector.tiles {
            if tile.x != OBELISK.0 || tile.y != OBELISK.1 {
                continue;
            }
            for (ordinal, item) in tile.items.iter().filter(|item| item.depth == 0).enumerate() {
                if manifest.palette[item.palette as usize].key == OBELISK_KEY {
                    found = u8::try_from(ordinal).ok();
                }
            }
        }
        Ok(())
    })?;
    Ok(found)
}

fn position(client: &DevClientSession) -> TestResult<(u16, u16, i8)> {
    let at = tile(client.world_spatial().actor_position)?;
    Ok((at.x, at.y, at.floor))
}

fn core_count(client: &DevClientSession, definition: std::num::NonZeroU32) -> TestResult<u64> {
    let inventory = client.inventory().ok_or("step=inventory;observed=absent")?;
    Ok(inventory
        .entries
        .iter()
        .chain(inventory.main_backpack.iter())
        .chain(inventory.equipment.iter().map(|equipped| &equipped.item))
        .filter(|entry| entry.item_definition_ref == definition)
        .map(|entry| u64::from(entry.count.get()))
        .sum())
}

async fn obelisk_use(
    client: &mut DevClientSession,
    payload: &[u8],
    expected: UseDisposition,
) -> TestResult {
    let session = client.join_snapshot().game_session_id;
    let response = client.session_mut().world_context_use(payload).await?;
    let (body, detail) = split_refusal_detail(&response.payload)
        .map_err(|error| format!("step=use;observed=refusal-detail:{error:?}"))?;
    let disposition = world_object::decode_use_result(body).map_err(|error| {
        format!(
            "step=use;observed=decode:{error:?};status={:?}",
            response.status
        )
    })?;
    evidence(&format!(
        "row=G36.full operation=obelisk session={} command={} server_sequence={} status={:?} disposition={disposition:?} detail={detail:?}",
        uuid_text(session.as_bytes()),
        response.command_id,
        response.server_sequence,
        response.status
    ));
    let expected_detail = (expected == UseDisposition::TooFar).then_some(RefusalDetail::TooFarAway);
    if response.status != CommandStatus::Accepted
        || disposition != expected
        || detail != expected_detail
        || (expected == UseDisposition::Committed && response.command_id != 1)
    {
        return Err(format!(
            "step=use;observed=status:{:?},disposition:{disposition:?},detail:{detail:?};expected={expected:?},detail:{expected_detail:?};session={};command={};server_sequence={}",
            response.status, uuid_text(session.as_bytes()), response.command_id, response.server_sequence
        )
        .into());
    }
    Ok(())
}

async fn require_refusal(
    client: &mut DevClientSession,
    payload: &[u8],
    definition: std::num::NonZeroU32,
    at_slot: bool,
) -> TestResult {
    let before = position(client)?;
    let session = client.join_snapshot().game_session_id;
    let inventory = client
        .inventory()
        .ok_or("step=inventory;observed=absent")?
        .clone();
    if (before == ENTRY_SLOT) != at_slot || core_count(client, definition)? != 0 {
        return Err("step=refusal;observed=wrong-precondition".into());
    }
    obelisk_use(client, payload, expected_refusal(at_slot)).await?;
    if position(client)? != before
        || client.join_snapshot().game_session_id != session
        || client.inventory() != Some(&inventory)
    {
        return Err("step=refusal;observed=unexpected-state-change".into());
    }
    Ok(())
}

async fn stage_position(clients: &SeamClients<'_>) -> TestResult {
    wait_character_released(clients, 0).await?;
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let affected = sqlx::query(
        "UPDATE game_character_last_positions p
            SET tile_x=$3, tile_y=$4, tile_floor=$5, write_sequence=write_sequence+1
          WHERE p.character_id=encode($1,'hex')::uuid AND p.world_id=encode($2,'hex')::uuid
            AND NOT EXISTS (SELECT 1 FROM game_durability_reconnect_sessions s
                            WHERE s.character_id=p.character_id AND s.session_state<>3)",
    )
    .bind(clients.characters[0].as_slice())
    .bind(clients.world.as_slice())
    .bind(i32::from(ENTRY_SLOT.0))
    .bind(i32::from(ENTRY_SLOT.1))
    .bind(-i16::from(ENTRY_SLOT.2))
    .execute(&mut database)
    .await?
    .rows_affected();
    database.close().await?;
    if affected != 1 {
        return Err(
            format!("step=fixture-placement;observed=updated-{affected}-saved-positions").into(),
        );
    }
    evidence("row=G36.full FIXTURE_PLACEMENT input=entry-slot position=32375,31158,8");
    Ok(())
}

async fn report_entry_inputs(clients: &SeamClients<'_>, client: &DevClientSession) -> TestResult {
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let (level, ready): (Option<i64>, bool) = sqlx::query_as(
        "SELECT (SELECT level FROM game_character_progression_state
                   WHERE character_id=encode($1,'hex')::uuid),
                EXISTS (
                    SELECT 1 FROM game_runtime_scope_assignments a
                    JOIN game_runtime_scope_assignments c
                      ON c.world_id=a.world_id AND c.channel_id=encode($3,'hex')::uuid
                     AND c.state=1 AND c.holder_node_id=a.holder_node_id
                     AND c.holder_registration_revision=a.holder_registration_revision
                    JOIN game_durability_admission_runtime_guards g
                      ON g.scope_key=decode('02','hex') || uuid_send(a.world_id) || uuid_send(a.activity_instance_id)
                     AND g.ready AND g.ownership_generation=a.ownership_generation
                   WHERE a.world_id=encode($2,'hex')::uuid AND a.scope_kind=3 AND a.state=1
                     AND a.activity_instance_id=$4::text::uuid
                     AND NOT EXISTS (SELECT 1 FROM game_activity_handoff_groups h
                                      WHERE h.world_id=a.world_id AND h.instance_id=a.activity_instance_id)
                     AND NOT EXISTS (SELECT 1 FROM game_durability_reconnect_sessions s
                                      WHERE s.runtime_scope_world_id=a.world_id
                                        AND s.runtime_scope_instance_id=a.activity_instance_id))",
    )
    .bind(clients.characters[0].as_slice())
    .bind(clients.world.as_slice())
    .bind(clients.channel.as_slice())
    .bind(INSTANCE)
    .fetch_one(&mut database)
    .await?;
    database.close().await?;
    let session = client.join_snapshot().game_session_id;
    evidence(&format!(
        "row=G36.full entry_inputs session={} position=32375,31158,8 core=47381 core_count=1 level={level:?} ready_instance={ready}",
        uuid_text(session.as_bytes())
    ));
    if !ready {
        return Err("step=entry-pre-state;observed=assigned-instance-not-ready".into());
    }
    Ok(())
}

async fn provision_instance(clients: &SeamClients<'_>, client: &DevClientSession) -> TestResult {
    use crate::durability::runtime_scope_assignment::{
        AssignmentCommand, AssignmentOutcome, AssignmentRequest, ControlActor,
        NodeRegistrationFact, OperationKey, RuntimeScopeAssignmentWriter,
    };
    use crate::foundation::{NodeId, RuntimeScopeRefV1};

    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let (holder, revision): (Vec<u8>, String) = sqlx::query_as(
        "SELECT uuid_send(holder_node_id), holder_registration_revision::text
           FROM game_runtime_scope_assignments
          WHERE world_id=encode($1,'hex')::uuid AND channel_id=encode($2,'hex')::uuid AND state=1",
    )
    .bind(clients.world.as_slice())
    .bind(clients.channel.as_slice())
    .fetch_one(&mut database)
    .await?;
    sqlx::query(
        "INSERT INTO game_control_activity_scope_grants (control_role, world_id, instance_id, operation)
         VALUES ('nb_control', encode($1,'hex')::uuid, $2::text::uuid, 1)",
    )
    .bind(clients.world.as_slice())
    .bind(INSTANCE)
    .execute(&mut database)
    .await?;
    database.close().await?;

    evidence(&format!(
        "row=G36.full FIXTURE input=control-grant instance={INSTANCE} operation=1"
    ));

    let mut config = crate::node::config::OpsConfig::parse(&std::fs::read(required(
        "NODE_BOOT_G36_CONTROL_CONFIG",
    )?)?)?
    .database;
    config.password_file = required("NODE_BOOT_G36_CONTROL_PASSWORD_FILE")?.into();
    config.root_ca_file = required("NODE_BOOT_G36_CONTROL_CA_FILE")?.into();
    let root =
        crate::node::connect_root(&config, crate::node::secure_file::effective_uid()).await?;
    let scope = RuntimeScopeRefV1::instance(
        WorldId::decode(&clients.world)?,
        crate::node::uuid_bytes(INSTANCE).ok_or("G36 Instance fixture identity")?,
    )
    .map_err(|error| format!("G36 Instance fixture scope: {error:?}"))?;
    let holder = NodeRegistrationFact::new(NodeId::decode(&holder)?, revision.parse()?);
    let writer = RuntimeScopeAssignmentWriter::open(root, "node-boot-g36")
        .await
        .map_err(|error| format!("G36 Instance writer: {error:?}"))?;
    let receipt = writer
        .submit(&AssignmentRequest {
            operation_key: OperationKey::from_bytes(crate::node::operator_files::random_bytes()?),
            actor: ControlActor::new("nb_control")
                .map_err(|error| format!("G36 control actor: {error:?}"))?,
            command: AssignmentCommand::Assign {
                scope,
                target: holder,
            },
        })
        .await
        .map_err(|error| format!("G36 Instance assignment: {error:?}"))?;
    let AssignmentOutcome::Committed(receipt) = receipt else {
        return Err(format!("G36 Instance assignment refused: {receipt:?}").into());
    };
    if receipt.assignment.scope != scope
        || receipt.assignment.holder != Some(holder)
        || receipt.assignment.ownership_generation != 1
    {
        return Err("G36 Instance assignment receipt mismatch".into());
    }
    request_fixture_control(
        uuid_text(client.join_snapshot().game_session_id.as_bytes()),
        "--profile",
        "g36-instance".into(),
    )
    .await?;
    evidence(&format!(
        "row=G36.full FIXTURE input=ready-instance instance={INSTANCE} generation=1"
    ));
    Ok(())
}

async fn assert_durable_entry(
    clients: &SeamClients<'_>,
    source: &[u8; 16],
    core_instance: &str,
) -> TestResult {
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let rows: Vec<(String, i64, i16, i32, i32, i16)> = sqlx::query_as(
        "SELECT i.item_instance_id::text, i.quantity, i.lifecycle,
                p.tile_x, p.tile_y, p.tile_floor
           FROM game_item_craft_records r
           JOIN game_item_instances i ON i.item_instance_id=r.source_item_instance_id
           JOIN game_character_last_positions p
             ON p.character_id=r.character_id AND p.world_id=i.world_id
          WHERE r.character_id=encode($1,'hex')::uuid
            AND r.game_session_id=encode($2,'hex')::uuid AND r.command_id=1
            AND i.definition_production_key='oteryn:item.tibia.i47381'",
    )
    .bind(clients.characters[0].as_slice())
    .bind(source.as_slice())
    .fetch_all(&mut db)
    .await?;
    let expected = (
        core_instance.to_owned(),
        0,
        2,
        i32::from(LOBBY_RETURN.0),
        i32::from(LOBBY_RETURN.1),
        -i16::from(LOBBY_RETURN.2),
    );
    if rows.as_slice() != [expected] {
        return Err(format!("G36 persisted debit or position mismatch: {rows:?}").into());
    }
    Ok(())
}

// Compare durable identities and locations across the scope reset, where
// session-local item handles can legitimately be reissued.
async fn carried_inventory(clients: &SeamClients<'_>) -> TestResult<Vec<(String, String)>> {
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    Ok(sqlx::query_as(
        "WITH RECURSIVE edges AS (
             SELECT item_instance_id, parent_item_instance_id, placement_ordinal
               FROM game_item_container_entries WHERE character_id=encode($1,'hex')::uuid
             UNION ALL
             SELECT item_instance_id, parent_item_instance_id, placement_ordinal
               FROM game_item_nested_entries WHERE world_id=encode($2,'hex')::uuid
         ), roots AS (
             SELECT item_instance_id, 'backpack'::text AS location FROM game_item_container_slots
              WHERE character_id=encode($1,'hex')::uuid
             UNION ALL
             SELECT item_instance_id, 'equipment:' || slot::text FROM game_character_equipment_slots
              WHERE character_id=encode($1,'hex')::uuid
         ), carried(id, location, path) AS (
             SELECT item_instance_id, location, ARRAY[item_instance_id] FROM roots
             UNION ALL
             SELECT e.item_instance_id, e.parent_item_instance_id::text || ':' || e.placement_ordinal::text,
                    c.path || e.item_instance_id
               FROM edges e JOIN carried c ON c.id=e.parent_item_instance_id
              WHERE NOT e.item_instance_id=ANY(c.path)
         )
         SELECT c.id::text, jsonb_build_array(c.location, i)::text
           FROM carried c JOIN game_item_instances i ON i.item_instance_id=c.id
          ORDER BY c.id, c.location",
    )
    .bind(clients.characters[0].as_slice())
    .bind(clients.world.as_slice())
    .fetch_all(&mut db)
    .await?)
}

fn inventory_without_handles(
    mut inventory: oteryn_protocol_oteryn::item_view::CharacterInventory,
) -> oteryn_protocol_oteryn::item_view::CharacterInventory {
    for item in inventory
        .main_backpack
        .iter_mut()
        .chain(&mut inventory.entries)
        .chain(inventory.equipment.iter_mut().map(|slot| &mut slot.item))
    {
        item.handle = std::num::NonZeroU64::MIN;
    }
    inventory
}

fn assert_entry_item_publication(
    client: &mut DevClientSession,
    expected: &oteryn_protocol_oteryn::item_view::CharacterInventory,
) -> TestResult {
    use oteryn_dev_client::SessionEvent;
    let mut replacements = 0;
    for event in client.take_events() {
        match event {
            SessionEvent::Inventory(delta) => {
                replacements += 1;
                if replacements != 1 || inventory_without_handles(delta.value) != *expected {
                    return Err(
                        "G36 first inventory publication was incorrect or duplicated".into(),
                    );
                }
            }
            SessionEvent::OpenContainer(delta) if delta.value != Default::default() => {
                return Err("G36 entry unexpectedly opened a corpse".into());
            }
            SessionEvent::ContainerViews(delta) if !delta.value.views.is_empty() => {
                return Err("G36 entry unexpectedly opened a container".into());
            }
            _ => {}
        }
    }
    if replacements != 1 {
        return Err("G36 entry supplied no inventory replacement".into());
    }
    Ok(())
}

fn reject_late_inventory(client: &mut DevClientSession) -> TestResult {
    for event in client.take_events() {
        if matches!(
            event,
            oteryn_dev_client::SessionEvent::Inventory(_)
                | oteryn_dev_client::SessionEvent::OpenContainer(_)
                | oteryn_dev_client::SessionEvent::ContainerViews(_)
        ) {
            return Err(format!("G36 unexpected late item publication: {event:?}").into());
        }
    }
    Ok(())
}

async fn carried_core_instance(clients: &SeamClients<'_>) -> TestResult<String> {
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let rows: Vec<String> = sqlx::query_scalar(
        "SELECT i.item_instance_id::text
           FROM game_item_container_entries e JOIN game_item_instances i USING(item_instance_id)
          WHERE e.character_id=encode($1,'hex')::uuid AND i.world_id=encode($2,'hex')::uuid
            AND i.definition_production_key='oteryn:item.tibia.i47381' AND i.quantity=1 AND i.lifecycle=1",
    )
    .bind(clients.characters[0].as_slice())
    .bind(clients.world.as_slice())
    .fetch_all(&mut db)
    .await?;
    let [instance] = rows.as_slice() else {
        return Err(format!("G36 expected one carried Core instance: {rows:?}").into());
    };
    Ok(instance.clone())
}

async fn journey(clients: &SeamClients<'_>) -> TestResult {
    let capture_path = required("NODE_BOOT_G36_CAPTURE")?;
    let capture_run = required("NODE_BOOT_G36_RUN")?;
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let ordinal = obelisk_ordinal(&bytes)?.ok_or("step=bundle;needed=obelisk-i47367-on-map")?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let key = placement_key(OBELISK.0, OBELISK.1, OBELISK.2, ordinal).ok_or("step=bundle;key")?;
    let mut placement = world.base().digest().to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    let index = provisioning::item_index()?;
    let definition = provisioning::item_reference(&index, CORE)?;
    let intent = UseIntent {
        target: UseTarget::ItemByDefinition(definition),
        use_with: None,
        use_with_map_item: Some(MapUseTarget::Object(WorldObjectTarget {
            placement,
            expected_revision: 0,
        })),
        use_with_position: None,
    };
    let payload = world_object::encode_item_use_intent(&intent)
        .map_err(|error| format!("step=encode;observed={error:?}"))?;

    let dedicated = character_prep::dedicated_character(clients, "NODE_BOOT_G36_ACCOUNT").await?;
    let clients = dedicated.clients(clients);
    let mut client = connect_character(&clients, 0xe7, 0).await?;
    require_refusal(&mut client, &payload, definition, false).await?;
    harness_support::asserted_logout(&mut client, clients.url).await?;
    drop(client);

    stage_position(&clients).await?;
    let mut client = connect_character(&clients, 0xe7, 0).await?;
    require_refusal(&mut client, &payload, definition, true).await?;
    provision_instance(&clients, &client).await?;
    character_prep::grant_item(&client, CORE, 1).await?;
    evidence("row=G36.full FIXTURE input=soul-core item=47381 count=1");
    harness_support::asserted_logout(&mut client, clients.url).await?;
    drop(client);

    let capture = std::sync::Arc::new(std::sync::Mutex::new(
        oteryn_dev_client::QualificationCapture::default(),
    ));
    let mut client = connect_character_recording(&clients, 0xe7, 0, Some(capture.clone())).await?;
    let channel = client.join_snapshot().game_session_id;
    if position(&client)? != ENTRY_SLOT || core_count(&client, definition)? != 1 {
        return Err(format!(
            "step=entry-pre-state;position={:?};core_count={}",
            position(&client)?,
            core_count(&client, definition)?
        )
        .into());
    }
    report_entry_inputs(&clients, &client).await?;
    let core_instance = carried_core_instance(&clients).await?;
    let mut expected_inventory = carried_inventory(&clients).await?;
    let original_count = expected_inventory.len();
    expected_inventory.retain(|(id, _)| id != &core_instance);
    if expected_inventory.len() + 1 != original_count {
        return Err("G36 durable Core does not have exactly one carried location".into());
    }
    let handle = client
        .inventory()
        .ok_or("G36 inventory missing")?
        .entries
        .iter()
        .find(|item| item.item_definition_ref == definition && item.count.get() == 1)
        .ok_or("G36 sole Core has no displayed inventory handle")?
        .handle;
    let mut expected_panel = client.inventory().ok_or("G36 inventory missing")?.clone();
    expected_panel.entries.retain(|item| item.handle != handle);
    let expected_panel = inventory_without_handles(expected_panel);
    reject_late_inventory(&mut client)?;
    let payload = world_object::encode_item_use_intent(&UseIntent {
        target: UseTarget::Item(handle),
        ..intent
    })
    .map_err(|error| format!("step=encode-core-handle;observed={error:?}"))?;
    obelisk_use(&mut client, &payload, UseDisposition::Committed).await?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while client.join_snapshot().game_session_id == channel {
        if tokio::time::Instant::now() >= deadline {
            return Err("step=entry;observed=missing-instance-transition-or-core-debit".into());
        }
        client.service_liveness(Duration::from_millis(25)).await?;
    }
    if core_count(&client, definition)? != 0 {
        return Err("step=entry;observed=committed-transition-still-carries-core".into());
    }
    let instance = client.join_snapshot().game_session_id;
    let arrival = position(&client)?;
    let scope = client
        .session_mut()
        .activity_scope()
        .ok_or("step=entry;observed=missing-activity-scope")?;
    let expected_scope = oteryn_protocol_oteryn::activity_scope::ActivityScope::Instance {
        world: clients.world,
        instance: crate::node::uuid_bytes(INSTANCE).ok_or("G36 Instance fixture identity")?,
    };
    if scope.source_session != *channel.as_bytes()
        || scope.session != *instance.as_bytes()
        || scope.scope != expected_scope
        || arrival != ARENA_ENTRY
    {
        return Err("step=entry;observed=wrong-instance-or-arrival".into());
    }
    let handoff = scope.handoff;
    assert_entry_item_publication(&mut client, &expected_panel)?;
    // Retain the Core journey as diagnosis while the funded journey is incomplete.
    // A Core handoff creates no Soulseal entry and cannot publish a G36 capture.
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let debit_exists: bool = sqlx::query_scalar(
        "SELECT EXISTS (
            SELECT 1 FROM game_soulseal_entries
             WHERE character_id = encode($1,'hex')::uuid AND world_id = encode($2,'hex')::uuid
               AND game_session_id = encode($3,'hex')::uuid AND command_id = 1
               AND handoff_id = encode($4,'hex')::uuid
               AND balance_before - balance_after = cost
         )",
    )
    .bind(clients.characters[0].as_slice())
    .bind(clients.world.as_slice())
    .bind(channel.as_bytes().as_slice())
    .bind(handoff.as_slice())
    .fetch_one(&mut db)
    .await?;
    if !debit_exists {
        return Err("G36 requires command 6120 and a matching durable Soulseal debit; Core entry is diagnostic only".into());
    }
    let frames = std::mem::take(&mut *capture.lock().map_err(|_| "G36 capture lock poisoned")?);
    let encode = |bytes: &[u8]| {
        bytes
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    };
    let file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&capture_path)?;
    serde_json::to_writer(
        file,
        &serde_json::json!({
            "schema": "OTERYN_G36_ENTRY/v1",
            "run": capture_run,
            "character_id": encode(&clients.characters[0]),
            "session_id": encode(channel.as_bytes()),
            "destination_session_id": encode(instance.as_bytes()),
            "core_definition": definition.get(),
            "client_stream": encode(&frames.client),
            "server_stream": encode(&frames.server),
        }),
    )?;
    evidence(&format!(
        "row=G36.full capture={capture_path} session={}",
        uuid_text(channel.as_bytes())
    ));
    if carried_inventory(&clients).await? != expected_inventory {
        return Err("G36 unexpected durable inventory change at entry".into());
    }
    evidence("row=G36.full entry=instance position=32373,31151,8 core_count=0");
    harness_support::asserted_logout(&mut client, clients.url).await?;
    reject_late_inventory(&mut client)?;
    drop(client);

    let mut fresh = connect_character(&clients, 0xe7, 0).await?;
    let session = fresh.join_snapshot().game_session_id;
    if session == channel
        || session == instance
        || position(&fresh)? != LOBBY_RETURN
        || core_count(&fresh, definition)? != 0
    {
        return Err(format!(
            "step=relog;position={:?};core_count={}",
            position(&fresh)?,
            core_count(&fresh, definition)?
        )
        .into());
    }
    assert_durable_entry(&clients, channel.as_bytes(), &core_instance).await?;
    if carried_inventory(&clients).await? != expected_inventory {
        return Err("G36 unexpected durable inventory change after fresh admission".into());
    }
    evidence("row=G36.full relog=verified position=32373,31158,8 core_count=0");
    let fresh_inventory = fresh.inventory().ok_or("G36 relog inventory missing")?;
    if inventory_without_handles(fresh_inventory.clone()) != expected_panel {
        return Err("G36 collateral client inventory change after fresh admission".into());
    }
    reject_late_inventory(&mut fresh)?;
    harness_support::asserted_logout(&mut fresh, clients.url).await?;
    reject_late_inventory(&mut fresh)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refusal_depends_on_the_entry_slot() {
        assert_eq!(expected_refusal(true), UseDisposition::StaleState);
        assert_eq!(expected_refusal(false), UseDisposition::TooFar);
    }

    #[test]
    fn placement_key_packs_tile_depth_and_ordinal() {
        assert_eq!(
            placement_key(0x0102, 0x0304, -8, 5),
            Some(0x0102_0000_0000 | 0x0304_0000 | 0x0800 | 5)
        );
        assert_eq!(placement_key(1, 1, 3, 0), None);
        assert_eq!(token("a  b"), "a-b");
    }
}
