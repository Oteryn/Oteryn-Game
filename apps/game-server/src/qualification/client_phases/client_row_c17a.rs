//! Client replay capture for SCENARIO_MATRIX C17a (Haste / Strong Haste).
//! The owning client seam is `ConditionStatusPanel::finish` in
//! `crates/client-ui/src/features/0276-condition-status/state.rs`; it decodes the real condition
//! query reply, while `panel_text`/`status_text` in that feature's `view.rs` exposes Haste.

use super::*;
use oteryn_protocol_oteryn::actor_spell::{SpellCastDisposition, SpellTarget};
use oteryn_protocol_oteryn::chat::{ChatDisposition, ChatIntent, ChatSpeechMode};
use oteryn_protocol_oteryn::condition_status::{
    CAPABILITY_CONDITION_STATUS_V1, COMMAND_TYPE_CONDITION_STATUS_QUERY, ConditionStatus,
};
use oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity;
use oteryn_protocol_oteryn::premium_overview::{Overview, State as PremiumState};
use sqlx::Connection;
use std::io::Write;

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let result =
        verdict::indexed_timeout(Duration::from_secs(90), verdict::observe(journey(clients))).await;
    match result {
        Ok(Ok(())) => evidence("SEAM_EVIDENCE e2e_all scenario=C17a.client status=CAPTURED"),
        Ok(Err(error)) => evidence(&format!(
            "SEAM_EVIDENCE e2e_all scenario=C17a.client status=FAIL evidence={error}"
        )),
        Err(_) => {
            evidence("SEAM_EVIDENCE e2e_all scenario=C17a.client status=FAIL evidence=timeout")
        }
    }
}

