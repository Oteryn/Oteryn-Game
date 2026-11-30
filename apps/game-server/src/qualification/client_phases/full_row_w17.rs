//! W17 player scenario, derived from the matrix, the 2026-10-28 re-audit, and
//! the admitted owners in `arena_catalogue.rs`, `arena_match.rs`, and
//! `tibiadrome.rs`:
//! 1. The admitted player requests the Svargrond catalogue; the server accepts
//!    it and returns Greenhorn, Scrapper, and Warlord with their fees, ten pits,
//!    and the authoritative 360-second pit limit.
//! 2. The player requests Svargrond status and observes the durable idle state.
//! 3. Before entering, the player sends Advance; the server refuses it with
//!    WrongState and leaves the complete arena state unchanged.
//! 4. Pay Halvar, use the sealed door, then step into an entry forcefield.
//! 5. Fight each server-spawned opponent and step through each west victory
//!    portal. The tenth portal must land in the reward room.
//! 6. Step onto the Greenhorn trophy switch, pick up the spawned goblet, and
//!    leave by the south forcefield.
//! 7. The player requests Tibiadrome status, attempts Enter, and asserts either
//!    an applied arena state or the native eligibility refusal without mutation.
//! 8. The player logs out, obtains a fresh admission, requests both statuses,
//!    and re-checks completed rank, claim masks, and Tibiadrome progress.
//!
//! The dedicated fixture supplies the starting build, entry fee, and entrance position.
//! Combat, rank, and reward custody come from the ordinary player commands.

use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_protocol_oteryn::{
    arena::{self as wire, ArenaAction, ArenaDisposition, ArenaState, DromeAction, DromeResult},
    world_spatial::{StepDirection, StepDisposition},
};

struct Journey {
    started: std::time::Instant,
    completed: usize,
}

impl Journey {
    fn new() -> Self {
        Self {
            started: std::time::Instant::now(),
            completed: 0,
        }
    }

    fn pass(&mut self, step: usize, observed: impl std::fmt::Debug) -> TestResult {
        if step != self.completed + 1 {
            return Err(format!(
                "W17 step order invalid: expected {}, got {step}",
                self.completed + 1
            )
            .into());
        }
        self.completed = step;
        evidence(&format!(
            "W17_CHECK step={step} status=PASS observed={observed:?}"
        ));
        Ok(())
    }

    fn finish(self, result: TestResult) {
        let status = if result.is_ok() && self.completed == 8 {
            "PASS"
        } else {
            "FAIL"
        };
        let detail = match result {
            Ok(()) => step_detail(self.completed),
            Err(error) => compact(&error.to_string()),
        };
        if status == "FAIL" {
            evidence(&format!("W17_GAP {detail}"));
        }
        evidence(&format!(
            "SEAM_EVIDENCE e2e_all scenario=W17.full status={status} seconds={:.3} evidence={detail}",
            self.started.elapsed().as_secs_f64()
        ));
    }
}

fn step_detail(completed: usize) -> String {
    if completed == 8 {
        "all-eight-player-steps-observed".to_owned()
    } else {
        format!("step-{}-not-observed", completed + 1)
    }
}

fn compact(detail: &str) -> String {
    detail
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || "-_.:/=".contains(character) {
                character
            } else {
                '_'
            }
        })
        .collect()
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let mut journey = Journey::new();
    let result = verdict::indexed_timeout(Duration::from_secs(330), run(&mut journey, clients))
        .await
        .unwrap_or_else(|_| {
            Err(format!(
                "step-{}-timeout waiting for native arena reply",
                journey.completed + 1
            )
            .into())
        });
    journey.finish(result);
}

async fn command(
    client: &mut DevClientSession,
    action: ArenaAction,
) -> TestResult<wire::ArenaResult> {
    let payload = wire::encode_match_request(action)
        .map_err(|error| format!("arena request encoding: {error:?}"))?;
    let reply = client
        .session_mut()
        .gated_command(
            wire::CAPABILITY_ARENA_V1,
            wire::COMMAND_TYPE_ARENA_MATCH,
            &payload,
        )
        .await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!(
            "native command {action:?} command_id={} server_sequence={} status={:?} payload={:?}",
            reply.command_id, reply.server_sequence, reply.status, reply.payload
        )
        .into());
    }
    wire::decode_match_result(&reply.payload).map_err(|error| {
        format!(
            "native command {action:?} malformed reply={:?}: {error:?}",
            reply.payload
        )
        .into()
    })
}

async fn drome(
    client: &mut DevClientSession,
    database: &mut sqlx::PgConnection,
    action: DromeAction,
) -> TestResult<DromeResult> {
    use super::client_row_w17::database_unix_seconds;

    let payload = wire::encode_match_request(ArenaAction::Drome(action))
        .map_err(|error| format!("Tibiadrome request encoding: {error:?}"))?;
    let before = database_unix_seconds(database).await?;
    let reply = client
        .session_mut()
        .gated_command(
            wire::CAPABILITY_ARENA_V1,
            wire::COMMAND_TYPE_ARENA_MATCH,
            &payload,
        )
        .await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!(
            "native Tibiadrome {action:?} command_id={} server_sequence={} status={:?} payload={:?}",
            reply.command_id, reply.server_sequence, reply.status, reply.payload
        )
        .into());
    }
    let after = database_unix_seconds(database).await?;
    let result = DromeResult::decode(&reply.payload).map_err(|error| {
        format!(
            "native Tibiadrome {action:?} malformed reply={:?}: {error:?}",
            reply.payload
        )
    })?;
    assert_drome_rotation(before, after, result.rotation_ends).map_err(|error| {
        format!(
            "W17.full Drome {action:?} command_id={} server_sequence={}: {error}",
            reply.command_id, reply.server_sequence
        )
    })?;
    Ok(result)
}

