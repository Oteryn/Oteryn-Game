//! P12c client replay capture: real CHARACTER_INFO QuerySelf replies (full and paged) and the
//! refused QueryVisible of another character. The consumer is `apply` in
//! `apps/client/src/features/0097-character-info/protocol.rs`.
use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_dev_client::client_runtime::character_info_panel as info;

pub(super) async fn connect_p12c(
    clients: &SeamClients<'_>,
    tag: u8,
    index: usize,
) -> TestResult<DevClientSession> {
    let extensions = [
        oteryn_protocol_oteryn::character_info::CAPABILITY_CHARACTER_INFO_REFUSAL_V1,
        oteryn_protocol_oteryn::vip::CAPABILITY_VIP_UNAVAILABLE_DETAIL_V1,
    ];
    // This disposable World does not stage the optional presence relay.
    // Base VIP keeps the persisted consent protocol available independently.
    let mut supported: Vec<_> = oteryn_dev_client::CLIENT_SUPPORTED_CAPABILITIES
        .iter()
        .copied()
        .filter(|capability| {
            *capability != oteryn_protocol_oteryn::vip_presence::CAPABILITY_VIP_PRESENCE_V1
        })
        .collect();
    supported.extend(extensions);
    let client = connect_character_with_capabilities(clients, tag, index, &supported).await?;
    for capability in extensions {
        if !client.selected_capabilities().contains(&capability) {
            return Err(format!("P12c admission did not select capability {capability}").into());
        }
    }
    Ok(client)
}

fn frame(
    reply: &oteryn_dev_client::client_runtime::server_mechanic::ServerMechanicResponse,
) -> serde_json::Value {
    serde_json::json!({
        "command_id": reply.command_id,
        "server_sequence": reply.server_sequence,
        "status": format!("{:?}", reply.status),
        "payload": reply.payload,
    })
}

pub(super) async fn send(
    client: &mut DevClientSession,
    operation: info::CharacterInfoOperation,
) -> TestResult<oteryn_dev_client::client_runtime::server_mechanic::ServerMechanicResponse> {
    let custody = full_row_p12c::StableCustody::begin(client);
    let reply = client
        .session_mut()
        .gated_command(
            info::CAPABILITY_CHARACTER_INFO_V1,
            info::COMMAND_TYPE_CHARACTER_INFO,
            &info::encode_operation(operation),
        )
        .await?;
    custody.verify(client, "character info query")?;
    Ok(reply)
}

/// The summary values, deaths and PvP kills of a QuerySelf reply.
fn summary(bytes: &[u8]) -> TestResult<String> {
    if bytes.first() != Some(&0) || bytes.len() < 71 {
        return Err(format!("malformed character-info reply len={}", bytes.len()).into());
    }
    let mut values = Vec::new();
    for at in 0..8 {
        values.push(i64::from_le_bytes(bytes[1 + at * 8..9 + at * 8].try_into()?).to_string());
    }
    Ok(format!(
        "values={}|deaths={}|kills={}",
        values.join(","),
        u16::from_le_bytes(bytes[65..67].try_into()?),
        u16::from_le_bytes(bytes[67..69].try_into()?)
    ))
}