async fn journey(clients: &SeamClients<'_>) -> TestResult {
    character_prep::declare_seeded(
        "C17a.client",
        "level-20-sorcerer,free,health=245,mana=450",
        "cast and capture both support spells within the row budget",
    );
    let fixture = character_prep::dedicated_character(clients, "NODE_BOOT_Q_C17A_ACCOUNT").await?;
    let clients = &fixture.clients(clients);
    let mut client = connect_character(clients, 0xca, 0).await?;
    let session = client.join_snapshot().game_session_id;
    evidence(
        "FIXTURE row=C17a.client profile=c17a-client vocation=sorcerer level=20 premium=none health=245 mana=450",
    );
    request_fixture_control(
        uuid_text(session.as_bytes()),
        "--profile",
        "c17a-client".into(),
    )
    .await?;
    harness_support::asserted_logout(&mut client, clients.url).await?;
    drop(client);
    let mut client = connect_character(clients, 0xca, 0).await?;
    let initial_capacity_sequence = client
        .last_server_sequence()
        .checked_add(1)
        .ok_or("capacity sequence overflow")?;
    if client.join_snapshot().game_session_id == session {
        return Err("C17a seeded build reused its original session".into());
    }
    let level = full_e2ef7::player_level(&mut client).await?;
    let vocation = full_e2ef5::current_vocation(&mut client).await?;
    let vitals = client.actor_vitals().ok_or("C17a caster vitals absent")?;
    if level != 20
        || vocation != crate::spell::Vocation::Sorcerer
        || vitals.mana != vitals.max_mana
        || vitals.mana != 450
        || vitals.health != vitals.max_health
        || vitals.health != 245
    {
        return Err(format!("C17a seeded build mismatch: {level} {vocation:?} {vitals:?}").into());
    }
    evidence(&format!(
        "C17A_SEEDED_BUILD level={level} vocation={vocation:?} vitals={vitals:?}"
    ));
    let book = native_spell_book()?;
    let haste_spell = book.spoken("utani hur").ok_or("C17a Haste absent")?.spell;
    if haste_spell.premium {
        return Err("C17a Global Haste must be available to free accounts".into());
    }
    let strong_spell = book
        .spoken("utani gran hur")
        .ok_or("C17a Strong Haste absent")?
        .spell;
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let (mut capacity, initial_custody) = capacity_baseline(
        &mut database,
        &client,
        &clients.characters[0],
        initial_capacity_sequence,
    )
    .await?;
    assert_session_frames(&mut client, &mut capacity, &[])?;
    let world = full_e2ef7::qualification_world(clients)?;
    let start = TilePos {
        x: 32369,
        y: 32238,
        floor: -7,
    };
    let neighbor = TilePos {
        x: 32369,
        y: 32237,
        floor: -7,
    };
    let outward = StepDirection::North;
    let inward = StepDirection::South;
    if tile(client.world_spatial().actor_position)? != start
        || destination(world, start, outward) != Some(neighbor)
        || destination(world, neighbor, inward) != Some(start)
        || [start, neighbor].iter().any(|at| {
            world.ground_speed(*at) != 150
                || !world
                    .base()
                    .tile(at.x, at.y, at.floor)
                    .is_some_and(|tile| tile.protection_zone())
        })
    {
        return Err("C17a planned protected grass route unavailable".into());
    }
    // Global Speed Breakpoints, friction 150 at speeds 129, 155 and 191.
    let pace = [500, 400, 350];
    check_step(&mut client, outward, neighbor, 129, pace[0]).await?;
    require_premium_state(&mut client, "before_free_cast", PremiumState::None, false).await?;
    let strong_index = client
        .session_mut()
        .spell_catalog()?
        .and_then(|catalog| {
            catalog
                .entries
                .into_iter()
                .find(|entry| entry.words == "utani gran hur" && !entry.available)
        })
        .and_then(|entry| std::num::NonZeroU32::new(entry.cast_index))
        .ok_or("C17a Strong Haste index absent on free admission")?;
    assert_refusal(
        &mut client,
        strong_index,
        SpellCastDisposition::NotAvailable,
        None,
    )
    .await?;
    let (_, _, free_ready) = cast_and_query(&mut client, "utani hur", 390, 30_000, 26).await?;
    assert_session_frames(&mut client, &mut capacity, &[390])?;
    check_step(&mut client, inward, start, 155, pace[1]).await?;
    character_prep::declare_seeded(
        "C17a.client",
        "premium",
        "enable Strong Haste on the same actor after the free-account probe",
    );
    evidence("FIXTURE row=C17a.client profile=premium state=active");
    character_prep::grant_premium(&client).await?;
    let granted =
        require_premium_state(&mut client, "after_free_cast", PremiumState::Active, true).await?;
    wait_support_cooldown(&mut client, free_ready).await?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(8);
    loop {
        if client
            .session_mut()
            .spell_catalog()?
            .is_some_and(|catalog| {
                ["utani hur", "utani gran hur"].iter().all(|words| {
                    catalog
                        .entries
                        .iter()
                        .any(|entry| entry.words == *words && entry.available)
                })
            })
        {
            break;
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("C17a current Premium did not reach the live spell catalog".into());
        }
        client.service_liveness(Duration::from_millis(100)).await?;
    }
    if !strong_spell.premium {
        return Err("C17a Global Strong Haste must require Premium".into());
    }
    full_e2ef5::prepare_spell_access(&mut client, strong_spell).await?;
    let haste_index = client
        .session_mut()
        .spell_catalog()?
        .and_then(|catalog| {
            catalog
                .entries
                .into_iter()
                .find(|entry| entry.words == "utani hur" && entry.available)
        })
        .and_then(|entry| std::num::NonZeroU32::new(entry.cast_index))
        .ok_or("C17a Haste index absent on Premium admission")?;
    // The typed cast consumes its own vitals delta before returning. Send the
    // next spell immediately, with no intervening status query or poll.
    require_mana(&client, 390)?;
    let paid = client
        .cast_spell(haste_index, SpellTarget::None, false)
        .await?;
    if paid.status != CommandStatus::Accepted
        || paid.disposition != SpellCastDisposition::Cast
        || paid.actor_vitals_delta.as_ref().is_none_or(|delta| {
            delta.value.mana != 330
                || delta.value.health != 245
                || paid.result_server_sequence.checked_add(1) != Some(delta.server_sequence)
        })
    {
        return Err(format!("C17a shared-cooldown setup cast failed: {paid:?}").into());
    }
    let support_ready = assert_paid_cast(
        &client,
        paid.command_id,
        "candidate:spell/haste",
        30_000,
        26,
    )?;
    let haste_payload = assert_refusal(
        &mut client,
        strong_index,
        SpellCastDisposition::CoolingDown,
        Some(support_ready),
    )
    .await?;
    let haste_sequence = client.last_server_sequence();
    let before_strong = wait_support_cooldown(&mut client, support_ready).await?;
    if haste_remaining(&before_strong)? <= 22_000 {
        return Err("C17a pre-Strong Haste condition does not distinguish replacement".into());
    }
    let (_, strong_payload, _) =
        cast_and_query(&mut client, "utani gran hur", 230, 22_000, 62).await?;
    assert_session_frames(&mut client, &mut capacity, &[230])?;
    let strong_sequence = client.last_server_sequence();
    check_step(&mut client, outward, neighbor, 191, pace[2]).await?;
    let cast_session = client.join_snapshot().game_session_id;
    let strong_position = client.world_spatial().actor_position;
    harness_support::asserted_logout(&mut client, clients.url).await?;
    assert_session_frames(&mut client, &mut capacity, &[])?;
    let remaining_at_logout =
        durable_state(&mut database, &clients.characters[0], strong_position, true)
            .await?
            .ok_or("C17a Strong Haste absent after the committed logout")?;
    drop(client);
    let mut client = connect_character(clients, 0xca, 0).await?;
    if client.join_snapshot().game_session_id == cast_session {
        return Err("C17a durability check reused the casting session".into());
    }
    let sequence = client
        .last_server_sequence()
        .checked_add(1)
        .ok_or("capacity sequence overflow")?;
    let (mut capacity, relog_custody) =
        capacity_baseline(&mut database, &client, &clients.characters[0], sequence).await?;
    if relog_custody != initial_custody {
        return Err("C17a committed item custody changed across logout".into());
    }
    // PREM-1b drops the last session's volatile view at logout. The local
    // qualification grant remains in PostgreSQL, without a new Platform proof.
    let persisted =
        require_premium_state(&mut client, "after_relog", PremiumState::Active, false).await?;
    let expected_expiry = 1_893_456_000_000_000;
    let record: (String, i16, i64, bool) = sqlx::query_as(
        "SELECT f.authority_revision::text,e.entitlement_state,e.effective_until_us,
                f.conflict_authority_revision IS NULL
         FROM game_premium_account_fence f JOIN game_premium_evidence e USING (account_id,authority_revision)
         WHERE f.account_id=$1::uuid",
    )
    .bind(&clients.accounts[0])
    .fetch_one(&mut database)
    .await?;
    if record
        != (
            granted.authority_revision.to_string(),
            1,
            expected_expiry,
            true,
        )
        || persisted.authority_revision != granted.authority_revision
        || persisted.expires_at_us != Some(expected_expiry)
        || granted.expires_at_us != Some(expected_expiry)
    {
        return Err(format!(
            "C17a durable entitlement differs after relog: {record:?} {persisted:?}"
        )
        .into());
    }
    let restored = owner_receipt(&client, "CONDITION_RESTORE_OWNER", "", 0)?;
    let expiry = owner_number::<u64>(&restored, "server_us")?
        .checked_add(remaining_at_logout)
        .ok_or("C17a restored expiry overflow")?;
    let (retained, _, now) = query_conditions(&mut client).await?;
    assert_condition_at(&retained, now, expiry)?;
    if now >= expiry
        || client
            .actor_vitals()
            .map(|vitals| (vitals.health, vitals.mana))
            != Some((245, 230))
        || client.world_spatial().actor_position != strong_position
    {
        return Err("C17a fresh admission did not retain Strong Haste and its mana debit".into());
    }
    check_step(&mut client, inward, start, 191, pace[2]).await?;
    let expiry_watchdog = tokio::time::Instant::now() + Duration::from_secs(22);
    let expiry_payload = loop {
        let (status, payload, now) = query_conditions(&mut client).await?;
        assert_condition_at(&status, now, expiry)?;
        if now >= expiry {
            break payload;
        }
        if tokio::time::Instant::now() >= expiry_watchdog {
            return Err("C17a Strong Haste did not expire after relog".into());
        }
        client.service_liveness(Duration::from_millis(100)).await?;
    };
    check_step(&mut client, outward, neighbor, 129, pace[0]).await?;
    let expiry_position = client.world_spatial().actor_position;
    let expiry_session = client.join_snapshot().game_session_id;
    harness_support::asserted_logout(&mut client, clients.url).await?;
    assert_session_frames(&mut client, &mut capacity, &[])?;
    durable_state(
        &mut database,
        &clients.characters[0],
        expiry_position,
        false,
    )
    .await?;
    drop(client);
    let mut client = connect_character(clients, 0xca, 0).await?;
    if client.join_snapshot().game_session_id == expiry_session {
        return Err("C17a post-expiry admission reused its session".into());
    }
    let sequence = client
        .last_server_sequence()
        .checked_add(1)
        .ok_or("capacity sequence overflow")?;
    let (mut capacity, custody) =
        capacity_baseline(&mut database, &client, &clients.characters[0], sequence).await?;
    let (status, _, now) = query_conditions(&mut client).await?;
    assert_condition_at(&status, now, expiry)?;
    require_mana(&client, 230)?;
    let premium = require_premium_state(
        &mut client,
        "after_expiry_relog",
        PremiumState::Active,
        false,
    )
    .await?;
    if now < expiry
        || custody != initial_custody
        || client.world_spatial().actor_position != expiry_position
        || client.actor_vitals().map(|vitals| vitals.health) != Some(245)
        || premium.authority_revision != granted.authority_revision
        || premium.expires_at_us != Some(expected_expiry)
    {
        return Err("C17a post-expiry admission differs from committed state".into());
    }
    harness_support::asserted_logout(&mut client, clients.url).await?;
    assert_session_frames(&mut client, &mut capacity, &[])?;

    let path = std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("C17a capture directory missing")?;
    {
        for (name, bytes) in [
            ("c17a-haste.bin", haste_payload),
            ("c17a-strong-haste.bin", strong_payload),
            ("c17a-expired.bin", expiry_payload),
        ] {
            use sha2::{Digest, Sha256};
            let digest: String = Sha256::digest(&bytes)
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect();
            std::fs::File::create_new(Path::new(&path).join(name))?.write_all(&bytes)?;
            evidence(&format!("C17A_CAPTURE_SHA {digest}  {name}"));
        }
    }
    evidence(&format!(
        "C17A_CAPTURE session={} haste_sequence={haste_sequence} strong_sequence={strong_sequence}",
        uuid_text(cast_session.as_bytes())
    ));
    Ok(())
}

