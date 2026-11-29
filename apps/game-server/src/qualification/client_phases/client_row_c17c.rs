//! C17c replays the original admission and cast frames through the client Session.
use super::*;
use oteryn_dev_client::native_session::{self, Session, SessionStream};
use oteryn_dev_client::{ChatDisposition, client_ui::chat};
use oteryn_protocol_oteryn::appearance::{self, Look};
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;

// Tibia Fandom Creature Illusion, revision 2026-05-06T18:45:41Z.
const MANA_COST: u32 = 100;
const WORDS: &str = "utevo res ina \"rat\"";

const RAT: Look = Look::Outfit {
    look_type: 21,
    colours: [0; 4],
    addons: 0,
};

#[derive(Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct CastEvidence {
    session: [u8; 16],
    admission_sequence: u64,
    capabilities: Vec<u32>,
    baseline_look_type: u32,
    command_id: u64,
    result_sequence: u64,
    mapping_sequence: u64,
    last_sequence: u64,
    mana_before: u32,
    mana: u32,
    soul: u32,
}

fn capture_file(root: &std::path::Path, name: &str, bytes: &[u8]) -> TestResult {
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o400)
        .open(root.join(name))?;
    std::io::Write::write_all(&mut file, bytes)?;
    Ok(())
}

#[test]
#[ignore = "requires a fresh C17c client qualification capture"]
fn creature_illusion_client_replay() -> TestResult {
    let root = PathBuf::from(required("E2E_ALL_CAPTURE_DIR")?);
    let frames = std::fs::read(root.join("c17c-server.wire"))?;
    let commands = std::fs::read(root.join("c17c-commands.wire"))?;
    let (character, live): ([u8; 16], CastEvidence) =
        serde_json::from_slice(&std::fs::read(root.join("c17c-observed.json"))?)?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    runtime.block_on(replay_capture(
        &frames,
        &commands,
        crate::foundation::CharacterId::decode(&character)?,
        &live,
    ))
}

async fn replay_capture(
    frames: &[u8],
    commands: &[u8],
    character: crate::foundation::CharacterId,
    live: &CastEvidence,
) -> TestResult {
    let replayed = harness_support::replay_production_path(
        frames,
        commands,
        native_session::Admission {
            appearance_items: None,
            schema_revision: 1,
            character_id: character,
            admission_material: b"offline-replay",
            client_build_id: "oteryn-dev-client/world-qualification",
            supported_capabilities: oteryn_dev_client::CLIENT_SUPPORTED_CAPABILITIES,
            deadline: Duration::from_secs(5),
        },
        async |client| {
            let replayed = cast_rat(client, live.baseline_look_type).await?;
            let logout = client.logout().await?;
            client.drain_through_logout(logout).await?;
            Ok(replayed)
        },
    )
    .await?;
    if &replayed != live {
        return Err(
            format!("C17c replay evidence mismatch: live={live:?} replay={replayed:?}").into(),
        );
    }
    evidence(&format!(
        "C17C_REPLAY status=PASS session={} result_sequence={} mapping_sequence={} final_sequence={}",
        uuid_text(&live.session),
        live.result_sequence,
        live.mapping_sequence,
        live.last_sequence
    ));
    Ok(())
}

async fn prepared_stats<S: SessionStream>(client: &mut Session<S>) -> TestResult {
    use oteryn_protocol_oteryn::cyclopedia_character as wire;
    let request = [wire::CharacterTab::GeneralStats as u8, 0, 0, 1];
    let result = client
        .gated_command(wire::CAPABILITY_CYCLOPEDIA_CHARACTER_V1, 388, &request)
        .await?;
    if result.status != CommandStatus::Accepted {
        return Err(format!("C17c GeneralStats refused: {result:?}").into());
    }
    let vocation = general_stats::validate(
        &result.payload,
        client
            .selected_capabilities()
            .contains(&wire::CAPABILITY_CYCLOPEDIA_CHARACTER_VOCATION_V1),
    )?;
    let level = u32::from_le_bytes(
        result
            .payload
            .get(9..13)
            .ok_or("C17c GeneralStats omitted level")?
            .try_into()?,
    );
    if level != 23 || vocation != wire::vocation_id("sorcerer") {
        return Err(
            format!("C17c seeded stats differ: level={level} vocation={vocation:?}").into(),
        );
    }
    evidence(&format!("C17C_PREP level={level} vocation={vocation:?}"));
    Ok(())
}