fn assert_drome_rotation(before: i64, after: i64, observed: u32) -> TestResult {
    // https://tibia.fandom.com/wiki/Tibiadrome/Rotation defines the fortnight
    // anchored to Wednesday July 14, 2021 at 10:00 CEST.
    const ANCHOR: i64 = 1_626_249_600;
    const FORTNIGHT: i64 = 14 * 24 * 60 * 60;
    let next_boundary = |timestamp: u32| {
        let timestamp = i64::from(timestamp);
        timestamp + FORTNIGHT - (timestamp - ANCHOR).rem_euclid(FORTNIGHT)
    };
    let expected = next_boundary(u32::try_from(before)?);
    if before > after || next_boundary(u32::try_from(after)?) != expected {
        return Err(format!(
            "W17.full cannot establish one Global rotation from database clock {before}..={after}"
        )
        .into());
    }
    if i64::from(observed) != expected {
        return Err(format!(
            "W17.full Global rotation deadline expected={expected} observed={observed}"
        )
        .into());
    }
    Ok(())
}

async fn run(journey: &mut Journey, clients: &SeamClients<'_>) -> TestResult {
    let dedicated = character_prep::dedicated_character(clients, "NODE_BOOT_W17_ACCOUNT").await?;
    let clients = &dedicated.clients(clients);
    let mut client = connect_character(clients, 0xb7, 0).await?;
    if !client
        .selected_capabilities()
        .contains(&wire::CAPABILITY_ARENA_V1)
    {
        return Err("step-1 selected-capabilities missing arena-v1".into());
    }

    let catalogue = client
        .session_mut()
        .gated_command(
            wire::CAPABILITY_ARENA_V1,
            wire::COMMAND_TYPE_ARENA_CATALOGUE,
            &[],
        )
        .await?;
    if catalogue.status != CommandStatus::Accepted {
        return Err(format!(
            "step-1 catalogue status={:?} payload={:?}",
            catalogue.status, catalogue.payload
        )
        .into());
    }
    let challenges = wire::decode_catalogue(&catalogue.payload).map_err(|error| {
        format!(
            "step-1 catalogue payload={:?} error={error:?}",
            catalogue.payload
        )
    })?;
    if challenges
        .iter()
        .map(|row| (row.rank, row.fee, row.rooms, row.room_seconds))
        .ne([
            (wire::ArenaRank::Greenhorn, 1_000, 10, 360),
            (wire::ArenaRank::Scrapper, 5_000, 10, 360),
            (wire::ArenaRank::Warlord, 10_000, 10, 360),
        ])
    {
        return Err(format!("step-1 catalogue delta mismatch observed={challenges:?}").into());
    }
    journey.pass(1, challenges)?;

    let initial = command(&mut client, ArenaAction::Status).await?;
    if initial.disposition != ArenaDisposition::Applied || initial.state != ArenaState::default() {
        return Err(format!("step-2 status observed={initial:?}").into());
    }
    journey.pass(2, initial)?;

    let refused = command(&mut client, ArenaAction::Advance).await?;
    if refused.disposition != ArenaDisposition::WrongState || refused.state != initial.state {
        return Err(format!("step-3 Advance expected WrongState with no delta observed={refused:?} before={initial:?}").into());
    }
    journey.pass(3, refused)?;

    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let drome_before = drome(&mut client, &mut database, DromeAction::Status).await?;
    let drome_enter = drome(&mut client, &mut database, DromeAction::Enter).await?;
    if drome_before.disposition != 1
        || (
            drome_before.level,
            drome_before.start,
            drome_before.points,
            drome_before.phase,
            drome_before.wave,
            drome_before.remaining,
            drome_before.cooldown,
            drome_before.rank,
            drome_before.potions,
        ) != (0, 0, 0, 0, 0, 0, 0, 0, 0)
        || drome_enter
            != (DromeResult {
                disposition: 3,
                ..drome_before
            })
    {
        return Err(format!(
            "step-7 Tibiadrome eligibility refusal mutated state before={drome_before:?} observed={drome_enter:?}"
        )
        .into());
    }

    let offsite = command(&mut client, ArenaAction::Enter).await?;
    if offsite.disposition != ArenaDisposition::WrongState || offsite.state != initial.state {
        return Err(format!("W17 off-site Enter mutated arena state: {offsite:?}").into());
    }

    character_prep::declare_seeded(
        "W17.full",
        "knight-level-100,legacy-axe-rope-shovel,1000-carried-gold,giant-sword,halvar-approach",
        "travel and build preparation exceed the row budget",
    );
    if client
        .inventory()
        .and_then(|inventory| inventory.main_backpack.as_ref())
        .is_none()
    {
        return Err("W17 preparation requires the admitted starter backpack".into());
    }
    let preparation_session = client.join_snapshot().game_session_id;
    request_fixture_control(
        uuid_text(preparation_session.as_bytes()),
        "--profile",
        "knight".into(),
    )
    .await?;
    evidence("FIXTURE row=W17.full build=knight level=100 legacy_items=3276:1,3003:1,3457:1");
    character_prep::grant_item(&client, 3035, 10).await?;
    evidence("FIXTURE row=W17.full item=platinum-coin id=3035 quantity=10");
    character_prep::grant_item(&client, 3281, 1).await?;
    evidence("FIXTURE row=W17.full item=giant-sword id=3281 quantity=1");
    harness_support::asserted_logout(client.session_mut(), clients.url).await?;
    drop(client);
    place_at_entrance(clients).await?;
    let mut client = connect_character(clients, 0xb8, 0).await?;
    if client.join_snapshot().game_session_id == preparation_session {
        return Err("W17 fixture admission reused its preparation session".into());
    }
    assert_position(&client, HALVAR_APPROACH)?;
    let vitals = client
        .actor_vitals()
        .ok_or("W17 missing derived knight vitals")?;
    if vitals.max_health != 1565 || vitals.max_mana != 550 {
        return Err(format!("W17 level-100 knight vitals observed={vitals:?}").into());
    }
    let definitions = provisioning::item_index()?;
    let platinum = provisioning::item_reference(&definitions, 3035)?;
    let gold = provisioning::item_reference(&definitions, 3031)?;
    let crystal = provisioning::item_reference(&definitions, 3043)?;
    let sword = provisioning::item_reference(&definitions, 3281)?;
    let trophy = provisioning::item_reference(&definitions, 5807)?;
    if count(&client, platinum)? != 10 || count(&client, trophy)? != 0 {
        return Err("W17 entry inputs or empty trophy pre-state differ".into());
    }
    let equipped = |client: &DevClientSession| {
        client.inventory().is_some_and(|inventory| {
            inventory
                .equipment
                .iter()
                .any(|slot| slot.item.item_definition_ref == sword)
        })
    };
    if count(&client, sword)? != 1 || equipped(&client) {
        return Err("W17 giant sword was not carried unequipped before the move".into());
    }
    let gear = client.session_mut().equip_item_definition(sword).await?;
    if gear.outcome != oteryn_protocol_oteryn::item_view::ItemMoveOutcome::Moved {
        return Err(format!("W17 giant sword equip refused: {gear:?}").into());
    }
    let gear_deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while !equipped(&client) {
        if tokio::time::Instant::now() >= gear_deadline {
            return Err("W17 giant sword equip sent no confirming inventory frame".into());
        }
        client.service_liveness(Duration::from_millis(25)).await?;
        client.take_events();
    }
    use oteryn_protocol_oteryn::attack::{
        AttackIntentDisposition, ChaseMode, FightMode, FightModes,
    };
    let modes = FightModes {
        fight_mode: FightMode::Offensive,
        chase: ChaseMode::Chase,
        secure: true,
    };
    let fight_mode = client.session_mut().set_fight_modes(&modes).await?;
    if fight_mode.disposition != AttackIntentDisposition::Ok {
        return Err(format!("W17 offensive chase setup refused: {fight_mode:?}").into());
    }
    let modes_deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while client
        .session_mut()
        .combat_state()
        .is_none_or(|combat| combat.modes != modes)
    {
        if tokio::time::Instant::now() >= modes_deadline {
            let observed = client.session_mut().combat_state();
            return Err(format!(
                "W17 offensive chase state missing after result={fight_mode:?}: {observed:?}"
            )
            .into());
        }
        client.service_liveness(Duration::from_millis(25)).await?;
        client.take_events();
    }
    let ready = command(&mut client, ArenaAction::Status).await?;
    // Equipment preparation ends before the first Arena command that can change custody.
    for event in client.take_events() {
        evidence(&format!(
            "W17_PREPARATION_FRAME domain={}",
            event.domain_id()
        ));
    }
    if ready != initial {
        return Err(format!("W17 fixture changed arena state: {ready:?}").into());
    }
    let currency =
        |client: &DevClientSession| -> TestResult<u64> {
            Ok(count(client, gold)?
                + 100 * count(client, platinum)?
                + 10_000 * count(client, crystal)?)
        };
    let character = &clients.characters[0];
    let custody_before = super::client_row_w17::durable_custody(&mut database, character).await?;
    let before_inventory = client
        .inventory()
        .ok_or("W17 missing pre-entry inventory")?
        .clone();
    let before_gold = currency(&client)?;
    let expected_gold = before_gold
        .checked_sub(1_000)
        .ok_or("W17 entry funding absent")?;
    let fee_reply_sequence = pay_halvar(&mut client).await?;
    let fees: Vec<i64> = sqlx::query_scalar(
        "SELECT fee_gold_units FROM game_item_fee_burns
         WHERE character_id=$1::uuid AND world_id=$2::uuid AND cause_kind=17 LIMIT 2",
    )
    .bind(uuid_text(&clients.characters[0]))
    .bind(uuid_text(&clients.world))
    .fetch_all(&mut database)
    .await?;
    if fees != [1000] {
        return Err(format!("W17 PostgreSQL fee expected=[1000] observed={fees:?}").into());
    }
    evidence("W17_PG_FEE applied=1000 receipts=1");
    let published_fee =
        first_inventory_publication(&mut client, "entry fee", fee_reply_sequence).await?;
    if currency(&client)? != expected_gold {
        return Err("W17 first fee publication had the wrong balance".into());
    }
    let mut expected_inventory = before_inventory;
    expected_inventory
        .entries
        .retain(|entry| entry.item_definition_ref != platinum);
    if published_fee != expected_inventory || client.inventory() != Some(&expected_inventory) {
        return Err("W17 entry changed custody beyond the ten platinum coins".into());
    }
    let mut expected_custody = custody_before;
    expected_custody.retain(|item| item["definition"] != "oteryn:item.tibia.i3035");
    if super::client_row_w17::durable_custody(&mut database, character).await? != expected_custody {
        return Err("W17 entry changed PostgreSQL custody beyond the ten platinum coins".into());
    }
    let door = provisioning::item_reference(&definitions, 5131)?;
    let forcefield = provisioning::item_reference(&definitions, 1949)?;
    enter_first_pit(&mut client, door, forcefield).await?;
    let entry_receipts: Vec<Vec<u8>> = sqlx::query_scalar(
        "SELECT reply FROM game_arena_match_receipts
         WHERE character_id=encode($1,'hex')::uuid AND game_session_id=$2::uuid
           AND (before_state->>'phase')::int=0 AND (after_state->>'phase')::int=1
           AND (after_state->>'pit')::int=1 LIMIT 2",
    )
    .bind(character.as_slice())
    .bind(uuid_text(client.join_snapshot().game_session_id.as_bytes()))
    .fetch_all(&mut database)
    .await?;
    let [entry_receipt] = entry_receipts.as_slice() else {
        return Err("W17 expected exactly one first-pit entry receipt".into());
    };
    check_pit(
        wire::decode_match_result(entry_receipt)
            .map_err(|error| format!("W17 entry receipt: {error:?}"))?,
        1,
    )?;

    journey.pass(4, "Halvar payment, sealed door, and native entry STEP")?;

    let session_id = uuid_text(client.join_snapshot().game_session_id.as_bytes());
    for pit in 1..=10 {
        defeat_opponent(&mut client, pit).await?;
        await_native_victory(&mut client, &mut database, character, &session_id, pit).await?;
        cross_victory_portal(&mut client, pit).await?;
        let receipts: Vec<Vec<u8>> = sqlx::query_scalar(
            "SELECT reply FROM game_arena_match_receipts
             WHERE character_id=encode($1,'hex')::uuid AND game_session_id=$2::uuid
               AND position(convert_to('oteryn:svargrond-native-step:v1','UTF8') IN native_origin_binding) = 1
               AND (before_state->>'pit')::int=$3
               AND (before_state->>'phase')::int=2 LIMIT 2",
        )
        .bind(character.as_slice())
        .bind(&session_id)
        .bind(i32::from(pit))
        .fetch_all(&mut database)
        .await?;
        let [receipt] = receipts.as_slice() else {
            return Err(format!(
                "W17 pit {pit} expected one native portal receipt, found {}",
                receipts.len()
            )
            .into());
        };
        let receipt = wire::decode_match_result(receipt)
            .map_err(|error| format!("W17 pit {pit} native portal receipt: {error:?}"))?;
        if pit < 10 {
            check_pit(receipt, pit + 1)?;
        } else {
            let expected = ArenaState {
                completed_rank: 1,
                active_rank: 1,
                phase: 3,
                ..ArenaState::default()
            };
            if receipt.disposition != ArenaDisposition::Applied || receipt.state != expected {
                return Err(
                    format!("W17 final portal did not complete Greenhorn: {receipt:?}").into(),
                );
            }
        }
        evidence(&format!(
            "W17_PIT pit={pit} credited=true next={:?}",
            receipt.state
        ));
        verdict::Harness::global().progress("W17 pit credited");
    }
    super::client_row_w17::assert_no_custody_publications(client.take_events())?;
    journey.pass(5, "ten credited Greenhorn opponents")?;

    let claim_reply_sequence = pick_up_greenhorn_trophy(&mut client, door, trophy).await?;
    let published_reward =
        first_inventory_publication(&mut client, "Bronze Goblet pickup", claim_reply_sequence)
            .await?;
    let inventory = &published_reward;
    let items: Vec<_> = inventory
        .entries
        .iter()
        .filter(|entry| entry.item_definition_ref == trophy)
        .collect();
    let [item] = items.as_slice() else {
        return Err("W17 expected one direct Bronze Goblet entry".into());
    };
    expected_inventory.entries.insert(0, **item);
    if item.count.get() != 1
        || item.sub_type != 0
        || inventory != &expected_inventory
        || client.inventory() != Some(&expected_inventory)
    {
        return Err("W17 reward also changed unrelated carried items".into());
    }
    exit_reward_rooms(&mut client, forcefield).await?;
    assert_durable_finish(&mut database, character).await?;
    let left = command(&mut client, ArenaAction::Status).await?;
    if left.disposition != ArenaDisposition::Applied
        || left.state
            != (ArenaState {
                completed_rank: 1,
                claimed_masks: [8, 0, 0],
                ..ArenaState::default()
            })
    {
        return Err(
            format!("W17 south exit did not preserve completion and trophy: {left:?}").into(),
        );
    }
    let reward_custody = super::client_row_w17::durable_custody(&mut database, character).await?;
    let (trophies, unrelated_custody): (Vec<_>, Vec<_>) = reward_custody
        .iter()
        .partition(|item| item["definition"] == "oteryn:item.tibia.i5807");
    let [trophy_record] = trophies.as_slice() else {
        return Err("W17 expected exactly one durable Bronze Goblet".into());
    };
    if trophy_record["quantity"].as_u64() != Some(1)
        || trophy_record["lifecycle"].as_u64() != Some(1)
        || unrelated_custody.into_iter().ne(expected_custody.iter())
    {
        return Err("W17 trophy pickup changed unrelated or nested custody".into());
    }
    journey.pass(6, left)?;
    journey.pass(7, drome_enter)?;

    let deadline = tokio::time::Instant::now() + Duration::from_secs(60);
    while client
        .session_mut()
        .combat_state()
        .is_none_or(|state| state.in_fight)
    {
        if tokio::time::Instant::now() >= deadline {
            return Err("W17 combat lock did not clear after leaving the arena".into());
        }
        client.service_liveness(Duration::from_millis(100)).await?;
    }
    let session = client.join_snapshot().game_session_id;
    if client.inventory() != Some(&expected_inventory) {
        return Err("W17 custody changed before the asserted logout".into());
    }
    harness_support::asserted_logout(client.session_mut(), clients.url).await?;
    super::client_row_w17::assert_no_custody_publications(client.take_events())?;
    drop(client);
    let mut fresh = connect_character(clients, 0xb9, 0).await?;
    let after = command(&mut fresh, ArenaAction::Status).await?;
    let drome_after = drome(&mut fresh, &mut database, DromeAction::Status).await?;
    if fresh.join_snapshot().game_session_id == session
        || after != left
        || drome_after != drome_before
        || count(&fresh, trophy)? != 1
        || currency(&fresh)? != expected_gold
        || super::client_row_w17::session_independent_inventory(
            fresh.inventory().ok_or("W17 missing relog inventory")?,
        ) != super::client_row_w17::session_independent_inventory(&expected_inventory)
    {
        return Err(format!(
            "W17 relog lost arena progress, reward or fee: {after:?}, {drome_after:?}"
        )
        .into());
    }
    assert_position(&fresh, REWARD_EXIT_LANDING)?;
    assert_durable_finish(&mut database, character).await?;
    if super::client_row_w17::durable_custody(&mut database, character).await? != reward_custody {
        return Err("W17 PostgreSQL relog changed trophy identity or collateral custody".into());
    }
    harness_support::asserted_logout(fresh.session_mut(), clients.url).await?;
    super::client_row_w17::assert_no_custody_publications(fresh.take_events())?;
    journey.pass(8, after)
}

