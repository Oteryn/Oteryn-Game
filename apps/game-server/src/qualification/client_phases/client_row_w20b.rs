use super::*;
use oteryn_dev_client::native_session::{Admission, Session, capture_framed_traffic};
use oteryn_dev_client::{CLIENT_SUPPORTED_CAPABILITIES, SessionEvent};
use oteryn_dev_client::{ChatDisposition, ChatIntent, ChatSpeechMode};
use oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity;
use sha2::{Digest, Sha256};
use sqlx::Connection;
use std::io::Write as _;

pub(super) const LIGHT_CHARACTER: usize = 2;
const WORDS: &str = "utevo lux";
// https://www.tibiawiki.com.br/wiki/Light: level 8, 20 mana, 6 minutes 10 seconds.
// Crystal 201189f8, data/scripts/spells/support/light.lua:5-8, gives the light bytes.
const EXPECTED_LIGHT: (u8, u8) = (6, 215);
const SOURCE_DURATION_MS: u64 = 370_000;

fn capture_digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn capture(name: &str, bytes: &[u8]) -> TestResult {
    let root = required("OTERYN_W20B_CAPTURE_DIR")?;
    std::fs::File::create_new(Path::new(&root).join(name))?.write_all(bytes)?;
    Ok(())
}

pub(super) async fn connect_player_caster(
    clients: &SeamClients<'_>,
    required_level: u32,
    premium_required: bool,
    preparation_budget: Duration,
) -> TestResult<oteryn_dev_client::DevClientSession> {
    let deadline = tokio::time::Instant::now() + preparation_budget;
    verdict::Harness::global().bounded_wait(deadline, "personal-light-preparation");
    tokio::time::timeout_at(
        deadline,
        prepare_player_caster(clients, required_level, premium_required),
    )
    .await
    .map_err(|_| format!("personal-light preparation exceeded {preparation_budget:?}"))?
}

async fn prepare_player_caster(
    clients: &SeamClients<'_>,
    required_level: u32,
    premium_required: bool,
) -> TestResult<oteryn_dev_client::DevClientSession> {
    const PREPARATION: character_prep::Seeded = character_prep::Seeded {
        profile: "w20b-light",
        reason: "Light tests cast, expiry and relog with an eligible caster",
    };
    let mut client = PREPARATION.connect(clients, 0x97, LIGHT_CHARACTER).await?;
    if premium_required {
        character_prep::grant_premium(&client).await?;
    }
    if premium_required
        && let Err(error) = full_e2ef7::require_current_light_premium(&mut client).await
    {
        // The packet capture reuses this Character after the full journey.
        let cleanup = logout_retrying_busy(&mut client).await;
        if !matches!(
            cleanup,
            Ok((
                Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted),
                ..
            ))
        ) {
            return Err(format!("{error}; personal-light preflight logout: {cleanup:?}").into());
        }
        return Err(error);
    }
    if full_e2ef7::player_level(&mut client).await? < required_level {
        return Err(format!("W20b fixture did not supply level {required_level}").into());
    }
    Ok(client)
}

async fn require_sorcerer(client: &mut oteryn_dev_client::DevClientSession) -> TestResult {
    use oteryn_protocol_oteryn::cyclopedia_character as wire;
    if !client
        .selected_capabilities()
        .contains(&wire::CAPABILITY_CYCLOPEDIA_CHARACTER_VOCATION_V1)
    {
        return Err("W20b requires the wire vocation extension".into());
    }
    let tab = wire::CharacterTab::GeneralStats as u8;
    let reply = client
        .session_mut()
        .gated_command(
            wire::CAPABILITY_CYCLOPEDIA_CHARACTER_V1,
            wire::COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB,
            &[tab, 0, 0, 1],
        )
        .await?;
    if reply.status != CommandStatus::Accepted
        || reply.payload.first() != Some(&tab)
        || reply.payload.last().copied() != wire::vocation_id("sorcerer")
    {
        return Err(format!("W20b bootstrap must already be a Sorcerer: {reply:?}").into());
    }
    Ok(())
}

fn own_light<S>(session: &Session<S>) -> TestResult<Option<(u8, u8)>>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    let own = *session
        .world_entities()
        .ok_or("W20b entities absent")?
        .own_identity();
    session
        .visible_appearances()
        .into_iter()
        .find(|entry| entry.entity.entity.identity == own)
        .map(|entry| entry.light)
        .ok_or_else(|| "W20b exact caster absent".into())
}