// Instance, parent, equipment slot, production definition and stack quantity.
type CarriedItem = (String, Option<String>, Option<i16>, String, i64);

async fn capacity_baseline(
    database: &mut sqlx::PgConnection,
    client: &oteryn_dev_client::DevClientSession,
    character: &[u8; 16],
    sequence: u64,
) -> TestResult<(harness_support::CapacityAssertions, Vec<CarriedItem>)> {
    let committed: (i64, String) = sqlx::query_as(
        "SELECT p.level,b.vocation
         FROM game_character_progression_state p JOIN game_character_build_state b USING (character_id)
         WHERE p.character_id=encode($1,'hex')::uuid",
    )
    .bind(character.as_slice())
    .fetch_one(&mut *database)
    .await?;
    if committed != (20, "sorcerer".into()) {
        return Err(format!("C17a unexpected committed capacity inputs {committed:?}").into());
    }
    let custody: Vec<CarriedItem> = sqlx::query_as(
        "WITH RECURSIVE subject AS (SELECT encode($1,'hex')::uuid AS character_id),
         edges AS (
           SELECT item_instance_id,parent_item_instance_id FROM game_item_container_entries
              JOIN subject USING(character_id)
           UNION ALL
           SELECT item_instance_id,parent_item_instance_id FROM game_item_nested_entries
         ), carried(item_instance_id,parent,slot) AS (
           (SELECT item_instance_id,NULL::uuid,NULL::smallint FROM game_item_container_slots
              JOIN subject USING(character_id)
           UNION
           SELECT item_instance_id,NULL::uuid,slot FROM game_character_equipment_slots
              JOIN subject USING(character_id))
           UNION
           SELECT e.item_instance_id,e.parent_item_instance_id,NULL::smallint
              FROM edges e JOIN carried c ON c.item_instance_id=e.parent_item_instance_id
         )
         SELECT c.item_instance_id::text,c.parent::text,c.slot,i.definition_production_key,i.quantity::bigint
         FROM carried c JOIN game_item_instances i USING(item_instance_id)
         WHERE i.lifecycle=1 ORDER BY c.item_instance_id",
    )
    .bind(character.as_slice())
    .fetch_all(database)
    .await?;

    // Counts identify the Sorcerer admission kit. Weights are in centi-ounces from the
    // Global native client and wiki cross-check (item-cyclopedia-capture-1/items.jsonl).
    let reference = [
        (266, 2, 270),
        (268, 10, 270),
        (2854, 1, 1800),
        (3003, 1, 1800),
        (3031, 50, 1),
        (3355, 1, 2200),
        (3457, 1, 3500),
        (3552, 1, 900),
        (3559, 1, 1800),
        (3561, 1, 2400),
        (3578, 1, 520),
        (21348, 1, 1500),
        (21351, 1, 210),
        (21400, 1, 1400),
        (34017, 1, 500),
    ];
    let mut observed = custody
        .iter()
        .map(|item| {
            let id = item
                .3
                .strip_prefix("oteryn:item.tibia.i")
                .ok_or("unexpected item key")?;
            Ok((id.parse::<u32>()?, item.4))
        })
        .collect::<TestResult<Vec<_>>>()?;
    observed.sort_unstable();
    if observed != reference.map(|(id, count, _)| (id, count)) {
        return Err(format!("C17a unexpected committed starter custody {custody:?}").into());
    }
    let carried: u64 = reference
        .iter()
        .map(|&(_, count, weight)| (count as u64) * weight)
        .sum();
    let item_index = provisioning::item_index()?;
    let item_ref = |id| provisioning::item_reference(&item_index, id);
    // Newhaven kit reference: CrystalServer data-global/lib/others/newhaven.lua.
    let loadout = starter_inventory::StarterLoadout {
        backpack: item_ref(2854)?,
        entries: [
            (266, 2),
            (268, 10),
            (3003, 1),
            (3031, 50),
            (3457, 1),
            (3578, 1),
            (21351, 1),
        ]
        .into_iter()
        .map(|(id, count)| Ok((item_ref(id)?, count)))
        .collect::<TestResult<Vec<_>>>()?,
        equipment: [
            (3355, 1),
            (3561, 2),
            (3559, 3),
            (3552, 4),
            (21348, 5),
            (21400, 6),
            (34017, 10),
        ]
        .into_iter()
        .map(|(id, slot)| {
            let slot =
                oteryn_protocol_oteryn::item_view::wire_slot(slot).ok_or("invalid kit slot")?;
            Ok((slot, item_ref(id)?, 1))
        })
        .collect::<TestResult<Vec<_>>>()?,
    };
    starter_inventory::check_starter(
        client.inventory().ok_or("C17a inventory snapshot absent")?,
        &loadout,
    )?;
    // Global Formulae: 10 × (20 + 39) oz, plus 200 oz from Newhaven update 15.12.c7d92c.
    let expected =
        InventoryCapacity::from_carried(79_000, carried).ok_or("invalid Global capacity")?;
    evidence(&format!(
        "C17A_COMMITTED_CAPACITY session={} sequence={sequence} expected={expected:?} carried_centi_oz={carried} gold_coins=50",
        uuid_text(client.join_snapshot().game_session_id.as_bytes())
    ));
    Ok((
        harness_support::CapacityAssertions::new(
            client.selected_capabilities(),
            expected,
            carried,
            sequence,
        )?,
        custody,
    ))
}