async fn assert_durable_finish(
    database: &mut sqlx::PgConnection,
    character: &[u8; 16],
) -> TestResult {
    let (completed, rank, pit, phase): (i32, i32, i32, i32) = sqlx::query_as(
        "SELECT (body->>'completed')::int, (body->>'rank')::int,
                (body->>'pit')::int, (body->>'phase')::int
         FROM game_character_arena_matches WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(character.as_slice())
    .fetch_one(database)
    .await?;
    if (completed, rank, pit, phase) != (1, 0, 0, 0) {
        return Err("W17 expected committed idle Greenhorn completion".into());
    }
    Ok(())
}

// A wire Status can itself settle death. Observe the native death receipt before
// sending any further arena command, and only then attempt the portal STEP.
async fn await_native_victory(
    client: &mut DevClientSession,
    database: &mut sqlx::PgConnection,
    character: &[u8; 16],
    session: &str,
    pit: u8,
) -> TestResult {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let receipts: Vec<Vec<u8>> = sqlx::query_scalar(
            "SELECT reply FROM game_arena_match_receipts
             WHERE character_id=encode($1,'hex')::uuid AND game_session_id=$2::uuid
               AND position(convert_to('oteryn:svargrond-native-death:v1','UTF8') IN native_origin_binding) = 1
               AND (before_state->>'pit')::int=$3
               AND (before_state->>'phase')::int=1 LIMIT 2",
        )
        .bind(character.as_slice())
        .bind(session)
        .bind(i32::from(pit))
        .fetch_all(&mut *database)
        .await?;
        match receipts.as_slice() {
            [receipt] => {
                let victory = wire::decode_match_result(receipt)
                    .map_err(|error| format!("W17 pit {pit} native death receipt: {error:?}"))?;
                if victory.disposition != ArenaDisposition::Applied
                    || (
                        victory.state.active_rank,
                        victory.state.pit,
                        victory.state.phase,
                    ) != (1, pit, 2)
                {
                    return Err(
                        format!("W17 pit {pit} native victory did not apply: {victory:?}").into(),
                    );
                }
                return Ok(());
            }
            [] if tokio::time::Instant::now() < deadline => {
                client.service_liveness(Duration::from_millis(25)).await?;
                super::client_row_w17::assert_no_custody_publications(client.take_events())?;
            }
            _ => {
                return Err(format!(
                    "W17 pit {pit} expected one native victory receipt, found {}",
                    receipts.len()
                )
                .into());
            }
        }
    }
}