async fn cast_light<S>(session: &mut Session<S>) -> TestResult<u32>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    if own_light(session)?.is_some() {
        return Err("W20b caster already carried Light before cast".into());
    }
    let mana = session.actor_vitals().ok_or("W20b vitals absent")?.mana;
    let expected = mana
        .checked_sub(20)
        .ok_or("W20b caster cannot pay 20 mana")?;
    let reply = session
        .chat(&ChatIntent::Say {
            mode: ChatSpeechMode::Say,
            text: WORDS.into(),
        })
        .await?;
    if reply.status != CommandStatus::Accepted
        || reply.disposition != ChatDisposition::Ok
        || reply.wait_seconds != 0
    {
        return Err(format!("W20b cast refused: {reply:?}").into());
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    while own_light(session)?.is_none()
        || session.actor_vitals().map(|vitals| vitals.mana) == Some(mana)
    {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            return Err(format!("W20b Light or mana publication missing after {reply:?}").into());
        }
        session.service_next_push(remaining).await?;
    }
    assert_cast_projection(session, expected)?;
    Ok(expected)
}

fn assert_cast_projection<S>(session: &Session<S>, paid: u32) -> TestResult
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    if own_light(session)? != Some(EXPECTED_LIGHT)
        || session.actor_vitals().map(|vitals| vitals.mana) != Some(paid)
    {
        return Err(format!(
            "W20b Light or mana publication differs: light={:?} vitals={:?}",
            own_light(session)?,
            session.actor_vitals()
        )
        .into());
    }
    Ok(())
}

// Newhaven first-entry custody comes from the donor Newhaven starter transcript.
// Physical weights are in centi-oz (Crystal 201189f8, data/items/items.xml).
// Global Gold Coin weighs 0.01 oz: https://www.tibiawiki.com.br/wiki/Gold_Coin
const STARTER: &[(i16, u32, u32, u64)] = &[
    (0, 266, 2, 270),    // Health Potion
    (0, 268, 10, 270),   // Mana Potion
    (0, 3003, 1, 1800),  // Rope
    (0, 3031, 50, 1),    // Gold Coin
    (0, 3457, 1, 3500),  // Shovel
    (0, 3578, 1, 520),   // Fish
    (0, 21351, 1, 210),  // Light Stone Shower Rune
    (1, 3355, 1, 2200),  // Leather Helmet
    (2, 3561, 1, 2400),  // Jacket
    (3, 3559, 1, 1800),  // Leather Legs
    (4, 3552, 1, 900),   // Leather Boots
    (5, 21348, 1, 1500), // Scorcher
    (6, 21400, 1, 1400), // Spellbook of the Novice
    (9, 2854, 1, 1800),  // Backpack
    (10, 34017, 1, 500), // Lit Torch
];