fn assert_session_frames(
    client: &mut oteryn_dev_client::DevClientSession,
    capacity: &mut harness_support::CapacityAssertions,
    expected_mana: &[u32],
) -> TestResult {
    use oteryn_dev_client::SessionEvent;
    let mut expected_mana = expected_mana.iter().copied();
    for event in client.take_events() {
        match event {
            SessionEvent::Inventory(_)
            | SessionEvent::OpenContainer(_)
            | SessionEvent::ContainerViews(_) => {
                return Err(format!("C17a collateral inventory frame: {event:?}").into());
            }
            SessionEvent::InventoryCapacity(delta) => {
                evidence(&format!(
                    "C17A_CAPACITY session={} server_sequence={} value={:?}",
                    uuid_text(client.join_snapshot().game_session_id.as_bytes()),
                    delta.server_sequence,
                    delta.value
                ));
                capacity.observe_capacity(delta.value, delta.server_sequence, &mut None)?;
            }
            SessionEvent::ActorVitals(delta) => {
                if expected_mana.next() != Some(delta.value.mana)
                    || delta.value.health != 245
                    || delta.value.max_health != 245
                    || delta.value.max_mana != 450
                {
                    return Err(format!("C17a unexpected vitals frame: {delta:?}").into());
                }
            }
            _ => {}
        }
    }
    if expected_mana.next().is_some() {
        return Err("C17a is missing an expected spell debit frame".into());
    }
    capacity.require_admission_frame()
}