async fn expected_summary(
    client: &DevClientSession,
    database_url: &str,
    character: [u8; 16],
) -> TestResult<String> {
    let mut db = sqlx::PgConnection::connect(database_url).await?;
    let (level, experience): (i64, i64) = sqlx::query_as(
        "SELECT level, total_experience FROM game_character_progression_state
         WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(character.as_slice())
    .fetch_one(&mut db)
    .await?;
    let inventory = client
        .inventory()
        .ok_or("P12c independent inventory absent")?;
    let carried = usize::from(inventory.main_backpack.is_some())
        + inventory.equipment.len()
        + inventory.entries.len();
    Ok(format!("values={level},{experience},0,0,{carried},0,0,0"))
}

async fn vip_command(
    client: &mut DevClientSession,
    operation: oteryn_protocol_oteryn::vip::Operation,
    number: u64,
    text: &str,
) -> TestResult<serde_json::Value> {
    use oteryn_dev_client::client_runtime::vip;
    let request = oteryn_protocol_oteryn::vip::Request {
        operation,
        number,
        text: text.into(),
        icon: 0,
        notify: false,
        groups: Vec::new(),
    };
    let command = vip::VipCommand::new(&request).ok_or("P12c invalid VIP request")?;
    let custody = full_row_p12c::StableCustody::begin(client);
    let reply = vip::send(client.session_mut(), &command).await?;
    custody.verify(client, "VIP consent")?;
    if reply.status != CommandStatus::Accepted || reply.result.code != 1 {
        return Err(format!(
            "P12c VIP {operation:?}: status={:?} code={} detail={:?}",
            reply.status, reply.result.code, reply.result.view
        )
        .into());
    }
    if operation == oteryn_protocol_oteryn::vip::Operation::Query {
        Ok(serde_json::from_str(&reply.result.view)?)
    } else {
        Ok(serde_json::Value::Null)
    }
}

pub(super) async fn authorize_foreign(
    viewer: &mut DevClientSession,
    target: &mut DevClientSession,
    url: &str,
    characters: [[u8; 16]; 2],
) -> TestResult {
    use oteryn_protocol_oteryn::vip::Operation;
    let mut db = sqlx::PgConnection::connect(url).await?;
    let (viewer_name, target_name): (String, String) = sqlx::query_as(
        "SELECT viewer.name, target.name FROM game_character_roots viewer
         CROSS JOIN game_character_roots target WHERE viewer.character_id=encode($1,'hex')::uuid
         AND target.character_id=encode($2,'hex')::uuid AND viewer.character_id <> target.character_id",
    )
    .bind(characters[0].as_slice())
    .bind(characters[1].as_slice())
    .fetch_one(&mut db)
    .await?;
    vip_command(viewer, Operation::Add, 0, &target_name).await?;
    let pending = vip_command(target, Operation::Query, 0, "").await?;
    let handle = pending["consents"]
        .as_array()
        .and_then(|entries| {
            entries.iter().find(|entry| {
                entry["name"].as_str() == Some(viewer_name.as_str())
                    && entry["accepted"].as_bool() == Some(false)
            })
        })
        .and_then(|entry| entry["handle"].as_u64())
        .ok_or("P12c target did not receive the viewer's pending VIP consent")?;
    vip_command(target, Operation::Accept, handle, "").await?;
    let accepted = vip_command(target, Operation::Query, 0, "").await?;
    if !accepted["consents"].as_array().is_some_and(|entries| {
        entries.iter().any(|entry| {
            entry["handle"].as_u64() == Some(handle)
                && entry["name"].as_str() == Some(viewer_name.as_str())
                && entry["accepted"].as_bool() == Some(true)
        })
    }) {
        return Err("P12c accepted VIP consent did not persist in the target's query".into());
    }
    evidence(&format!("P12C_VIP_CONSENT handle={handle} state=accepted"));
    Ok(())
}

fn confirm_summary(
    reply: &oteryn_dev_client::client_runtime::server_mechanic::ServerMechanicResponse,
    expected: &str,
    step: &str,
) -> TestResult {
    if reply.status != CommandStatus::Accepted {
        return Err(format!("P12c {step} refused: {reply:?}").into());
    }
    let observed = summary(&reply.payload)?;
    if observed != expected {
        return Err(format!("P12c {step}: expected {expected}, observed {observed}").into());
    }
    Ok(())
}

async fn place_encounter_spider(
    client: &mut DevClientSession,
    world: &BundleWorld,
) -> TestResult<oteryn_dev_client::EntityRef> {
    let clearing = TilePos {
        x: 32369,
        y: 32230,
        floor: -7,
    };
    if world
        .base()
        .tile(clearing.x, clearing.y, clearing.floor)
        .is_none_or(|cell| cell.protection_zone())
    {
        return Err("P12c placement clearing is unavailable".into());
    }
    let from = tile(client.world_spatial().actor_position)?;
    let path = route(world, from, |at| at == clearing)
        .ok_or("P12c placement clearing is unreachable")?;
    full_row_p12c::walk_first_attempt(client, world, &path).await?;

    let scope = full_row_p12c::StableCustody::begin(client);
    let session = uuid_text(client.join_snapshot().game_session_id.as_bytes());
    let answer = request_spawn(session, "oteryn:creature.poison_spider".into())
        .await
        .map_err(|reason| format!("P12c Poison Spider placement refused: {reason}"))?;
    let spider = parse_spawned_entity(&answer)?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    verdict::Harness::global().bounded_wait(deadline, "observe-placed-spider");
    loop {
        let creatures = client
            .world_entities()
            .ok_or("P12c placement creature view missing")?;
        if creatures.iter().any(|actor| {
            actor.kind == oteryn_dev_client::EntityKind::Creature
                && actor.entity != spider
                && tile(actor.position).is_ok_and(|at| at.floor == clearing.floor)
        }) {
            return Err("P12c placement clearing contains another creature".into());
        }
        if let Some(actor) = creatures.get(&spider) {
            let position = tile(actor.position)?;
            if actor.kind != oteryn_dev_client::EntityKind::Creature
                || position.floor != clearing.floor
                || position.x.abs_diff(clearing.x).max(position.y.abs_diff(clearing.y)) != 1
            {
                return Err(format!("P12c placed spider {spider:?} at {position:?}").into());
            }
            evidence(&format!(
                "P12C_FIXTURE kind=placement creature=Poison_Spider entity={spider:?} tile={position:?}"
            ));
            return Ok(spider);
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("P12c placement did not publish the exact spider".into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
        scope.verify(client, "spider placement")?;
    }
}

struct Encounter {
    client: DevClientSession,
    temple: TilePos,
    target_summary: String,
    spider: oteryn_dev_client::EntityRef,
}

async fn prepare_encounter(clients: &SeamClients<'_>) -> TestResult<Encounter> {
    let target = clients.characters[1];
    let mut peer = connect_p12c(clients, 0x30, 1).await?;
    let peer_values = expected_summary(&peer, clients.url, target).await?;
    if peer_values != "values=1,0,0,0,15,0,0,0" {
        return Err(format!("P12c foreign target fixture: observed {peer_values}").into());
    }
    full_row_p12c::logout(&mut peer).await?;
    evidence(&format!(
        "P12C_FIXTURE scope=foreign-character-info phase=target-admitted-and-logged-out {peer_values}"
    ));
    let target_summary = format!("{peer_values}|deaths=0|kills=0");

    let mut client = connect_p12c(clients, 0x31, 0).await?;
    let self_query =
        info::CharacterInfoOperation::QuerySelf(info::PageRequest::new(0, 50).ok_or("full page")?);
    let empty = format!(
        "{}|deaths=0|kills=0",
        expected_summary(&client, clients.url, clients.characters[0]).await?
    );
    confirm_summary(
        &send(&mut client, self_query).await?,
        &empty,
        "pre-death self",
    )?;

    let world = full_e2ef7::qualification_world(clients)?;
    let temple = full_row_p12c::expected_home_temple(clients, world, clients.characters[0]).await?;
    full_row_p12c::stow_combat_equipment(&mut client).await?;
    let spider = place_encounter_spider(&mut client, world).await?;
    Ok(Encounter {
        client,
        temple,
        target_summary,
        spider,
    })
}

async fn finish_journey(clients: &SeamClients<'_>, encounter: Encounter) -> TestResult<String> {
    let Encounter {
        mut client,
        temple,
        target_summary,
        spider,
    } = encounter;
    let target = clients.characters[1];
    let session_id = client.join_snapshot().game_session_id;
    let session = uuid_text(session_id.as_bytes());
    let self_query =
        info::CharacterInfoOperation::QuerySelf(info::PageRequest::new(0, 50).ok_or("full page")?);
    full_row_p12c::observe_temple_respawn(&mut client, temple, Some(spider)).await?;
    let death_at = full_row_p12c::death_timestamp(clients, clients.characters[0]).await?;
    full_row_p12c::verify_spider_death(&mut client, death_at, 1).await?;

    let self_values = expected_summary(&client, clients.url, clients.characters[0]).await?;
    let full = format!("{self_values}|deaths=1|kills=0");
    let paged = format!("{self_values}|deaths=0|kills=0");
    let query = send(&mut client, self_query).await?;
    confirm_summary(&query, &full, "full self after death")?;
    let page_query =
        info::CharacterInfoOperation::QuerySelf(info::PageRequest::new(1, 1).ok_or("offset page")?);
    let page = send(&mut client, page_query).await?;
    confirm_summary(&page, &paged, "offset one after death")?;

    let foreign = info::CharacterInfoOperation::QueryVisible {
        character: target,
        page: info::PageRequest::new(0, 1).ok_or("foreign page")?,
    };
    let refused = send(&mut client, foreign).await?;
    if refused.status != CommandStatus::Rejected
        || refused.payload != [info::CharacterInfoRefusal::AuthorizationDenied as u8]
    {
        return Err(format!("QueryVisible expected authorization denied, got {refused:?}").into());
    }
    let mut peer = connect_p12c(clients, 0x33, 1).await?;
    authorize_foreign(
        &mut client,
        &mut peer,
        clients.url,
        [clients.characters[0], target],
    )
    .await?;
    let visible = send(&mut client, foreign).await?;
    confirm_summary(
        &visible,
        &target_summary,
        "same foreign query after consent",
    )?;
    full_row_p12c::logout(&mut peer).await?;

    full_row_p12c::logout(&mut client).await?;
    let mut fresh = connect_p12c(clients, 0x32, 0).await?;
    let fresh_id = fresh.join_snapshot().game_session_id;
    if fresh_id == session_id {
        return Err("P12c replay reused the original session".into());
    }
    let durable = send(&mut fresh, self_query).await?;
    confirm_summary(&durable, &full, "fresh-session history")?;
    full_row_p12c::verify_spider_death(&mut fresh, death_at, 1).await?;
    full_row_p12c::logout(&mut fresh).await?;

    let target: String = target.iter().map(|byte| format!("{byte:02x}")).collect();
    let expected = format!(
        "query={}\npaged={}\nvisible_target={target}\nrefused_status={:?}\nvisible={}\n",
        summary(&query.payload)?,
        summary(&page.payload)?,
        refused.status,
        summary(&visible.payload)?,
    );
    let frames = [
        frame(&query),
        frame(&page),
        frame(&refused),
        frame(&visible),
        frame(&durable),
    ];
    let root = std::env::var_os("E2E_ALL_CAPTURE_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(format!("p12c-live-{session}"));
    std::fs::create_dir(&root)?;
    let capture = serde_json::json!({
        "session": session,
        "relog_session": uuid_text(fresh_id.as_bytes()),
        "frames": frames,
        "expected": expected,
    });
    let file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(root.join("p12c-capture.json"))?;
    serde_json::to_writer(file, &capture)?;
    evidence(&format!(
        "P12C_CLIENT_CAPTURE session={session} last_command={} last_sequence={}",
        visible.command_id, visible.server_sequence
    ));

    const REPLAY: &str = concat!(
        "play::feature_0097_character_info::protocol::e2e_p12c::",
        "e2e_p12c_replays_paged_summary_and_refused_visible_query",
    );
    let binary = std::env::var_os("E2E_P12C_REPLAY_BIN");
    let output = tokio::task::spawn_blocking(move || {
        let mut command = if let Some(binary) = binary {
            let mut command = std::process::Command::new(binary);
            command.arg(REPLAY);
            command
        } else {
            let mut cargo = std::process::Command::new("cargo");
            cargo
                .current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))
                .args([
                    "test",
                    "--locked",
                    "-p",
                    "oteryn-client",
                    "--lib",
                    REPLAY,
                    "--",
                ]);
            cargo
        };
        command
            .args(["--ignored", "--exact", "--nocapture"])
            .env("E2E_ALL_CAPTURE_DIR", root)
            .env("E2E_P12C_CAPTURE_SESSION", session)
            .output()
    })
    .await??;
    let stdout = String::from_utf8(output.stdout)?;
    let result = stdout
        .lines()
        .find(|line| line.starts_with("test result: ok. 1 passed; 0 failed; 0 ignored;"));
    if !output.status.success()
        || !stdout
            .lines()
            .any(|line| line == format!("test {REPLAY} ... ok"))
    {
        return Err(format!(
            "P12c client replay failed: {stdout} {}",
            String::from_utf8_lossy(&output.stderr)
        )
        .into());
    }
    evidence(&format!(
        "P12C_CLIENT_REPLAY {}",
        result.ok_or("P12c replay result absent")?
    ));

    Ok(expected.replace('\n', ";"))
}

async fn journey(clients: &SeamClients<'_>) -> TestResult<String> {
    const PHASE_BUDGET: Duration = Duration::from_secs(420);
    let encounter = verdict::indexed_timeout(PHASE_BUDGET, prepare_encounter(clients))
        .await
        .map_err(|_| "P12c encounter preparation timed out")??;
    verdict::indexed_timeout(PHASE_BUDGET, finish_journey(clients, encounter))
        .await
        .map_err(|_| "P12c encounter verification and replay timed out")?
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    match verdict::observe(journey(clients)).await {
        Ok(expected) => evidence(&format!(
            "e2e_all scenario=P12c.client status=PASS evidence={expected}"
        )),
        Err(error) => evidence(&format!(
            "e2e_all scenario=P12c.client status=FAIL evidence={error}"
        )),
    }
}