async fn capacity_baseline(
    db: &mut sqlx::PgConnection,
    character: &[u8; 16],
) -> TestResult<(InventoryCapacity, u64)> {
    let build: (i64, String) = sqlx::query_as(
        "SELECT p.level,b.vocation
         FROM game_character_progression_state p JOIN game_character_build_state b USING(character_id)
         WHERE p.character_id=encode($1,'hex')::uuid",
    ).bind(character.as_slice()).fetch_one(&mut *db).await?;
    if build != (26, "sorcerer".into()) {
        return Err(format!("W20b committed character build differs: {build:?}").into());
    }
    let mut items: Vec<(i16, String, i64)> = sqlx::query_as(
        "WITH RECURSIVE custody(slot,item_instance_id,world_id) AS (
           (SELECT slot,item_instance_id,world_id FROM game_character_equipment_slots
              WHERE character_id=encode($1,'hex')::uuid
            UNION ALL SELECT 9::smallint,item_instance_id,world_id FROM game_item_container_slots
              WHERE character_id=encode($1,'hex')::uuid
            UNION ALL SELECT 0::smallint,item_instance_id,world_id FROM game_item_container_entries
              WHERE character_id=encode($1,'hex')::uuid)
           UNION SELECT (-1)::smallint,n.item_instance_id,n.world_id
              FROM game_item_nested_entries n JOIN custody c
              ON c.item_instance_id=n.parent_item_instance_id AND c.world_id=n.world_id
         )
         SELECT slot,definition_production_key,quantity FROM custody
         JOIN game_item_instances USING(item_instance_id,world_id) WHERE lifecycle=1",
    )
    .bind(character.as_slice())
    .fetch_all(db)
    .await?;
    items.sort_unstable();
    let mut expected = STARTER
        .iter()
        .map(|&(slot, id, quantity, _)| {
            (
                slot,
                format!("oteryn:item.tibia.i{id}"),
                i64::from(quantity),
            )
        })
        .collect::<Vec<_>>();
    expected.sort_unstable();
    if items != expected {
        return Err(format!("W20b committed loadout differs: {items:?}").into());
    }

    // D1199 Global capacity profile: common 600 oz at level 1 plus
    // 10 oz per Sorcerer level (Formulae revision 1205374).
    let carried = STARTER
        .iter()
        .map(|&(_, _, count, weight)| u64::from(count) * weight)
        .sum();
    let capacity =
        InventoryCapacity::from_carried(85_000, carried).ok_or("W20b invalid capacity baseline")?;
    evidence(&format!(
        "W20B_CAPACITY_COMMITTED value={capacity:?} carried_centi_oz={carried}"
    ));
    Ok((capacity, carried))
}

fn assert_inventory_frames(
    client: &mut oteryn_dev_client::DevClientSession,
    (expected, carried): (InventoryCapacity, u64),
    admission_sequence: u64,
) -> TestResult {
    let index = provisioning::item_index()?;
    let mut expected_items = STARTER
        .iter()
        .map(|&(slot, id, count, _)| Ok((slot, provisioning::item_reference(&index, id)?, count)))
        .collect::<TestResult<Vec<_>>>()?;
    expected_items.sort_unstable();
    let inventory = client.inventory().ok_or("W20b inventory absent")?;
    let mut seen = std::collections::BTreeSet::new();
    let mut items = Vec::new();
    let mut record = |slot, item: &oteryn_dev_client::ItemEntry| -> TestResult {
        if !seen.insert(item.handle) {
            return Err(format!("W20b duplicate inventory handle: {:?}", item.handle).into());
        }
        items.push((slot, item.item_definition_ref, item.count.get()));
        Ok(())
    };
    record(
        9,
        inventory
            .main_backpack
            .as_ref()
            .ok_or("W20b backpack absent")?,
    )?;
    for item in &inventory.entries {
        record(0, item)?;
    }
    use oteryn_protocol_oteryn::item_view::EquipmentSlot;
    for entry in &inventory.equipment {
        let slot = match entry.slot {
            EquipmentSlot::Head => 1,
            EquipmentSlot::Armor => 2,
            EquipmentSlot::Legs => 3,
            EquipmentSlot::Feet => 4,
            EquipmentSlot::RightHand => 5,
            EquipmentSlot::LeftHand => 6,
            EquipmentSlot::Ring => 7,
            EquipmentSlot::Necklace => 8,
            EquipmentSlot::Ammo => 10,
        };
        record(slot, &entry.item)?;
    }
    items.sort_unstable();
    if items != expected_items {
        return Err(
            format!("W20b client inventory differs from committed loadout: {inventory:?}").into(),
        );
    }
    let mut capacity = harness_support::CapacityAssertions::new(
        client.selected_capabilities(),
        expected,
        carried,
        admission_sequence,
    )?;
    for event in client.take_events() {
        match event {
            SessionEvent::InventoryCapacity(delta) => {
                evidence(&format!(
                    "W20B_CAPACITY session={:?} server_sequence={} expected={expected:?} observed={:?}",
                    client.join_snapshot().game_session_id,
                    delta.server_sequence,
                    delta.value
                ));
                capacity.observe_capacity(delta.value, delta.server_sequence, &mut None)?;
            }
            SessionEvent::Inventory(_)
            | SessionEvent::OpenContainer(_)
            | SessionEvent::ContainerViews(_) => {
                return Err(format!("W20b collateral inventory frame: {event:?}").into());
            }
            _ => {}
        }
    }
    capacity.require_admission_frame()
}