async fn first_inventory_publication(
    client: &mut DevClientSession,
    step: &str,
    reply_sequence: u64,
) -> TestResult<oteryn_protocol_oteryn::item_view::CharacterInventory> {
    use oteryn_dev_client::SessionEvent;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let mut publication = None;
        for event in client.take_events() {
            match event {
                SessionEvent::Inventory(delta)
                    if publication.is_none() && delta.server_sequence > reply_sequence =>
                {
                    evidence(&format!(
                        "W17_INVENTORY step={step:?} server_sequence={}",
                        delta.server_sequence
                    ));
                    publication = Some(delta.value);
                }
                SessionEvent::Inventory(_)
                | SessionEvent::ContainerViews(_)
                | SessionEvent::OpenContainer(_) => {
                    return Err(
                        format!("W17 step={step} unexpected custody delta: {event:?}").into(),
                    );
                }
                _ => {}
            }
        }
        if let Some(publication) = publication {
            return Ok(publication);
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("W17 step={step} missing first inventory publication").into());
        }
        client.service_liveness(Duration::from_millis(25)).await?;
    }
}

// Global documents the route but omits coordinates. The locations come from
// Crystal 201189f8, data-global/lib/quests/svargrond_arena.lua:10–114.
// Global describes Halvar's route and the west victory portals. Exact door and
// forcefield tiles come from Crystal 201189f8 data-global/world/world.otbm.
const HALVAR_APPROACH: (i32, i32, i32) = (32230, 31098, 7);
const ENTRY_DOOR: (i32, i32, i32) = (32233, 31100, 7);
const ENTRY_FORCEFIELD: (i32, i32, i32) = (32238, 31101, 7);
const REWARD_ROOM: (i32, i32, i32) = (32222, 31080, 6);
const PIT_CENTERS: [(i32, i32, i32); 10] = [
    (32210, 31098, 7),
    (32196, 31098, 7),
    (32182, 31098, 7),
    (32168, 31098, 7),
    (32175, 31084, 7),
    (32189, 31084, 7),
    (32203, 31084, 7),
    (32196, 31070, 7),
    (32182, 31070, 7),
    (32189, 31057, 7),
];