async fn durable_state(
    database: &mut sqlx::PgConnection,
    character: &[u8; 16],
    position: oteryn_protocol_oteryn::world_spatial::ActorPosition,
    active: bool,
) -> TestResult<Option<u64>> {
    let row: (i32, i32, i16, Option<i32>, Option<i32>, serde_json::Value) = sqlx::query_as(
        "SELECT tile_x,tile_y,tile_floor,health,mana,snapshot
         FROM game_character_last_positions JOIN game_character_condition_snapshots USING (character_id)
         WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(character.as_slice())
    .fetch_one(database)
    .await?;
    if (row.0, row.1, row.2, row.3, row.4)
        != (position.x, position.y, position.floor, Some(245), Some(230))
    {
        return Err(format!("C17a committed position or vitals differ: {row:?}").into());
    }
    let conditions = row.5["conditions"]
        .as_array()
        .ok_or("C17a durable conditions absent")?;
    let remaining = match (active, conditions.as_slice()) {
        (false, []) => None,
        (true, [haste]) => {
            let remaining = haste["ends_at"]
                .as_u64()
                .ok_or("C17a missing durable deadline")?;
            let elapsed = haste["elapsed_before_start"]
                .as_u64()
                .ok_or("C17a missing durable elapsed time")?;
            // TibiaWiki Brazil lists Strong Haste at 22 seconds.
            // https://www.tibiawiki.com.br/wiki/Strong_Haste
            if remaining == 0
                || remaining.checked_add(elapsed) != Some(22_000_000)
                || haste["speed_delta"].as_i64() != Some(62)
            {
                return Err(format!("C17a invalid committed Strong Haste: {haste}").into());
            }
            Some(remaining)
        }
        _ => return Err(format!("C17a unexpected durable condition slots: {conditions:?}").into()),
    };
    evidence(&format!(
        "C17A_DURABLE position={position:?} health=245 mana=230 remaining_us={remaining:?}"
    ));
    Ok(remaining)
}

// Tibia Formulae gives the level-20 base speed 129. Applying the 30% and
// 70% buffs to the modifiable 89 gives 155 and 191 respectively.
// Tibia Fandom Speed Breakpoints gives the corresponding cardinal step times:
// https://tibia.fandom.com/wiki/Formulae
// https://tibia.fandom.com/wiki/Speed_Breakpoints
async fn check_step(
    client: &mut oteryn_dev_client::DevClientSession,
    direction: StepDirection,
    destination: TilePos,
    expected_speed: u32,
    expected_ms: u32,
) -> TestResult {
    let offset = std::fs::metadata(required("NODE_BOOT_CAST_EVIDENCE_LOG")?)?.len();
    let frame = harness_support::route_step(client, direction, destination).await?;
    let owner = owner_receipt(client, "MOVEMENT_STEP_OWNER", "", offset)?;
    evidence(&format!(
        "C17A_STEP direction={direction:?} destination={destination:?} speed_reference={expected_speed} expected_step_wait_ms={expected_ms} frame={frame:?}"
    ));
    let committed = oteryn_protocol_oteryn::world_spatial::ActorPosition {
        x: owner_number(&owner, "x")?,
        y: owner_number(&owner, "y")?,
        floor: owner_number(&owner, "floor")?,
    };
    // Session::step claims the first spatial delta and validates each earlier
    // frame. The step's appearance mappings can precede that spatial update.
    let spatial = frame
        .world_spatial_delta
        .as_ref()
        .ok_or("C17a step did not publish its committed position")?;
    if frame.status != CommandStatus::Accepted
        || frame.step_wait_ms != expected_ms
        || spatial.server_sequence <= frame.result_server_sequence
        || spatial.server_sequence != client.last_server_sequence()
        || spatial.base_revision.checked_add(1) != Some(spatial.new_revision)
        || tile(spatial.value.actor_position)? != destination
        || tile(committed)? != destination
        || owner_number::<u32>(&owner, "speed")? != expected_speed
        || owner_number::<u64>(&owner, "duration_us")? != u64::from(expected_ms) * 1_000
    {
        return Err(format!(
            "C17a movement mismatch speed_reference={expected_speed} expected_ms={expected_ms} frame={frame:?} owner={owner:?}"
        ).into());
    }
    Ok(())
}

async fn assert_refusal(
    client: &mut oteryn_dev_client::DevClientSession,
    spell: std::num::NonZeroU32,
    expected: SpellCastDisposition,
    support_ready: Option<u64>,
) -> TestResult<Vec<u8>> {
    let vitals = client.actor_vitals().copied();
    let refusal = client.cast_spell(spell, SpellTarget::None, false).await?;
    evidence(&format!(
        "C17A_REFUSAL expected={expected:?} frame={refusal:?}"
    ));
    let owner = owner_receipt(
        client,
        "HASTE_OWNER",
        &format!("command_id={} ", refusal.command_id),
        0,
    )?;
    let (after, payload, now) = query_conditions(client).await?;
    let unchanged = match support_ready {
        Some(ready) => {
            assert_condition_at(&after, now, haste_expiry(ready)?)?;
            owner
                .get("result")
                .is_some_and(|value| value == "CoolingDown")
                && owner_number::<u64>(&owner, "before_group")? == ready
                && owner_number::<u64>(&owner, "before_spell")? == 0
                && owner_number::<u64>(&owner, "server_us")? < ready
        }
        None => {
            owner
                .get("result")
                .is_some_and(|value| value == "NotAvailable")
                && owner
                    .get("access")
                    .is_some_and(|v| v == "Err(UnavailablePremium)")
                && after.conditions.is_empty()
        }
    };
    if owner
        .get("spell")
        .is_none_or(|spell| spell != "candidate:spell/strong_haste")
        || refusal.status != CommandStatus::Accepted
        || refusal.disposition != expected
        || refusal.actor_vitals_delta.is_some()
        || client.actor_vitals().copied() != vitals
        || !unchanged
    {
        return Err(
            format!("C17a expected {expected:?} without a state change: {refusal:?}").into(),
        );
    }
    Ok(payload)
}

async fn require_premium_state(
    client: &mut oteryn_dev_client::DevClientSession,
    phase: &str,
    expected: PremiumState,
    benefits_available: bool,
) -> TestResult<Overview> {
    use oteryn_protocol_oteryn::{character_info, premium_overview};
    let reply = client
        .session_mut()
        .gated_command(
            character_info::CAPABILITY_CHARACTER_INFO_V1,
            character_info::COMMAND_TYPE_CHARACTER_INFO,
            &[premium_overview::OPERATION],
        )
        .await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!(
            "C17a Premium query refused phase={phase} command_id={} server_sequence={} status={:?} payload={:?}",
            reply.command_id, reply.server_sequence, reply.status, reply.payload
        )
        .into());
    }
    let overview = premium_overview::Overview::decode(&reply.payload)
        .ok_or("C17a malformed Premium overview")?;
    evidence(&format!(
        "C17A_PREMIUM phase={phase} state={:?} valid_for_us={} authority_revision={}",
        overview.state, overview.valid_for_us, overview.authority_revision
    ));
    if overview.state != expected
        || overview.valid_for_us != if benefits_available { 60_000_000 } else { 0 }
        || overview.features.len() != 5
        || overview
            .features
            .iter()
            .any(|feature| feature.enabled != benefits_available)
    {
        return Err(format!(
            "C17a entitlement mismatch phase={phase} expected={expected:?} observed={overview:?}"
        )
        .into());
    }
    Ok(overview)
}