async fn durable_light(
    db: &mut sqlx::PgConnection,
    character: &[u8; 16],
    paid: u32,
    active: bool,
) -> TestResult<u64> {
    let (mana, snapshot): (Option<i32>, serde_json::Value) = sqlx::query_as(
        "SELECT mana,snapshot FROM game_character_last_positions
         JOIN game_character_condition_snapshots USING(character_id)
         WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(character.as_slice())
    .fetch_one(db)
    .await?;
    if mana != Some(i32::try_from(paid)?) {
        return Err(format!("W20b committed mana expected={paid} actual={mana:?}").into());
    }
    let conditions = snapshot["conditions"]
        .as_array()
        .ok_or("W20b conditions absent")?;
    match (active, conditions.as_slice()) {
        (false, []) => Ok(0),
        (true, [light]) => {
            let spec = &light["definition"]["values"]["SpellLight"];
            let remaining = light["ends_at"]
                .as_u64()
                .ok_or("W20b saved Light has no deadline")?;
            let elapsed = light["elapsed_before_start"]
                .as_u64()
                .ok_or("W20b saved Light has no elapsed time")?;
            if spec["level"].as_u64() != Some(6)
                || spec["color"].as_u64() != Some(215)
                || spec["duration_ms"].as_u64() != Some(SOURCE_DURATION_MS)
                || remaining == 0
                || remaining.checked_add(elapsed) != Some(SOURCE_DURATION_MS * 1000)
            {
                return Err(format!("W20b incorrect committed Light: {light}").into());
            }
            evidence(&format!(
                "W20B_DURABLE mana={paid} remaining_us={remaining} elapsed_us={elapsed} light=6:215"
            ));
            Ok(elapsed)
        }
        _ => Err(format!("W20b unexpected committed conditions: {snapshot}").into()),
    }
}

async fn journey(clients: &SeamClients<'_>) -> TestResult {
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let character = &clients.characters[LIGHT_CHARACTER];
    let run_id = required("OTERYN_W20B_CAPTURE_ID")?;
    if run_id.len() != 32 || !run_id.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("W20b requires a fresh 128-bit capture ID".into());
    }
    let mut starter = connect_character(clients, 0x97, LIGHT_CHARACTER).await?;
    require_sorcerer(&mut starter).await?;
    let session = starter.join_snapshot().game_session_id;
    let fixture = request_fixture_control(
        uuid_text(session.as_bytes()),
        "--profile",
        "w20b-light-strict".into(),
    )
    .await?;
    evidence(&format!(
        "FIXTURE row=W20b.client profile=w20b-light-strict level=26 result={fixture}"
    ));
    harness_support::asserted_logout(&mut starter, clients.url).await?;
    drop(starter);

    let expected_capacity = capacity_baseline(&mut db, character).await?;
    let (result, wire) = capture_framed_traffic(async {
        let mut client = connect_character(clients, 0x98, LIGHT_CHARACTER).await?;
        let admission_sequence = client.last_server_sequence() + 1;
        if client.join_snapshot().game_session_id == session {
            return Err("W20b preparation did not release the starter session".into());
        }
        let paid = cast_light(client.session_mut()).await?;
        harness_support::asserted_logout(&mut client, clients.url).await?;
        assert_cast_projection(client.session_mut(), paid)?;
        assert_inventory_frames(&mut client, expected_capacity, admission_sequence)?;
        Ok::<_, Box<dyn std::error::Error>>((client.join_snapshot().game_session_id, paid))
    })
    .await;
    let (cast_session, paid) = result?;
    let elapsed = durable_light(&mut db, character, paid, true).await?;
    let mut fresh = connect_character(clients, 0x99, LIGHT_CHARACTER).await?;
    let admission_sequence = fresh.last_server_sequence() + 1;
    if fresh.join_snapshot().game_session_id == cast_session {
        return Err("W20b fresh admission reused the cast session".into());
    }
    assert_cast_projection(fresh.session_mut(), paid)?;
    // Avoid sampling around the deadline. The qualification clock permits a
    // single advance to the exact reference end, accounting for committed age.
    let clock = std::path::PathBuf::from(required("OTERYN_QUALIFICATION_CLOCK_FILE")?);
    let initial: u64 = std::fs::read_to_string(&clock)?.trim().parse()?;
    let temporary = clock.with_extension("w20b-next");
    for (target_age_ms, expected_light) in [
        (70_000, Some((5, 215))),
        (135_000, Some((4, 215))),
        (195_000, Some((3, 215))),
        (255_000, Some((2, 215))),
        (320_000, Some((1, 215))),
        (SOURCE_DURATION_MS, None),
    ] {
        let jump = (target_age_ms * 1000 - elapsed).div_ceil(1000);
        evidence(&format!("FIXTURE row=W20b.client clock_advance_ms={jump}"));
        std::fs::write(&temporary, (initial + jump).to_string())?;
        std::fs::rename(&temporary, &clock)?;
        let before = own_light(fresh.session_mut())?;
        let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
        loop {
            let observed = own_light(fresh.session_mut())?;
            if observed != before {
                if observed != expected_light {
                    return Err(format!("W20b Light at age {target_age_ms}ms expected={expected_light:?} observed={observed:?}").into());
                }
                break;
            }
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            if remaining.is_zero() {
                return Err(format!("W20b Light did not update at age {target_age_ms}ms").into());
            }
            fresh.session_mut().service_next_push(remaining).await?;
        }
    }
    harness_support::asserted_logout(&mut fresh, clients.url).await?;
    assert_inventory_frames(&mut fresh, expected_capacity, admission_sequence)?;
    durable_light(&mut db, character, paid, false).await?;

    capture("server.wire", &wire.server)?;
    capture("client.wire", &wire.commands)?;
    capture("character.bin", character)?;
    capture("run-id", run_id.as_bytes())?;
    evidence(&format!(
        "W20B_CAPTURE run_id={run_id} server_sha={} client_sha={} character_sha={}",
        capture_digest(&wire.server),
        capture_digest(&wire.commands),
        capture_digest(character),
    ));
    Ok(())
}