async fn journey(clients: &SeamClients<'_>) -> TestResult<String> {
    character_prep::declare_seeded(
        "C17c.client",
        "sorcerer-level-23",
        "ordinary leveling exceeds the client capture budget",
    );
    let dedicated =
        character_prep::dedicated_character(clients, "NODE_BOOT_C17C_CLIENT_ACCOUNT").await?;
    let scope = dedicated.clients(clients);
    let mut client = connect_character(&scope, 0x31, 0).await?;
    let seed_session = client.join_snapshot().game_session_id;
    request_fixture_control(
        uuid_text(seed_session.as_bytes()),
        "--profile",
        "f5-c17c".into(),
    )
    .await?;
    evidence(&format!(
        "FIXTURE row=C17c.client profile=f5-c17c level=23 vocation=sorcerer session={}",
        uuid_text(seed_session.as_bytes())
    ));
    harness_support::asserted_logout(&mut client, scope.url).await?;
    drop(client);

    let baseline_look_type = starter_look(&scope).await?;
    let custody = committed_inventory(&scope).await?;
    let carried = carried_weight(&custody)?;

    let (cast, frames, commands) = native_session::capture_gameplay_exchange(async {
        let mut client = connect_character(&scope, 0x31, 0).await?;
        if client.join_snapshot().game_session_id == seed_session {
            return Err("C17c seeded admission reused its original session".into());
        }
        let cast = cast_rat(client.session_mut(), baseline_look_type).await?;
        harness_support::asserted_logout(&mut client, scope.url).await?;
        Ok::<_, Box<dyn std::error::Error>>(cast)
    })
    .await;
    let cast = cast?;
    let frames = frames.ok_or("C17c transcript exceeded the capture bound")?;
    let commands = commands.ok_or("C17c commands exceeded the capture bound")?;
    audit_cast_frames(&frames, &cast, carried).await?;
    assert_committed_cast(&scope, &cast).await?;
    let mut fresh = connect_character(&scope, 0x31, 0).await?;
    if fresh.join_snapshot().game_session_id.as_bytes() == &cast.session {
        return Err("C17c cast admission reused its original session".into());
    }
    let fresh_own = *fresh
        .world_entities()
        .ok_or("C17c fresh entities absent")?
        .own_identity();
    let fresh_look = fresh
        .session_mut()
        .visible_appearances()
        .into_iter()
        .find(|entry| entry.entity.entity.identity == fresh_own)
        .and_then(|entry| entry.look);
    if fresh_look.as_ref() != Some(&RAT) {
        return Err(
            format!("C17c fresh admission outfit after committed cast: {fresh_look:?}").into(),
        );
    }
    if !fresh
        .actor_vitals()
        .is_some_and(|after| after.mana == cast.mana && after.soul == cast.soul)
    {
        return Err(format!(
            "C17c fresh admission did not retain mana/soul: {:?}",
            fresh.actor_vitals()
        )
        .into());
    }
    check_starter(fresh.session_mut())?;
    if committed_inventory(&scope).await? != custody {
        return Err("C17c cast changed durable inventory custody".into());
    }
    harness_support::asserted_logout(&mut fresh, scope.url).await?;
    drop(fresh);
    let root = PathBuf::from(required("E2E_ALL_CAPTURE_DIR")?);
    capture_file(&root, "c17c-server.wire", &frames)?;
    capture_file(&root, "c17c-commands.wire", &commands)?;
    capture_file(
        &root,
        "c17c-observed.json",
        &serde_json::to_vec(&(scope.characters[0], &cast))?,
    )?;
    use sha2::{Digest, Sha256};
    let observed = std::fs::read(root.join("c17c-observed.json"))?;
    let digest = |bytes: &[u8]| {
        Sha256::digest(bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    };
    evidence(&format!(
        "C17C_CAPTURE server={} commands={} observed={}",
        digest(&frames),
        digest(&commands),
        digest(&observed),
    ));
    Ok(format!(
        "look=21_0_0_0_0_0 sequence={}",
        cast.result_sequence
    ))
}

async fn cast_rat<S: SessionStream>(
    client: &mut Session<S>,
    baseline_look_type: u32,
) -> TestResult<CastEvidence> {
    let admission_sequence = client.last_server_sequence();
    prepared_stats(client).await?;
    let own = *client
        .world_entities()
        .ok_or("C17c entities absent")?
        .own_identity();
    let snapshot = client
        .gated_snapshot(appearance::STATE_DOMAIN_APPEARANCE)
        .ok_or("C17c appearance snapshot absent")?
        .clone();
    let decoded = appearance::Snapshot::decode(&snapshot.payload)
        .map_err(|error| format!("appearance snapshot: {error:?}"))?;
    let baseline = decoded
        .bindings
        .iter()
        .find(|binding| binding.entity.identity == own)
        .ok_or("C17c own appearance binding absent")?
        .clone();
    let exact_look = Look::Outfit {
        look_type: baseline_look_type,
        colours: [0; 4],
        addons: 0,
    };
    let visible_baseline = client
        .visible_appearances()
        .into_iter()
        .find(|entry| entry.entity.entity == baseline.entity)
        .and_then(|entry| entry.look);
    if baseline.look != exact_look || visible_baseline.as_ref() != Some(&exact_look) {
        return Err(format!(
            "C17c incorrect Citizen baseline: binding={baseline:?} visible={visible_baseline:?}"
        )
        .into());
    }
    check_starter(client)?;
    let before = *client.actor_vitals().ok_or("C17c pre-cast vitals absent")?;
    // Global Formulae: 150 HP and Sorcerer level scaling; the fresh character starts full.
    if (
        before.health,
        before.max_health,
        before.mana,
        before.max_mana,
    ) != (260, 260, 540, 540)
    {
        return Err(format!("C17c incorrect level-23 starting vitals: {before:?}").into());
    }
    let expected_mana = before
        .mana
        .checked_sub(MANA_COST)
        .ok_or("C17c seeded mana below cost")?;
    let mut panel = chat::ChatPanel {
        selected: true,
        text: WORDS.into(),
        ..Default::default()
    };
    panel.console.temporary_on();
    let intent = chat::request(&mut panel, chat::Mode::Say, "")
        .ok_or("C17c shipped chat composer refused the spell speech")?;
    let cast = client.chat(&intent).await?;
    chat::apply_result(&mut panel, &cast);
    if cast.status != CommandStatus::Accepted
        || cast.disposition != ChatDisposition::Ok
        || cast.wait_seconds != 0
        || panel.pending
        || panel.feedback.is_some()
    {
        return Err(format!(
            "illusion cast refused command={} server_sequence={} status={:?} disposition={:?}",
            cast.command_id, cast.result_server_sequence, cast.status, cast.disposition
        )
        .into());
    }
    let mut expected = before;
    expected.mana = expected_mana;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let mapping_sequence = loop {
        let seen = client
            .visible_appearances()
            .into_iter()
            .find(|entry| entry.entity.entity.identity == own)
            .and_then(|entry| entry.look);
        if let Some(look) = seen
            && look != baseline.look
        {
            if look != RAT {
                return Err(format!("C17c cast applied unexpected outfit: {look:?}").into());
            }
            if client
                .actor_vitals()
                .is_some_and(|after| *after == expected)
            {
                let delta = client
                    .raw_appearance_deltas()
                    .front()
                    .ok_or("C17c first live Mappings delta absent")?;
                let mapping = appearance::Mappings::decode(&delta.payload)
                    .map_err(|error| format!("C17c malformed first mapping: {error:?}"))?;
                if delta.server_sequence <= cast.result_server_sequence
                    || delta.base_revision != snapshot.revision
                    || delta.delta_type != appearance::DELTA_TYPE_APPEARANCE_MAPPINGS
                    || !mapping.forgets.is_empty()
                    || !matches!(mapping.upserts.as_slice(), [binding]
                        if binding.entity == baseline.entity
                            && binding.appearance_ref == baseline.appearance_ref
                            && binding.look == RAT)
                {
                    return Err(
                        format!("C17c incorrect first appearance mapping: {mapping:?}").into(),
                    );
                }
                break delta.server_sequence;
            }
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(
                "C17c own visible look or exact mana debit did not arrive after the cast".into(),
            );
        }
        client
            .service_liveness_frame(Duration::from_millis(50))
            .await?;
    };
    Ok(CastEvidence {
        session: *client.join_snapshot().game_session_id.as_bytes(),
        admission_sequence,
        capabilities: client.selected_capabilities().to_vec(),
        baseline_look_type,
        command_id: cast.command_id,
        result_sequence: cast.result_server_sequence,
        mapping_sequence,
        last_sequence: client.last_server_sequence(),
        mana_before: before.mana,
        mana: expected_mana,
        soul: before.soul,
    })
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    match verdict::indexed_timeout(Duration::from_secs(90), verdict::observe(journey(clients)))
        .await
    {
        Ok(Ok(observed)) => evidence(&format!(
            "C17C_LIVE status=PASS seconds={:.3} evidence={}",
            started.elapsed().as_secs_f64(),
            observed.replace(' ', "_")
        )),
        Ok(Err(error)) => evidence(&format!(
            "e2e_all scenario=C17c.client status=FAIL evidence={}",
            error.to_string().replace(' ', "_")
        )),
        Err(_) => evidence("e2e_all scenario=C17c.client status=FAIL evidence=timeout"),
    }
}

async fn starter_look(scope: &SeamClients<'_>) -> TestResult<u32> {
    use sqlx::Connection;
    let mut db = sqlx::PgConnection::connect(scope.url).await?;
    let sex: i16 = sqlx::query_scalar(
        "SELECT r.sex FROM game_character_roots r
         LEFT JOIN game_character_appearance a USING(character_id)
         WHERE r.character_id=encode($1,'hex')::uuid AND a.character_id IS NULL",
    )
    .bind(scope.characters[0].as_slice())
    .fetch_one(&mut db)
    .await?;
    // Citizen is the starter appearance. Tibia uses separate female and male sprites.
    match sex {
        1 => Ok(136),
        2 => Ok(128),
        _ => Err(format!("C17c unexpected starter sex: {sex}").into()),
    }
}

fn check_starter<S: SessionStream>(client: &Session<S>) -> TestResult {
    let index = provisioning::item_index()?;
    let expected = starter_inventory::newhaven_loadout("sorcerer", |id| {
        provisioning::item_reference(&index, id)
    })?;
    starter_inventory::check_starter(
        client.inventory().ok_or("C17c starter inventory absent")?,
        &expected,
    )
}

type Custody = Vec<(String, String, i64, serde_json::Value)>;

async fn committed_inventory(scope: &SeamClients<'_>) -> TestResult<Custody> {
    use sqlx::Connection;
    let mut db = sqlx::PgConnection::connect(scope.url).await?;
    let records: Vec<(String, String, i64, serde_json::Value, bool)> = sqlx::query_as(
        "WITH RECURSIVE roots(item_instance_id, location) AS (
           SELECT item_instance_id,to_jsonb(b) FROM game_item_container_slots b
           WHERE character_id=encode($1,'hex')::uuid
           UNION ALL
           SELECT item_instance_id,to_jsonb(e) FROM game_character_equipment_slots e
           WHERE character_id=encode($1,'hex')::uuid
         ), items(item_instance_id, location) AS (
           SELECT item_instance_id,location FROM roots
           UNION ALL
           SELECT child.item_instance_id,child.location FROM items
           JOIN (
             SELECT item_instance_id,parent_item_instance_id,to_jsonb(e) AS location
             FROM game_item_container_entries e
             UNION ALL
             SELECT item_instance_id,parent_item_instance_id,to_jsonb(e)
             FROM game_item_nested_entries e
           ) child ON child.parent_item_instance_id=items.item_instance_id
         ) CYCLE item_instance_id SET cycle USING path
         SELECT i.item_instance_id::text,i.definition_production_key,i.quantity,
                jsonb_build_array(items.location,to_jsonb(i)),items.cycle FROM items
         JOIN game_item_instances i USING(item_instance_id)
         ORDER BY i.item_instance_id",
    )
    .bind(scope.characters[0].as_slice())
    .fetch_all(&mut db)
    .await?;
    records
        .into_iter()
        .map(|(id, key, quantity, state, cycle)| {
            if cycle {
                return Err(format!("C17c inventory containment cycle at {id}").into());
            }
            Ok((id, key, quantity, state))
        })
        .collect()
}