fn pit_position(pit: u8) -> (i32, i32, i32) {
    PIT_CENTERS[usize::from(pit - 1)]
}

fn assert_position(client: &DevClientSession, expected: (i32, i32, i32)) -> TestResult {
    let actual = client.world_spatial().actor_position;
    let actual = (actual.x, actual.y, i32::from(actual.floor));
    if actual != expected {
        return Err(format!("W17 position expected={expected:?} observed={actual:?}").into());
    }
    Ok(())
}

async fn place_at_entrance(clients: &SeamClients<'_>) -> TestResult {
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let placed = sqlx::query(
        "UPDATE game_character_last_positions
         SET tile_x=$3, tile_y=$4, tile_floor=$5, write_sequence=write_sequence+1
         WHERE character_id=$1::uuid AND world_id=$2::uuid",
    )
    .bind(uuid_text(&clients.characters[0]))
    .bind(uuid_text(&clients.world))
    .bind(HALVAR_APPROACH.0)
    .bind(HALVAR_APPROACH.1)
    .bind(i16::try_from(HALVAR_APPROACH.2)?)
    .execute(&mut database)
    .await?;
    if placed.rows_affected() != 1 {
        return Err("W17 fixture has no saved position to place".into());
    }
    evidence("FIXTURE_PLACEMENT row=W17.full account=q_w17 position=32230,31098,7");
    Ok(())
}

fn count(client: &DevClientSession, key: std::num::NonZeroU32) -> TestResult<u64> {
    let inventory = client.inventory().ok_or("W17 inventory not visible")?;
    Ok(inventory
        .entries
        .iter()
        .filter(|item| item.item_definition_ref == key)
        .map(|item| u64::from(item.count.get()))
        .sum())
}

fn check_pit(reply: wire::ArenaResult, pit: u8) -> TestResult {
    check_pit_state(reply, pit)?;
    if reply.state.remaining_seconds != 360 {
        return Err(format!("W17 pit {pit} entry did not apply: {reply:?}").into());
    }
    Ok(())
}

fn check_pit_state(reply: wire::ArenaResult, pit: u8) -> TestResult {
    if reply.disposition != ArenaDisposition::Applied
        || (reply.state.active_rank, reply.state.pit, reply.state.phase) != (1, pit, 1)
    {
        return Err(format!("W17 expected active Greenhorn pit {pit}: {reply:?}").into());
    }
    Ok(())
}