fn owner_receipt(
    client: &oteryn_dev_client::DevClientSession,
    event: &str,
    key: &str,
    offset: u64,
) -> TestResult<BTreeMap<String, String>> {
    use std::io::{BufRead, Seek};
    let session = client.join_snapshot().game_session_id;
    let mut session_hex = String::new();
    for byte in session.as_bytes() {
        use std::fmt::Write as _;
        write!(session_hex, "{byte:02x}")?;
    }
    let path = required("NODE_BOOT_CAST_EVIDENCE_LOG")?;
    let mut log = std::io::BufReader::new(std::fs::File::open(path)?);
    log.seek(std::io::SeekFrom::Start(offset))?;
    let prefix = format!("SEAM_EVIDENCE {event} session={session_hex} {key}");
    let mut receipt = None;
    for line in log.lines() {
        let line = line?;
        if let Some(fields) = line.strip_prefix(&prefix) {
            if receipt.is_some() {
                return Err(format!("C17a duplicate owner receipt: {prefix}").into());
            }
            evidence(&line);
            receipt = Some(
                fields
                    .split_ascii_whitespace()
                    .filter_map(|field| field.split_once('='))
                    .map(|(key, value)| (key.to_owned(), value.to_owned()))
                    .collect(),
            );
        }
    }
    receipt.ok_or_else(|| format!("C17a owner receipt missing: {prefix}").into())
}