fn carried_weight(custody: &Custody) -> TestResult<u64> {
    // Global item weights in centi-ounces. Crystal 201189f8 supplies the legacy
    // Newhaven items absent from the Global catalogue.
    const WEIGHTS: [(u32, u64); 15] = [
        (266, 270),
        (268, 270),
        (2854, 1800),
        (3003, 1800),
        (3031, 10),
        (3355, 2200),
        (3457, 3500),
        (3552, 900),
        (3559, 1800),
        (3561, 2400),
        (3578, 520),
        (21348, 1500),
        (21351, 210),
        (21400, 1400),
        (34017, 500),
    ];
    custody
        .iter()
        .try_fold(0_u64, |sum, (_, key, quantity, _)| {
            let id = key
                .strip_prefix("oteryn:item.tibia.i")
                .ok_or("C17c unexpected starter definition")?
                .parse::<u32>()?;
            let weight = WEIGHTS
                .iter()
                .find_map(|(item, weight)| (*item == id).then_some(*weight))
                .ok_or_else(|| format!("C17c unexpected carried item {key}"))?;
            Ok(sum + u64::try_from(*quantity)? * weight)
        })
}

/// Inspect every original application frame, including those consumed inside logout.
async fn audit_cast_frames(mut frames: &[u8], cast: &CastEvidence, carried: u64) -> TestResult {
    use oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity;
    use oteryn_protocol_oteryn::{
        MessageType, actor_spell, container_tree, decode_state_delta, decode_wire_envelope,
        item_view,
    };
    // D1199, 600 oz at level 1 plus 10 oz per Sorcerer level.
    let mut capacity = harness_support::CapacityAssertions::new(
        &cast.capabilities,
        InventoryCapacity::from_carried(82_000, carried)
            .ok_or("C17c capacity baseline overflow")?,
        carried,
        cast.admission_sequence + 1,
    )?;
    let mut debit = None;
    let mut result_count = 0;
    while !frames.is_empty() {
        let bytes = native_session::read_frame(&mut frames).await?;
        let envelope = decode_wire_envelope(&bytes)?;
        let sequence = envelope.server_sequence();
        match envelope.message_type() {
            MessageType::CommandResult if sequence >= cast.result_sequence => result_count += 1,
            MessageType::StateDelta => {
                let delta = decode_state_delta(envelope.payload())?;
                capacity.observe_delta(delta, sequence, &mut None)?;
                match delta.domain_id {
                    actor_spell::STATE_DOMAIN_ACTOR_VITALS => {
                        let vitals = actor_spell::decode_actor_vitals(delta.payload)
                            .map_err(|error| format!("C17c invalid vitals: {error:?}"))?;
                        if debit.replace(sequence).is_some()
                            || vitals.mana != cast.mana
                            || vitals.soul != cast.soul
                        {
                            return Err(format!(
                                "C17c incorrect or duplicate debit at sequence {sequence}: {vitals:?}"
                            )
                            .into());
                        }
                    }
                    item_view::STATE_DOMAIN_CHARACTER_INVENTORY
                    | item_view::STATE_DOMAIN_OPEN_CONTAINER
                    | container_tree::STATE_DOMAIN_CONTAINER_VIEWS => {
                        return Err(format!("C17c collateral inventory delta at {sequence}").into());
                    }
                    appearance::STATE_DOMAIN_APPEARANCE if sequence != cast.mapping_sequence => {
                        return Err(format!("C17c extra appearance delta at {sequence}").into());
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
    capacity.require_admission()?;
    if debit.is_none() || result_count != 2 {
        return Err(
            format!("C17c incomplete transcript: debit={debit:?} results={result_count}").into(),
        );
    }
    Ok(())
}

async fn assert_committed_cast(scope: &SeamClients<'_>, cast: &CastEvidence) -> TestResult {
    use sqlx::Connection;
    let mut db = sqlx::PgConnection::connect(scope.url).await?;
    let (cost, operations): (serde_json::Value, i32) = sqlx::query_as(
        "SELECT convert_from(cost,'UTF8')::jsonb,operation_count
         FROM game_spell_item_receipts WHERE game_session_id=encode($1,'hex')::uuid
           AND character_id=encode($2,'hex')::uuid AND command_id=$3::text::numeric",
    )
    .bind(cast.session.as_slice())
    .bind(scope.characters[0].as_slice())
    .bind(cast.command_id.to_string())
    .fetch_one(&mut db)
    .await?;
    let (mana, snapshot): (Option<i32>, serde_json::Value) = sqlx::query_as(
        "SELECT p.mana,c.snapshot FROM game_character_last_positions p
         JOIN game_character_condition_snapshots c USING(character_id)
         WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(scope.characters[0].as_slice())
    .fetch_one(&mut db)
    .await?;
    if operations != 0
        || cost["mana_before"].as_u64() != Some(u64::from(cast.mana_before))
        || cost["mana_after"].as_u64() != Some(u64::from(cast.mana))
        || cost["soul_before"].as_u64() != Some(u64::from(cast.soul))
        || cost["soul_after"].as_u64() != Some(u64::from(cast.soul))
        || mana != Some(i32::try_from(cast.mana)?)
    {
        return Err(format!("C17c committed resources differ: mana={mana:?} cost={cost}").into());
    }
    let node_log = std::fs::read_to_string(required("NODE_BOOT_ASSERTED_LOGOUT_LOG")?)?;
    let session = uuid_text(&cast.session);
    let marker = format!(
        "SEAM_EVIDENCE parameter_cast_committed session={session} command={} cast_us=",
        cast.command_id,
    );
    let mut timestamps = node_log
        .lines()
        .filter_map(|line| line.strip_prefix(&marker));
    let cast_us = timestamps
        .next()
        .ok_or("C17c committed server timestamp absent")?
        .parse::<u64>()?;
    if timestamps.next().is_some() {
        return Err("C17c cast committed more than once".into());
    }
    let due = cast_us
        .checked_add(2_000_000)
        .ok_or("C17c cooldown overflow")?;
    let cooldowns = cost["cooldowns_after"]
        .as_array()
        .ok_or("C17c cooldowns absent")?;
    let [group, spell] = cooldowns.as_slice() else {
        return Err(format!("C17c expected exactly two cooldowns: {cooldowns:?}").into());
    };
    if cost["cooldowns_before"] != serde_json::json!([])
        || group[0] != "group:support"
        || group[1].as_u64() != Some(due)
        || spell[0] != "spell:candidate:spell/creature_illusion"
        || spell[1].as_u64() != Some(due)
    {
        return Err(format!(
            "C17c incorrect committed cooldown: cast_us={cast_us} cooldowns={cooldowns:?}"
        )
        .into());
    }
    let conditions = snapshot["conditions"]
        .as_array()
        .ok_or("C17c conditions absent")?;
    let [condition] = conditions.as_slice() else {
        return Err(format!("C17c expected only the illusion condition: {conditions:?}").into());
    };
    let remaining = condition["ends_at"]
        .as_u64()
        .ok_or("C17c outfit end absent")?;
    let elapsed = condition["elapsed_before_start"]
        .as_u64()
        .ok_or("C17c outfit age absent")?;
    if condition["definition"]["key"] != "spell.temporary.outfit"
        || condition["definition"]["values"]["Outfit"]["look_type"] != 21
        || remaining.checked_add(elapsed) != Some(180_000_000)
    {
        return Err(format!("C17c incorrect committed illusion: {condition}").into());
    }
    Ok(())
}