async fn pay_halvar(client: &mut DevClientSession) -> TestResult<u64> {
    use oteryn_protocol_oteryn::npc_service as npc;

    let halvar = {
        let entities = client
            .world_entities()
            .ok_or("W17 missing Halvar entity view")?;
        let mut actors = entities.iter().filter(|entity| {
            entity.kind == oteryn_dev_client::EntityKind::Npc
                && entity
                    .display_name
                    .is_some_and(|name| name.as_str() == Ok("Halvar"))
        });
        let actor = actors
            .next()
            .ok_or("W17 Global entry: Halvar is absent")?
            .entity;
        if actors.next().is_some() {
            return Err("W17 Global entry: ambiguous Halvar identity".into());
        }
        actor
    };

    // https://www.tibiawiki.com.br/wiki/Barbarian_Arena_Quest
    let mut confirmation = 0;
    for text in ["hi", "fight", "greenhorn", "yes"] {
        let payload = npc::encode_npc_talk_intent(&npc::NpcTalkIntent {
            npc_actor: halvar,
            text: text.into(),
        })
        .map_err(|error| format!("W17 Halvar {text}: {error:?}"))?;
        let reply = client
            .session_mut()
            .gated_command(
                npc::CAPABILITY_NPC_SERVICE_V1,
                npc::COMMAND_TYPE_NPC_TALK_INTENT,
                &payload,
            )
            .await?;
        if reply.status != CommandStatus::Accepted
            || npc::decode_npc_intent_result(&reply.payload).ok()
                != Some(npc::NpcIntentDisposition::Ok)
        {
            return Err(format!("W17 Halvar {text} actor={halvar:?}: {reply:?}").into());
        }
        let delta = client
            .session_mut()
            .read_gated_delta(npc::STATE_DOMAIN_NPC_CONVERSATION, 1)
            .await?;
        let conversation = npc::decode_npc_conversation(&delta.payload)
            .map_err(|error| format!("W17 Halvar {text} conversation: {error:?}"))?;
        if delta.server_sequence <= reply.server_sequence
            || conversation.open.map(|(actor, _)| actor) != Some(halvar)
            || conversation.lines.is_empty()
        {
            return Err(
                format!("W17 Halvar {text}: unexpected conversation {conversation:?}").into(),
            );
        }
        evidence(&format!(
            "W17_HALVAR text={text} actor={halvar:?} command_id={} server_sequence={}",
            reply.command_id, reply.server_sequence
        ));
        confirmation = reply.server_sequence;
    }
    Ok(confirmation)
}

async fn enter_first_pit(
    client: &mut DevClientSession,
    door_definition: std::num::NonZeroU32,
    forcefield_definition: std::num::NonZeroU32,
) -> TestResult {
    use StepDirection::{East, South};

    for (direction, tile) in [
        (East, (32231, 31098, 7)),
        (East, (32232, 31098, 7)),
        (South, (32232, 31099, 7)),
        (South, (32232, 31100, 7)),
    ] {
        native_step(client, direction, tile, tile).await?;
    }
    use_sealed_door(client, ENTRY_DOOR, door_definition).await?;

    for (direction, tile) in [
        (East, ENTRY_DOOR),
        (East, (32234, 31100, 7)),
        (East, (32235, 31100, 7)),
        (East, (32236, 31100, 7)),
        (South, (32236, 31101, 7)),
        (East, (32237, 31101, 7)),
    ] {
        native_step(client, direction, tile, tile).await?;
    }
    observed_entry_object(client, ENTRY_FORCEFIELD, forcefield_definition)?;
    native_step(client, East, ENTRY_FORCEFIELD, pit_position(1)).await
}

async fn use_sealed_door(
    client: &mut DevClientSession,
    position: (i32, i32, i32),
    door_definition: std::num::NonZeroU32,
) -> TestResult {
    let (digest, origin) = observed_entry_object(client, position, door_definition)?;
    let oteryn_protocol_oteryn::world_map::MapOrigin::BaseOrdinal {
        ordinal,
        object_revision,
    } = origin
    else {
        return Err("W17 sealed door has no usable fixed placement".into());
    };
    let (x, y, floor) = position;
    let key = crate::map::view::placement_key(
        crate::map::overlay::TilePos {
            x: u16::try_from(x)?,
            y: u16::try_from(y)?,
            floor: -i8::try_from(floor)?,
        },
        ordinal,
    )
    .ok_or("W17 sealed door has an invalid ordinal")?;
    let mut placement = digest.to_vec();
    placement.extend(key.to_be_bytes());
    let used = client.use_object(&placement, object_revision).await?;
    if used.status != CommandStatus::Accepted
        || used.disposition != oteryn_protocol_oteryn::world_object::UseDisposition::Committed
    {
        return Err(format!("W17 sealed door at {position:?}: {used:?}").into());
    }
    Ok(())
}

fn observed_entry_object(
    client: &mut DevClientSession,
    position: (i32, i32, i32),
    definition: std::num::NonZeroU32,
) -> TestResult<([u8; 32], oteryn_protocol_oteryn::world_map::MapOrigin)> {
    use oteryn_protocol_oteryn::world_map::MapDefinition;
    let map = client
        .session_mut()
        .world_map_snapshot()
        .ok_or("W17 missing live entry map")?;
    let mut items = map
        .tiles
        .iter()
        .filter(|tile| {
            (
                tile.position.x,
                tile.position.y,
                i32::from(tile.position.floor),
            ) == position
        })
        .flat_map(|tile| &tile.items)
        .filter(|item| item.definition == MapDefinition::Item(definition));
    let item = items
        .next()
        .ok_or_else(|| format!("W17 missing entry object at {position:?}"))?;
    if items.next().is_some() {
        return Err(format!("W17 ambiguous entry object at {position:?}").into());
    }
    Ok((map.header.bundle_digest, item.origin))
}

// Global defines the bench pickup and south exit. Crystal 201189f8 supplies
// door_quest.lua (GreenhornDoor), item.lua (UID 3264) and world.otbm (stairs and exit).
const GREENHORN_DOOR: (i32, i32, i32) = (32227, 31066, 7);
const TROPHY_SWITCH: (i32, i32, i32) = (32229, 31065, 7);
const TROPHY_BENCH: (i32, i32, i32) = (32229, 31064, 7);
const REWARD_EXIT: (i32, i32, i32) = (32222, 31089, 7);
const REWARD_EXIT_LANDING: (i32, i32, i32) = (32222, 31094, 7);