#[tokio::test]
#[ignore = "requires this invocation's live W20b capture"]
async fn e2e_w20b_light_spell_replay() -> TestResult {
    let root = required("OTERYN_W20B_CAPTURE_DIR")?;
    let path = Path::new(&root);
    let run_id = required("OTERYN_W20B_CAPTURE_ID")?;
    if run_id.len() != 32 || std::fs::read_to_string(path.join("run-id"))? != run_id {
        return Err("W20b capture ID mismatch".into());
    }
    let read = |name: &str, key: &str| -> TestResult<Vec<u8>> {
        let bytes = std::fs::read(path.join(name))?;
        if required(key)? != capture_digest(&bytes) {
            return Err(format!("W20b captured {name} changed before replay").into());
        }
        Ok(bytes)
    };
    let character: [u8; 16] = read("character.bin", "OTERYN_W20B_CHARACTER_SHA")?
        .try_into()
        .map_err(|_| "W20b invalid captured character ID")?;
    let server = read("server.wire", "OTERYN_W20B_SERVER_SHA")?;
    let commands = read("client.wire", "OTERYN_W20B_CLIENT_SHA")?;
    harness_support::replay_production_path(
        &server,
        &commands,
        Admission {
            appearance_items: None,
            schema_revision: 1,
            character_id: crate::foundation::CharacterId::decode(&character)?,
            admission_material: b"offline-replay",
            client_build_id: "oteryn-dev-client/world-qualification",
            supported_capabilities: CLIENT_SUPPORTED_CAPABILITIES,
            deadline: Duration::from_secs(3),
        },
        async |session| {
            let paid = cast_light(session).await?;
            let logout = session.logout().await?;
            session.drain_through_logout(logout).await?;
            assert_cast_projection(session, paid)
        },
    )
    .await?;
    evidence(&format!(
        "W20B_REPLAY run_id={run_id} status=PASS light=6:215"
    ));
    Ok(())
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    match verdict::indexed_timeout(Duration::from_secs(90), verdict::observe(journey(clients)))
        .await
    {
        Ok(Ok(())) => {
            evidence("e2e_all scenario=W20b.client status=CAPTURED evidence=durable_light")
        }
        Ok(Err(error)) => evidence(&format!(
            "e2e_all scenario=W20b.client status=FAIL evidence={}",
            error.to_string().replace(' ', "_")
        )),
        Err(_) => evidence("e2e_all scenario=W20b.client status=FAIL evidence=timeout"),
    }
}