fn owner_number<T: std::str::FromStr>(
    receipt: &BTreeMap<String, String>,
    key: &str,
) -> TestResult<T>
where
    T::Err: std::error::Error + 'static,
{
    Ok(receipt
        .get(key)
        .ok_or_else(|| format!("C17a owner field missing: {key}"))?
        .parse()?)
}

fn haste_expiry(support_ready: u64) -> TestResult<u64> {
    support_ready
        .checked_add(28_000_000)
        .ok_or("C17a Haste deadline overflow".into())
}

fn assert_condition_at(status: &ConditionStatus, now: u64, expiry: u64) -> TestResult {
    let remaining = i64::try_from(expiry.saturating_sub(now).div_ceil(1_000))?;
    if remaining == 0 && status.conditions.is_empty()
        || remaining > 0 && status.conditions.len() == 1 && haste_remaining(status)? == remaining
    {
        return Ok(());
    }
    Err(format!("C17a condition mismatch at server_us={now} expiry_us={expiry}: {status:?}").into())
}

fn assert_paid_cast(
    client: &oteryn_dev_client::DevClientSession,
    command_id: u64,
    expected_spell: &str,
    duration_ms: i64,
    speed_delta: i64,
) -> TestResult<u64> {
    let owner = owner_receipt(
        client,
        "HASTE_OWNER",
        &format!("command_id={command_id} "),
        0,
    )?;
    let now: u64 = owner_number::<u64>(&owner, "server_us")?;
    let ready = now
        .checked_add(2_000_000)
        .ok_or("C17a cooldown deadline overflow")?;
    if owner.get("result").is_none_or(|value| value != "Cast")
        || owner
            .get("spell")
            .is_none_or(|spell| spell != expected_spell)
        || owner_number::<u64>(&owner, "group_ready")? != ready
        || owner_number::<u64>(&owner, "spell_ready")? != ready
        || owner_number::<u64>(&owner, "before_group")? > now
        || owner_number::<i64>(&owner, "duration_ms")? != duration_ms
        || owner_number::<i64>(&owner, "speed_delta")? != speed_delta
    {
        return Err(
            format!("C17a committed support cast has wrong timing or speed: {owner:?}").into(),
        );
    }
    Ok(ready)
}