async fn pick_up_greenhorn_trophy(
    client: &mut DevClientSession,
    door: std::num::NonZeroU32,
    trophy: std::num::NonZeroU32,
) -> TestResult<u64> {
    use StepDirection::{East, North};
    use oteryn_dev_client::SessionEvent;
    use oteryn_protocol_oteryn::{
        item_view::{ItemMoveDestination, ItemMoveIntent, ItemMoveOutcome},
        world_map::{MapDefinition, MapOrigin},
    };

    native_step(client, North, (32222, 31079, 6), (32222, 31079, 6)).await?;
    native_step(client, North, (32222, 31078, 6), (32222, 31077, 7)).await?;
    for y in (31066..31077).rev() {
        native_step(client, North, (32222, y, 7), (32222, y, 7)).await?;
    }
    for x in 32223..=32226 {
        native_step(client, East, (x, 31066, 7), (x, 31066, 7)).await?;
    }
    use_sealed_door(client, GREENHORN_DOOR, door).await?;
    for x in 32227..=32229 {
        native_step(client, East, (x, 31066, 7), (x, 31066, 7)).await?;
    }

    let is_bench = |position: ActorPosition| {
        (position.x, position.y, i32::from(position.floor)) == TROPHY_BENCH
    };
    let map = client
        .session_mut()
        .world_map_snapshot()
        .ok_or("W17 trophy bench map absent")?;
    let bench = map
        .tiles
        .iter()
        .find(|tile| is_bench(tile.position))
        .ok_or("W17 trophy bench tile absent")?;
    if bench
        .items
        .iter()
        .any(|item| item.definition == MapDefinition::Item(trophy))
    {
        return Err("W17 trophy was on the bench before the switch".into());
    }
    super::client_row_w17::assert_no_custody_publications(client.take_events())?;
    let before = client.last_server_sequence();
    native_step(client, North, TROPHY_SWITCH, TROPHY_SWITCH).await?;

    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let handle = loop {
        let events = client.take_events();
        let mut found = None;
        for event in &events {
            let (sequence, tiles) = match event {
                SessionEvent::WorldMap(delta) => (delta.server_sequence, &delta.value.tiles),
                SessionEvent::WorldMapSnapshot(delta) => {
                    (delta.server_sequence, &delta.value.tiles)
                }
                _ => continue,
            };
            if sequence <= before {
                continue;
            }
            for tile in tiles.iter().filter(|tile| is_bench(tile.position)) {
                let items: Vec<_> = tile
                    .items
                    .iter()
                    .filter(|item| item.definition == MapDefinition::Item(trophy))
                    .collect();
                let [item] = items.as_slice() else {
                    return Err(format!(
                        "W17 expected one trophy in first bench publication: {tile:?}"
                    )
                    .into());
                };
                let MapOrigin::Handle(handle) = item.origin else {
                    return Err("W17 bench trophy has no usable item handle".into());
                };
                if item.count != 1
                    || item.sub_type != 0
                    || found.replace(handle).is_some_and(|old| old != handle)
                {
                    return Err(format!("W17 unexpected bench trophy: {item:?}").into());
                }
            }
        }
        super::client_row_w17::assert_no_custody_publications(events)?;
        if let Some(handle) = found {
            break handle;
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("W17 trophy switch published no bench trophy".into());
        }
        client.service_liveness(Duration::from_millis(25)).await?;
    };
    let moved = client
        .move_item(&ItemMoveIntent {
            source: handle,
            destination: ItemMoveDestination::MainBackpack,
        })
        .await?;
    if moved.status != CommandStatus::Accepted || moved.outcome != ItemMoveOutcome::Moved {
        return Err(format!("W17 bench trophy pickup handle={handle}: {moved:?}").into());
    }
    evidence(&format!(
        "W17_TROPHY_PICKUP handle={handle} command_id={} server_sequence={}",
        moved.command_id, moved.result_server_sequence
    ));
    Ok(moved.result_server_sequence)
}

async fn exit_reward_rooms(
    client: &mut DevClientSession,
    forcefield: std::num::NonZeroU32,
) -> TestResult {
    use StepDirection::{South, West};

    native_step(client, South, (32229, 31066, 7), (32229, 31066, 7)).await?;
    for x in (32222..32229).rev() {
        native_step(client, West, (x, 31066, 7), (x, 31066, 7)).await?;
    }
    for y in 31067..=31077 {
        native_step(client, South, (32222, y, 7), (32222, y, 7)).await?;
    }
    native_step(client, South, (32222, 31078, 7), (32222, 31079, 6)).await?;
    for y in 31080..=31081 {
        native_step(client, South, (32222, y, 6), (32222, y, 6)).await?;
    }
    native_step(client, South, (32222, 31082, 6), (32222, 31083, 7)).await?;
    for y in 31084..31089 {
        native_step(client, South, (32222, y, 7), (32222, y, 7)).await?;
    }
    observed_entry_object(client, REWARD_EXIT, forcefield)?;
    native_step(client, South, REWARD_EXIT, REWARD_EXIT_LANDING).await
}

async fn cross_victory_portal(client: &mut DevClientSession, pit: u8) -> TestResult {
    use StepDirection::{North, South, West};

    let (center_x, center_y, floor) = pit_position(pit);
    let actor = client.world_spatial().actor_position;
    let (mut x, mut y) = (actor.x, actor.y);
    let north = if pit == 10 {
        center_y - 5
    } else {
        center_y - 4
    };
    if i32::from(actor.floor) != floor
        || !(center_x - 5..=center_x + 4).contains(&x)
        || !(north..=north + 9).contains(&y)
    {
        return Err(format!("W17 combat ended outside pit {pit}: {actor:?}").into());
    }
    while y != center_y {
        let direction = if y < center_y { South } else { North };
        y += direction.delta().1;
        native_step(client, direction, (x, y, floor), (x, y, floor)).await?;
    }
    let approach = center_x - 5;
    while x != approach {
        x -= 1;
        native_step(client, West, (x, y, floor), (x, y, floor)).await?;
    }
    let destination = if pit == 10 {
        REWARD_ROOM
    } else {
        pit_position(pit + 1)
    };
    native_step(client, West, (center_x - 6, center_y, floor), destination).await
}

