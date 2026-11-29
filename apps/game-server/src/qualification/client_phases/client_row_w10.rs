//! Live Hazard unlock, selection, refusal and durable reload evidence.
use super::*;
use oteryn_dev_client::client_runtime::boss_encounter as wire;
use sha2::{Digest, Sha256};
use std::io::Write;

fn capture(root: &Path, name: &str, bytes: &[u8]) -> TestResult {
    std::fs::File::create_new(root.join(name))
        .and_then(|mut file| file.write_all(bytes))
        .map_err(|error| format!("W10_CLIENT_CAPTURE_WRITE_ERROR file={name} error={error}"))?;
    Ok(())
}

async fn probe(
    client: &mut oteryn_dev_client::DevClientSession,
    root: &Path,
    name: &str,
    request: &[u8],
    status: CommandStatus,
    expected: &[u8],
) -> TestResult<u64> {
    let session = client.join_snapshot().game_session_id;
    let baseline = client.inventory().cloned();
    let start_sequence = client.last_server_sequence();
    let (reply, frame) = client
        .session_mut()
        .gated_command_with_frame(
            wire::CAPABILITY_BOSS_ENCOUNTER_V1,
            wire::hazard::COMMAND_TYPE_HAZARD,
            request,
        )
        .await?;
    if reply.status != CommandStatus::Accepted {
        evidence(&format!(
            "W10_REFUSAL probe={name} command_id={} server_sequence={} status={:?} payload={:?}",
            reply.command_id, reply.server_sequence, reply.status, reply.payload
        ));
    }
    if status == CommandStatus::Accepted {
        require_mechanic_acceptance(reply.status, name)?;
    }
    if client.join_snapshot().game_session_id != session
        || reply.status != status
        || reply.payload != expected
    {
        return Err(
            format!("Hazard {name} expected {status:?}/{expected:?}, got {reply:?}").into(),
        );
    }
    if client.inventory() != baseline.as_ref()
        || !client.session_mut().take_duplicate_outcomes().is_empty()
    {
        return Err(format!("W10 {name} changed inventory or received duplicate outcomes").into());
    }
    for event in client.take_events() {
        use oteryn_dev_client::SessionEvent;
        let collateral = match &event {
            SessionEvent::Inventory(delta) => Some(delta.server_sequence),
            SessionEvent::ContainerViews(delta) => Some(delta.server_sequence),
            SessionEvent::OpenContainer(delta) => Some(delta.server_sequence),
            _ => None,
        };
        if collateral.is_some_and(|sequence| sequence > start_sequence) {
            return Err(
                format!("W10 {name} received an unrelated item publication {event:?}").into(),
            );
        }
    }
    capture(root, &format!("w10-{name}-request.bin"), request)?;
    capture(root, &format!("w10-{name}-frame.bin"), &frame)?;
    let envelope = serde_json::to_vec(&serde_json::json!({
        "command_id": reply.command_id,
        "game_session_id": uuid_text(session.as_bytes()),
        "payload": reply.payload,
        "server_sequence": reply.server_sequence,
        "status": reply.status as u32,
    }))?;
    capture(root, &format!("w10-{name}.json"), &envelope)?;
    let digest = |bytes: &[u8]| {
        Sha256::digest(bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    };
    let binding = serde_json::json!({
        "envelope_sha256": digest(&envelope),
        "frame_sha256": digest(&frame),
        "request_sha256": digest(request),
    });
    evidence(&format!("w10_frame key={name} provenance={binding}"));
    Ok(reply.command_id)
}

pub(super) async fn assert_durable(
    clients: &SeamClients<'_>,
    expected: (i16, i16, i64),
) -> TestResult {
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let recorded: (i16, i16, i64) = sqlx::query_as(
        "SELECT unlocked, selected, (SELECT count(*) FROM game_character_hazard_receipts r
         WHERE r.character_id=h.character_id)
         FROM game_character_hazard h WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(clients.characters[W10_CHARACTER].as_slice())
    .fetch_one(&mut db)
    .await?;
    if recorded != expected {
        return Err(
            format!("W10 durable Hazard expected {expected:?}, observed {recorded:?}").into(),
        );
    }
    if expected.2 == 1 {
        let receipt: (i16, Vec<u8>, bool) = sqlx::query_as(
            "SELECT selected_requested, result,
                    COALESCE(committed_character_revision = original_character_revision + 1, false)
             FROM game_character_hazard_receipts WHERE character_id=encode($1,'hex')::uuid",
        )
        .bind(clients.characters[W10_CHARACTER].as_slice())
        .fetch_one(&mut db)
        .await?;
        if receipt != (2, vec![2, 2], true) {
            return Err(format!("W10 select did not commit its exact change: {receipt:?}").into());
        }
    }
    evidence(&format!("W10_DURABLE hazard={recorded:?}"));
    Ok(())
}

async fn journey(clients: &SeamClients<'_>) -> TestResult<String> {
    let root = std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("missing live capture directory")?;
    let root = Path::new(&root);
    let world = full_row_w10::primal_world(clients)?;
    evidence("FIXTURE W10.client profile=w10-primal level=500");
    let mut client = connect_character(clients, 0xd0, W10_CHARACTER).await?;
    let session = client.join_snapshot().game_session_id;
    request_fixture_control(
        uuid_text(session.as_bytes()),
        "--profile",
        "w10-primal".to_owned(),
    )
    .await?;
    harness_support::asserted_logout(&mut client, clients.url).await?;
    drop(client);
    full_row_w10::stage_primal_challenger(clients).await?;
    let mut client = connect_character(clients, 0xd1, W10_CHARACTER).await?;
    if client.join_snapshot().game_session_id == session
        || tile(client.world_spatial().actor_position)?
            != (TilePos {
                x: 33548,
                y: 32751,
                floor: -14,
            })
    {
        return Err(
            "Primal challenger did not freshly admit at the authored lobby approach".into(),
        );
    }
    full_row_w10::assert_primal_vitals(&client)?;
    full_row_w10::equip_primal_weapon(&mut client).await?;
    full_row_w10::enter_primal(&mut client, world).await?;
    let instance_session = client.join_snapshot().game_session_id;
    probe(
        &mut client,
        root,
        "initial",
        &[],
        CommandStatus::Accepted,
        &[1, 1],
    )
    .await?;
    assert_durable(clients, (1, 1, 0)).await?;
    let (_, defeated) = full_row_w10::defeat_primal(&mut client).await?;
    probe(
        &mut client,
        root,
        "query",
        &[],
        CommandStatus::Accepted,
        &[2, 1],
    )
    .await?;
    assert_durable(clients, (2, 1, 0)).await?;
    full_row_w10::assert_primal_unlock(clients, instance_session.as_bytes(), &defeated).await?;
    let select_id = probe(
        &mut client,
        root,
        "select",
        &[2],
        CommandStatus::Accepted,
        &[2, 2],
    )
    .await?;
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let exact_receipt: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM game_character_hazard_receipts WHERE character_id=encode($1,'hex')::uuid
         AND command_session_id=encode($2,'hex')::uuid AND command_id=$3::text::numeric)",
    )
    .bind(clients.characters[W10_CHARACTER].as_slice())
    .bind(instance_session.as_bytes().as_slice())
    .bind(select_id.to_string())
    .fetch_one(&mut db).await?;
    if !exact_receipt {
        return Err("W10 durable selection receipt belongs to another command or session".into());
    }
    assert_durable(clients, (2, 2, 1)).await?;
    probe(
        &mut client,
        root,
        "locked",
        &[3],
        CommandStatus::Rejected,
        wire::hazard::LEVEL_LOCKED,
    )
    .await?;
    probe(
        &mut client,
        root,
        "unchanged",
        &[],
        CommandStatus::Accepted,
        &[2, 2],
    )
    .await?;
    assert_durable(clients, (2, 2, 1)).await?;
    if client.join_snapshot().game_session_id != instance_session {
        return Err("Hazard probes crossed an Instance session boundary".into());
    }
    full_row_w10::wait_for_combat_release(&mut client).await?;
    harness_support::asserted_logout(&mut client, clients.url).await?;
    drop(client);
    let mut client = connect_character(clients, 0xd2, W10_CHARACTER).await?;
    if client.join_snapshot().game_session_id == instance_session {
        return Err("Hazard durability check reused the original game session".into());
    }
    assert_durable(clients, (2, 2, 1)).await?;
    full_row_w10::assert_primal_unlock(clients, instance_session.as_bytes(), &defeated).await?;
    probe(
        &mut client,
        root,
        "relog",
        &[],
        CommandStatus::Accepted,
        &[2, 2],
    )
    .await?;
    harness_support::asserted_logout(&mut client, clients.url).await?;
    capture(
        root,
        "w10-expected.txt",
        b"query_unlocked=2\nquery_selected=1\nselect_unlocked=2\nselect_selected=2\n",
    )?;
    Ok("hazard=2/1->2/2;level3=rejected;unchanged=2/2;relog=2/2".into())
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    match verdict::indexed_timeout(Duration::from_secs(180), verdict::observe(journey(clients)))
        .await
    {
        Ok(Ok(observed)) => evidence(&format!(
            "e2e_capture scenario=W10.client status=CAPTURED evidence={observed}"
        )),
        Ok(Err(error)) => evidence(&format!(
            "e2e_all scenario=W10.client status=FAIL evidence={error}"
        )),
        Err(_) => evidence("e2e_all scenario=W10.client status=FAIL evidence=timeout"),
    }
}