fn require_mana(client: &oteryn_dev_client::DevClientSession, expected: u32) -> TestResult {
    if client.actor_vitals().map(|vitals| vitals.mana) != Some(expected) {
        return Err(format!(
            "C17a pre-cast mana expected {expected}, got {:?}",
            client.actor_vitals()
        )
        .into());
    }
    Ok(())
}

async fn cast_and_query(
    client: &mut oteryn_dev_client::DevClientSession,
    words: &str,
    expected_mana: u32,
    duration_ms: i64,
    speed_delta: i64,
) -> TestResult<(ConditionStatus, Vec<u8>, u64)> {
    let (expected_spell, mana_cost) = match words {
        "utani hur" => ("candidate:spell/haste", 60),
        "utani gran hur" => ("candidate:spell/strong_haste", 100),
        _ => return Err(format!("C17a unexpected spell words {words}").into()),
    };
    require_mana(client, expected_mana + mana_cost)?;
    let cast = client
        .chat(&ChatIntent::Say {
            mode: ChatSpeechMode::Say,
            text: words.into(),
        })
        .await?;
    if cast.status != CommandStatus::Accepted || cast.disposition != ChatDisposition::Ok {
        for event in client.take_events() {
            if matches!(
                event,
                oteryn_dev_client::SessionEvent::ServerMessage(_)
                    | oteryn_dev_client::SessionEvent::ActorCooldowns(_)
            ) {
                evidence(&format!(
                    "C17A_CAST_REFUSAL_EVENT words={words:?} {event:?}"
                ));
            }
        }
        return Err(format!(
            "C17a support cast refused: {words} {cast:?} vitals={:?}",
            client.actor_vitals()
        )
        .into());
    }
    let ready = assert_paid_cast(
        client,
        cast.command_id,
        expected_spell,
        duration_ms,
        speed_delta,
    )?;
    let now = ready - 2_000_000;
    let (status, payload, queried_at) = query_conditions(client).await?;
    let expiry = now
        .checked_add(u64::try_from(duration_ms)? * 1_000)
        .ok_or("C17a cast expiry overflow")?;
    assert_condition_at(&status, queried_at, expiry)?;
    let remaining = haste_remaining(&status)?;
    if client.actor_vitals().map(|vitals| vitals.mana) != Some(expected_mana) {
        return Err(format!(
            "C17a {words} outcome mismatch: remaining_ms={remaining} vitals={:?}",
            client.actor_vitals()
        )
        .into());
    }
    Ok((status, payload, ready))
}

async fn query_conditions(
    client: &mut oteryn_dev_client::DevClientSession,
) -> TestResult<(ConditionStatus, Vec<u8>, u64)> {
    let offset = std::fs::metadata(required("NODE_BOOT_CAST_EVIDENCE_LOG")?)?.len();
    let reply = client
        .session_mut()
        .gated_command(
            CAPABILITY_CONDITION_STATUS_V1,
            COMMAND_TYPE_CONDITION_STATUS_QUERY,
            &[],
        )
        .await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!(
            "C17a condition query refused: command_id={} server_sequence={} status={:?} payload={:?}",
            reply.command_id, reply.server_sequence, reply.status, reply.payload
        ).into());
    }
    let status = ConditionStatus::decode(&reply.payload).ok_or("C17a malformed condition reply")?;
    let receipt = owner_receipt(client, "CONDITION_QUERY_OWNER", "", offset)?;
    let now = owner_number(&receipt, "server_us")?;
    evidence(&format!(
        "C17A_CONDITION command_id={} server_sequence={} server_us={now} {status:?}",
        reply.command_id, reply.server_sequence
    ));
    Ok((status, reply.payload, now))
}

fn haste_remaining(status: &ConditionStatus) -> TestResult<i64> {
    let mut haste = status
        .conditions
        .iter()
        .filter(|condition| condition.icon == 13);
    let condition = haste.next().ok_or("C17a Haste icon absent")?;
    if haste.next().is_some() || condition.sub_id != 0 || condition.remaining_ms <= 0 {
        return Err("C17a invalid Haste condition slot or duration".into());
    }
    Ok(condition.remaining_ms)
}

async fn wait_support_cooldown(
    client: &mut oteryn_dev_client::DevClientSession,
    ready: u64,
) -> TestResult<ConditionStatus> {
    // The Haste condition and support cooldown start on the same server cast.
    // Use the server's countdown to prove two seconds elapsed. Local time only
    // bounds the observation, and never opens the cast gate.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    loop {
        let (status, _, now) = query_conditions(client).await?;
        assert_condition_at(&status, now, haste_expiry(ready)?)?;
        if now >= ready {
            return Ok(status);
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("C17a support cooldown did not elapse on the server".into());
        }
        client.service_liveness(Duration::from_millis(100)).await?;
    }
}