async fn native_step(
    client: &mut DevClientSession,
    direction: StepDirection,
    entered: (i32, i32, i32),
    destination: (i32, i32, i32),
) -> TestResult {
    let before = client.world_spatial().actor_position;
    let (dx, dy) = direction.delta();
    if (before.x + dx, before.y + dy, i32::from(before.floor)) != entered {
        return Err(format!(
            "W17 native route from {before:?} by {direction:?} does not enter {entered:?}"
        )
        .into());
    }
    let reply = client.step(direction).await?;
    if reply.disposition == StepDisposition::Blocked {
        let occupants = client
            .world_entities()
            .into_iter()
            .flat_map(|view| view.iter())
            .filter(|entity| {
                (
                    entity.position.x,
                    entity.position.y,
                    i32::from(entity.position.floor),
                ) == entered
            })
            .map(|entity| entity.entity);
        let occupant = harness_support::route_occupant(
            client.world_spatial().actor_position == before,
            occupants,
        );
        return Err(format!(
            "W17 blocked native step {entered:?}: {reply:?}; occupant={occupant:?}"
        )
        .into());
    }
    if reply.status != CommandStatus::Accepted
        || reply.disposition != StepDisposition::Moved
        || reply.world_spatial_delta.as_ref().is_none_or(|delta| {
            let position = delta.value.actor_position;
            delta.server_sequence <= reply.result_server_sequence
                || (position.x, position.y, i32::from(position.floor)) != destination
        })
    {
        return Err(
            format!("W17 native step {entered:?} expected {destination:?}: {reply:?}").into(),
        );
    }
    evidence(&format!(
        "W17_NATIVE_STEP entered={entered:?} destination={destination:?} command_id={} server_sequence={}",
        reply.command_id, reply.result_server_sequence
    ));
    tokio::time::sleep(Duration::from_millis(u64::from(reply.step_wait_ms))).await;
    Ok(())
}

async fn defeat_opponent(client: &mut DevClientSession, pit: u8) -> TestResult {
    use oteryn_dev_client::{EntityDetail, EntityKind};
    let (x, y, floor) = pit_position(pit);
    // Global Greenhorn pit order, https://tibia.fandom.com/wiki/Arena_Bosses.
    let name = [
        "Frostfur",
        "Bloodpaw",
        "Bovinus",
        "Achad",
        "Colerian the Barbarian",
        "The Hairy One",
        "Axeitus Headbanger",
        "Rocky",
        "Cursed Gladiator",
        "Orcus the Cruel",
    ][usize::from(pit - 1)];
    let entities = client.world_entities().ok_or("W17 missing entity view")?;
    let opponents: Vec<_> = entities
        .iter()
        .filter(|entity| {
            entity.kind == EntityKind::Creature
                && entity.display_name.is_some_and(|label| {
                    label
                        .as_str()
                        .is_ok_and(|shown| shown.eq_ignore_ascii_case(name))
                })
                && entity.position.x == x
                && entity.position.y == y + 2
                && i32::from(entity.position.floor) == floor
        })
        .collect();
    let [target] = opponents.as_slice() else {
        return Err(format!("W17 pit {pit} expected one opponent, observed={opponents:?}").into());
    };
    if !matches!(
        target.detail,
        EntityDetail::Actor {
            health_percent: 100,
            ..
        } | EntityDetail::ActorWithIcons {
            health_percent: 100,
            ..
        }
    ) {
        return Err(
            format!("W17 pit {pit} opponent did not start at full health: {target:?}").into(),
        );
    }
    let id = target.entity;
    let attack = client.session_mut().attack_target(Some(&id)).await?;
    if attack.disposition != oteryn_protocol_oteryn::attack::AttackIntentDisposition::Ok {
        return Err(format!("W17 pit {pit} attack refused: {attack:?}").into());
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    loop {
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("W17 pit {pit} opponent {id:?} did not die").into());
        }
        client.service_liveness(Duration::from_millis(100)).await?;
        use oteryn_dev_client::SessionEvent;
        let mut left = false;
        for event in client.take_events() {
            match event {
                SessionEvent::WorldSpatialEntities(delta) if delta.value.leave.contains(&id) => {
                    left = true;
                }
                SessionEvent::Inventory(_)
                | SessionEvent::ContainerViews(_)
                | SessionEvent::OpenContainer(_) => {
                    return Err(
                        format!("W17 combat changed custody in pit {pit}: {event:?}").into(),
                    );
                }
                _ => {}
            }
        }
        if left {
            break;
        }
    }
    if client
        .world_entities()
        .is_none_or(|entities| entities.get(&id).is_some())
    {
        return Err(format!("W17 pit {pit} opponent {id:?} still present").into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn global_deadline_rejects_a_consistent_unix_epoch_rotation() -> TestResult {
        let before = 1_795_986_532;
        let after = 1_795_986_536;
        assert_drome_rotation(before, after, 1_796_803_200)?;
        let error = assert_drome_rotation(before, after, 1_796_256_000)
            .err()
            .ok_or("the audited Unix-epoch deadline passed")?;
        assert!(
            error
                .to_string()
                .contains("expected=1796803200 observed=1796256000")
        );
        assert!(assert_drome_rotation(1_796_803_199, 1_796_803_200, 1_796_803_200).is_err());
        Ok(())
    }

    #[test]
    fn wrong_state_does_not_satisfy_arena_entry() {
        let reply = wire::ArenaResult {
            disposition: ArenaDisposition::WrongState,
            state: ArenaState::default(),
        };
        assert!(check_pit(reply, 1).is_err());
    }

    #[test]
    fn journey_regression_names_the_first_unobserved_arena_step() {
        assert_eq!(step_detail(3), "step-4-not-observed");
        assert_eq!(step_detail(8), "all-eight-player-steps-observed");
    }

    #[test]
    fn compact_evidence_is_one_token() {
        assert_eq!(compact("step 4: WrongState [2]"), "step_4:_WrongState__2_");
    }

    #[test]
    fn completion_requires_every_numbered_step() -> TestResult {
        let mut journey = Journey::new();
        journey.pass(1, "catalogue")?;
        assert!(journey.pass(3, "advance").is_err());
        assert_eq!(journey.completed, 1);
        Ok(())
    }

    #[test]
    fn idle_state_is_not_an_enter_delta() {
        let state = ArenaState::default();
        assert_eq!(state.active_rank, 0);
        assert_ne!(state.phase, 1);
    }
}
