//! P04 client replay capture: real TASK_BOARD replies for the Query and a refused StartWeekly with
//! a difficulty above the character’s level. The consumer is `apply_full_result` and `panel_text` in
//! `crates/client-ui/src/features/0072-task-board`.
use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_dev_client::native_session::SessionEvent;
use oteryn_dev_client::client_runtime::raw_feature::GatedCommandResult;
use oteryn_dev_client::client_runtime::task_board;
use task_board::task_board::full::{
    Bounty, ListSlot, Reply, Request, ShopOffer, TalismanPath, Weekly, decode_reply, encode_request,
};

fn capture(name: &str, bytes: &[u8]) -> TestResult {
    let root = required("E2E_ALL_CAPTURE_DIR")?;
    write_capture(Path::new(&root), name, bytes, evidence)
}

fn write_capture(root: &Path, name: &str, bytes: &[u8], report: impl FnOnce(&str)) -> TestResult {
    use sha2::{Digest, Sha256};
    use std::io::Write as _;

    let mut file = std::fs::File::create_new(root.join(name))?;
    file.write_all(bytes)?;
    let digest: String = Sha256::digest(bytes).iter().map(|byte| format!("{byte:02x}")).collect();
    report(&format!("P04_CAPTURE_FILE name={name} sha256={digest}"));
    Ok(())
}

async fn send(
    client: &mut DevClientSession,
    action: u8,
    selection: u16,
    name: &str,
) -> TestResult<(Reply, GatedCommandResult)> {
    let (reply, result, frame) = send_live(client, action, selection).await?;
    let session = client.join_snapshot().game_session_id;
    capture(name, &frame_envelope(session.as_bytes(), &frame)?)?;
    Ok((reply, result))
}

pub(super) async fn send_live(
    client: &mut DevClientSession,
    action: u8,
    selection: u16,
) -> TestResult<(Reply, GatedCommandResult, Vec<u8>)> {
    let payload = encode_request(&Request {
        action,
        selection,
        race: String::new(),
    })
    .map_err(|error| format!("request encoder: {error:?}"))?;
    let (result, frame) = client
        .session_mut()
        .gated_command_with_frame(
            task_board::task_board::CAPABILITY_TASK_BOARD_V1,
            task_board::task_board::COMMAND_TYPE_TASK_BOARD,
            &payload,
        )
        .await?;
    if result.status != CommandStatus::Accepted {
        evidence(&format!(
            "P04_REFUSAL action={action} selection={selection} command_id={} server_sequence={} status={:?}",
            result.command_id, result.server_sequence, result.status,
        ));
        return Err(format!("task-board action={action} status={:?}", result.status).into());
    }
    let reply =
        decode_reply(&result.payload).map_err(|error| format!("reply decode: {error:?}"))?;
    if reply.refusal != 0 {
        evidence(&format!(
            "P04_REFUSAL action={action} selection={selection} command_id={} server_sequence={} refusal={}",
            result.command_id, result.server_sequence, reply.refusal,
        ));
    }
    Ok((reply, result, frame))
}

fn frame_envelope(session: &[u8; 16], frame: &[u8]) -> serde_json::Result<Vec<u8>> {
    serde_json::to_vec(&serde_json::json!({
        "game_session_id": uuid_text(session),
        "wire": frame,
    }))
}

async fn global_period(
    database: &mut sqlx::PgConnection,
    world: &[u8; 16],
) -> TestResult<u64> {
    // Global Weekly Tasks reset on Monday at 10:00 local server time.
    let period: i64 = sqlx::query_scalar(
        "SELECT (date_trunc('week', (clock_timestamp()
                    AT TIME ZONE 'Europe/Berlin') - interval '10 hours')::date
                    - DATE '1970-01-01')::bigint",
    )
    .fetch_one(&mut *database)
    .await?;
    let (epoch, legacy, published): (String, bool, i64) = sqlx::query_as(
        "SELECT active.reset_epoch::text, epoch.legacy_six_am, game_task_board_period(active.world_id)
         FROM game_world_reset_active active JOIN game_world_reset_epochs epoch USING(world_id, reset_epoch)
         WHERE active.world_id=encode($1,'hex')::uuid",
    )
    .bind(world.as_slice())
    .fetch_one(&mut *database)
    .await?;
    if legacy || published != period {
        return Err(format!("P04 published reset epoch={epoch} legacy={legacy} period={published}; expected period={period}").into());
    }
    for (instant, expected) in [
        ("2026-11-23 08:59:59+00", 20773),
        ("2026-11-23 09:00:00+00", 20780),
        ("2026-07-20 07:59:59+00", 20647),
        ("2026-07-20 08:00:00+00", 20654),
    ] {
        use sqlx::Connection as _;
        evidence(&format!("FIXTURE row=P04.client isolated_calendar_instant={instant}"));
        // Private historical inputs for the period function. The live World
        // assertion above reads the epoch published by node boot.
        let mut tx = database.begin().await?;
        let historical_world = "01934f10-7c02-7001-805b-3b1122334499";
        sqlx::query(
            "INSERT INTO game_world_reset_epochs
             (world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,
              frame_digest,calendar,calendar_revision,activated_at,reset_month)
             VALUES($1::uuid,0,$2,'map-1',$2,$2,$2,
                    'TIBIA_SERVER_SAVE_BERLIN_06',1,$3::text::timestamptz,'2026-11')",
        ).bind(historical_world).bind([9_u8; 32].as_slice()).bind(instant)
         .execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_world_reset_active VALUES($1::uuid,0)")
            .bind(historical_world).execute(&mut *tx).await?;
        let actual: i64 = sqlx::query_scalar("SELECT game_task_board_period($1::uuid)")
            .bind(historical_world).fetch_one(&mut *tx).await?;
        tx.rollback().await?;
        if actual != expected {
            return Err(format!("P04 production calendar at {instant}: expected {expected}, got {actual}").into());
        }
    }
    evidence(&format!("P04_ACTIVE_RESET epoch={epoch} legacy={legacy} period={published}"));
    Ok(u64::try_from(period)?)
}

pub(super) fn expected_shop() -> Vec<ShopOffer> {
    // Crystal 201189f8 data/scripts/lib/task_board_shop.lua:33–248 and the
    // approved portable grappling-hook substitution. Values are fixture data.
    [
        (0, 2, 1907, 0, 0, 100000),
        (1, 2, 1907, 0, 1, 35000),
        (2, 2, 1907, 0, 2, 35000),
        (3, 2, 1282, 0, 0, 100000),
        (4, 2, 1282, 0, 1, 35000),
        (5, 2, 1282, 0, 2, 35000),
        (6, 1, 1908, 0, 0, 145000),
        (7, 1, 1909, 0, 0, 145000),
        (8, 1, 1910, 0, 0, 145000),
        (9, 1, 1281, 0, 0, 145000),
        (10, 0, 36753, 0, 0, 135000),
        (11, 0, 31465, 0, 0, 75000),
        (12, 0, 32753, 0, 0, 80000),
        (13, 0, 32756, 0, 0, 80000),
        (14, 0, 36748, 0, 0, 80000),
        (15, 0, 36749, 0, 0, 50000),
        (16, 0, 32752, 0, 0, 15000),
        (17, 0, 32755, 0, 0, 15000),
        (18, 0, 32754, 0, 0, 3000),
        (19, 0, 32751, 0, 0, 3000),
        (20, 0, 32918, 0, 0, 37500),
        (21, 0, 32943, 0, 0, 37500),
        (22, 3, 32795, 32796, 0, 35000),
        (23, 4, 0, 0, 0, 100),
    ]
    .into_iter()
    .map(
        |(index, kind, primary, secondary, addon, price)| ShopOffer {
            index,
            kind,
            primary,
            secondary,
            addon,
            price,
            bought: false,
        },
    )
    .collect()
}

fn fresh_weekly() -> Weekly {
    Weekly {
        started: false,
        difficulty: 0,
        expanded: false,
        multiplier: 1,
        kill_experience: 0,
        delivery_experience: 0,
        pending_points: 0,
        pending_soulseals: 0,
        kills: Vec::new(),
        deliveries: Vec::new(),
    }
}

fn fresh_bounty() -> Bounty {
    Bounty {
        elite: false,
        state: 0,
        difficulty: 0,
        selected: 0,
        current: 0,
        rerolls: 0,
        daily_reroll_at: 0,
        daily_bounty_claimed_for_committed_reset: false,
        offers: Vec::new(),
        active: None,
        lists: (0..5)
            .map(|i| ListSlot {
                unlocked: i == 0,
                preferred: String::new(),
                unwanted: String::new(),
            })
            .collect(),
    }
}

const FRESH_TALISMAN: [TalismanPath; 4] = [TalismanPath {
    level: 0,
    bonus: 0,
    next_cost: 5,
}; 4];

fn verify_fresh_query(reply: &Reply, period: u64, shop: &[ShopOffer]) -> TestResult {
    if (
        reply.refusal,
        reply.period,
        reply.points,
        reply.bounty_points,
        reply.soulseals,
    ) != (0, period, 0, 0, 0)
        || reply.weekly != fresh_weekly()
        || reply.weekly_results.is_some()
        || reply.bounty != fresh_bounty()
        || reply.talisman != FRESH_TALISMAN
        || reply.shop != shop
    {
        return Err(format!(
            "unexpected fresh Task Board: expected period={period}; observed={reply:?}"
        )
        .into());
    }
    Ok(())
}

fn verify_start(before: &Reply, reply: &Reply, level: u32) -> TestResult {
    let mut baseline = reply.clone();
    baseline.weekly = before.weekly.clone();
    baseline.refusal = before.refusal;
    let week = &reply.weekly;
    let success = match level {
        399 => reply.refusal == 3 && week == &before.weekly,
        400 => {
            let Some((any, kills)) = week.kills.split_last() else {
                return Err("Master start omitted its kill assignments".into());
            };
            reply.refusal == 0
                && week.started
                && week.difficulty == 3
                && !week.expanded
                && week.multiplier == 1
                && (week.kill_experience, week.delivery_experience) == (797_603, 797_603)
                && (week.pending_points, week.pending_soulseals) == (0, 0)
                && (any.race.as_str(), any.required, any.current) == ("", 4000, 0)
                && kills.len() == 5
                && kills.iter().all(|task| {
                    !task.race.is_empty()
                        // Crystal 201189f8, ioweeklytasks.cpp:963-982 (Weekly, not Bounty).
                        && (300..=600).contains(&task.required)
                        && task.current == 0
                })
                && kills
                    .iter()
                    .map(|task| &task.race)
                    .collect::<std::collections::BTreeSet<_>>()
                    .len()
                    == 5
                && week.deliveries.len() == 6
                && week
                    .deliveries
                    .iter()
                    .all(|task| task.item != 0 && task.required > 0 && !task.delivered)
                && week
                    .deliveries
                    .iter()
                    .map(|task| task.item)
                    .collect::<std::collections::BTreeSet<_>>()
                    .len()
                    == 6
        }
        _ => false,
    };
    if !success || baseline != *before {
        return Err(format!("P04 live Master start at level {level}: {reply:?}").into());
    }
    Ok(())
}

type Release = (i32, bool, bool, Option<i64>, bool, bool);

const ACTIVE: Release = (2, true, true, None, true, true);

async fn release_snapshot(
    database: &mut sqlx::PgConnection,
    session: &[u8; 16],
    receipt_key: &[u8],
) -> TestResult<Release> {
    Ok(sqlx::query_as::<_, Release>(
        "SELECT s.session_state::int, s.current_transport_ref IS NOT NULL,
             s.control_loss_epoch IS NULL AND s.original_grace_deadline IS NULL,
             (SELECT (extract(epoch FROM pg_xact_commit_timestamp(r.xmin)) * 1000000)::bigint
              FROM game_durability_admission_lifecycle_receipts r WHERE r.operation_key=$2),
             EXISTS(SELECT 1 FROM game_durability_admission_character_guards c
                 WHERE c.character_id=s.character_id AND c.holder_game_session_id=s.game_session_id),
             EXISTS(SELECT 1 FROM game_durability_admission_account_guards a
                 WHERE a.account_id=s.account_id AND a.presence_character_id=s.character_id)
         FROM game_durability_reconnect_sessions s WHERE s.game_session_id=$1::uuid",
    )
    .bind(uuid_text(session))
    .bind(receipt_key)
    .fetch_one(database)
    .await?)
}

async fn logout_released(
    client: &mut DevClientSession,
    database: &mut sqlx::PgConnection,
) -> TestResult {
    let session = client.join_snapshot().game_session_id;
    let mut receipt_key = b"claim-lifecycle-v1".to_vec();
    receipt_key.extend_from_slice(session.as_bytes());
    receipt_key.push(1);
    let before = release_snapshot(database, session.as_bytes(), &receipt_key).await?;
    if before != ACTIVE {
        return Err(format!("P04 logout did not start with an active lease: {before:?}").into());
    }
    let url = required("NODE_BOOT_DATABASE_URL")?;
    super::harness_support::asserted_logout_with(client, &url, async |ack| {
        let log = std::fs::read_to_string(required("NODE_BOOT_LOGOUT_ACK_LOG")?)?;
        let acknowledged_at = logout_ack_write_time(
            &log,
            &uuid_text(session.as_bytes()),
            ack.command_id,
            ack.result_server_sequence,
        )?;
        let after = release_snapshot(database, session.as_bytes(), &receipt_key).await?;
        verify_release(after, acknowledged_at)
    })
    .await?;
    Ok(())
}

#[cfg(test)]
fn logout_ack_write_time(
    log: &str,
    session_id: &str,
    command_id: u64,
    sequence: u64,
) -> TestResult<i64> {
    let binding = format!(
        "event=qualification_logout_ack_write session_id={session_id} command_id={command_id} server_sequence={sequence} unix_us="
    );
    let mut matches = log.lines().filter_map(|line| {
        // The structured logger may insert a connection trace after the event name.
        let (_, fields) = line.split_once(" event=qualification_logout_ack_write ")?;
        let fields = fields
            .strip_prefix("trace=")
            .and_then(|rest| rest.split_once(' '))
            .map_or(fields, |(_, fields)| fields);
        let expected = binding.strip_prefix("event=qualification_logout_ack_write ")?;
        fields.strip_prefix(expected)?.split_once(' ')
    });
    let (at, proof) = matches
        .next()
        .ok_or("P04 missing bound server logout acknowledgement write marker")?;
    if matches.next().is_some() {
        return Err("P04 duplicate server logout acknowledgement write marker".into());
    }
    if proof.trim() != "commit_visible=true" {
        return Err("P04 logout commit was not visible before the acknowledgement write".into());
    }
    Ok(at.parse()?)
}

fn verify_release(after: Release, acknowledged_at: i64) -> TestResult {
    if !matches!(after, (3, false, true, Some(committed), false, false) if committed <= acknowledged_at)
    {
        return Err(format!(
            "P04 accepted logout without committed orderly release on first observation: {after:?}"
        )
        .into());
    }
    Ok(())
}

const PRODUCTION_MASTER_CREATURES: &str = include_str!("../../../../../content/quests/weekly-master-creatures.txt");

fn master_creature_keys(source: &str) -> std::collections::BTreeSet<String> {
    source.lines().filter(|line| !line.starts_with('#'))
        .map(str::to_owned)
        .collect()
}

fn verify_master_pool(expected: &std::collections::BTreeSet<String>, production: &str) -> TestResult {
    let actual = master_creature_keys(production);
    let rows = production.lines().filter(|line| !line.starts_with('#')).count();
    if rows != actual.len() || actual != *expected {
        return Err(format!(
            "P04 Master pool differs from Global; missing={:?} ineligible={:?}",
            expected.difference(&actual).collect::<Vec<_>>(),
            actual.difference(expected).collect::<Vec<_>>(),
        ).into());
    }
    Ok(())
}

struct MasterCatalogue {
    races: std::collections::BTreeSet<String>,
    amounts: std::collections::BTreeMap<u32, (u32, u32)>,
}

impl MasterCatalogue {
    fn load() -> TestResult<Self> {
        let races = master_creature_keys(include_str!("p04_master_creature_oracle.txt"));
        let amounts = delivery_oracle()?;
        Ok(Self { races, amounts })
    }

    fn verify(
        &self,
        week: &Weekly,
        available: &std::collections::BTreeMap<u32, u32>,
    ) -> TestResult {
        for kill in week.kills.iter().filter(|kill| !kill.race.is_empty()) {
            if !self.races.contains(&kill.race) {
                return Err(format!("P04 Master ineligible creature assignment: {kill:?}").into());
            }
        }
        for delivery in &week.deliveries {
            let expected = self.amounts.get(&delivery.item);
            let current = measured_delivery_count(available, delivery.item)?;
            if !expected.is_some_and(|&(min, max)| (min..=max).contains(&delivery.required))
                || delivery.current != current
            {
                return Err(format!("P04 Master delivery outside authored eligibility: {delivery:?}; expected amount={expected:?} carried={current}").into());
            }
        }
        Ok(())
    }
}

type DeliveryPool = std::collections::BTreeMap<u32, (u32, u32)>;

pub(super) fn delivery_oracle() -> TestResult<DeliveryPool> {
    include_str!("p04_master_delivery_oracle.txt")
        .lines()
        .filter(|line| !line.starts_with('#'))
        .map(|line| -> TestResult<_> {
            let mut fields = line.split(',');
            let mut number = || -> TestResult<u32> {
                Ok(fields
                    .next()
                    .ok_or("incomplete P04 delivery oracle")?
                    .parse()?)
            };
            Ok((number()?, (number()?, number()?)))
        })
        .collect()
}

fn production_delivery_pool() -> TestResult<DeliveryPool> {
    let mut pool = DeliveryPool::new();
    for item in oteryn_gameplay_quests::quest::task_board::full::DELIVERY_ITEMS {
        insert_delivery_range(
            &mut pool,
            u32::from(item.item_id),
            (*item.quantity.start(), *item.quantity.end()),
        )?;
    }
    Ok(pool)
}

fn insert_delivery_range(pool: &mut DeliveryPool, id: u32, range: (u32, u32)) -> TestResult {
    if pool.insert(id, range).is_some() {
        return Err(format!("P04 duplicate delivery pool entry: {id}").into());
    }
    Ok(())
}

fn verify_delivery_pool(expected: &DeliveryPool, actual: &DeliveryPool) -> TestResult {
    let missing_or_wrong: Vec<_> = expected
        .iter()
        .filter(|(id, range)| actual.get(id) != Some(*range))
        .collect();
    let extra: Vec<_> = actual
        .keys()
        .filter(|id| !expected.contains_key(id))
        .collect();
    if !missing_or_wrong.is_empty() || !extra.is_empty() {
        return Err(format!("P04 Master delivery pool mismatch missing_or_wrong={missing_or_wrong:?} extra={extra:?}").into());
    }
    Ok(())
}

pub(super) type Custody = Vec<(String, Option<String>, String, String, String, i64, i16)>;

pub(super) async fn durable_carried(
    database: &mut sqlx::PgConnection,
    character: &[u8; 16],
) -> TestResult<Custody> {
    let rows = sqlx::query_as(
        "WITH RECURSIVE tree(item, parent, slot, depth) AS (
             SELECT item_instance_id, NULL::uuid, '0'::text, 0
               FROM game_item_container_slots WHERE character_id=$1::uuid
             UNION ALL
             SELECT e.item_instance_id, e.parent_item_instance_id, e.placement_ordinal::text, t.depth+1
               FROM tree t JOIN (
                 SELECT item_instance_id,parent_item_instance_id,placement_ordinal
                   FROM game_item_container_entries WHERE character_id=$1::uuid
                 UNION ALL
                 SELECT item_instance_id,parent_item_instance_id,placement_ordinal FROM game_item_nested_entries
               ) e ON e.parent_item_instance_id=t.item WHERE t.depth < 9
         ), carried AS (
             SELECT * FROM tree
             UNION ALL
             SELECT item_instance_id,NULL::uuid,slot::text,0
               FROM game_character_equipment_slots WHERE character_id=$1::uuid
         )
         SELECT c.item::text,c.parent::text,c.slot,i.definition_production_key,
                i.definition_revision_ref,i.quantity::bigint,i.lifecycle::smallint
           FROM carried c JOIN game_item_instances i ON i.item_instance_id=c.item
          ORDER BY c.item,c.parent,c.slot LIMIT 510",
    )
    .bind(uuid_text(character))
    .fetch_all(database)
    .await?;
    if rows.is_empty() || rows.len() >= 510 {
        return Err("P04 durable starter inventory is absent or exceeded the read bound".into());
    }
    Ok(rows)
}

fn verify_durable_carried(before: &Custody, after: &Custody) -> TestResult {
    if before != after {
        return Err("P04 Master start changed durable carried inventory".into());
    }
    Ok(())
}

async fn capture_master_assignments(
    database: &mut sqlx::PgConnection,
    character: &[u8; 16],
    session: &[u8; 16],
    command_id: u64,
    available: &std::collections::BTreeMap<u32, u32>,
    week: &Weekly,
) -> TestResult {
    let persisted: serde_json::Value = sqlx::query_scalar(
        "SELECT body->'weekly' FROM game_character_task_boards
         WHERE character_id=$1::uuid AND cause_id=$2::uuid AND cause_ordinal=$3::text::numeric",
    )
    .bind(uuid_text(character))
    .bind(uuid_text(session))
    .bind(command_id.to_string())
    .fetch_one(database)
    .await?;
    let persisted: oteryn_gameplay_quests::quest::task_board::full::WeeklyBoard =
        serde_json::from_value(persisted)?;
    let mut kills = persisted
        .kills
        .iter()
        .map(|task| (&*task.race, task.required, task.current))
        .collect::<Vec<_>>();
    kills.push(("", persisted.any_required, persisted.any_kills));
    let deliveries = persisted
        .deliveries
        .iter()
        .map(|task| {
            let item = u32::from(task.item_id);
            Ok((
                item,
                task.required,
                measured_delivery_count(available, item)?,
                task.delivered,
            ))
        })
        .collect::<TestResult<Vec<_>>>()?;
    let expected = serde_json::json!([kills, deliveries]);
    let actual = serde_json::json!([
        week.kills
            .iter()
            .map(|task| (&task.race, task.required, task.current))
            .collect::<Vec<_>>(),
        week.deliveries
            .iter()
            .map(|task| (task.item, task.required, task.current, task.delivered))
            .collect::<Vec<_>>(),
    ]);
    if actual != expected {
        return Err(format!(
            "P04 wire assignments differ from the committed board: {actual} vs {expected}"
        )
        .into());
    }
    capture(
        "p04-master-assignments.json",
        &serde_json::to_vec(&expected)?,
    )
}

pub(super) async fn durable_board(
    database: &mut sqlx::PgConnection,
    character: &[u8; 16],
) -> TestResult<Option<serde_json::Value>> {
    Ok(sqlx::query_scalar(
        "SELECT body FROM game_character_task_boards WHERE character_id=$1::uuid",
    )
    .bind(uuid_text(character))
    .fetch_optional(database)
    .await?)
}

fn verify_unchanged_board(
    before: &Option<serde_json::Value>,
    after: &Option<serde_json::Value>,
) -> TestResult {
    if before != after {
        return Err("P04 board fields changed during refusal, logout or readmission".into());
    }
    Ok(())
}

async fn durable_experience(
    database: &mut sqlx::PgConnection,
    character: &[u8; 16],
) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT total_experience FROM game_character_progression_state WHERE character_id=$1::uuid",
    )
    .bind(uuid_text(character))
    .fetch_one(database)
    .await?)
}

fn verify_experience(before: i64, after: i64) -> TestResult {
    if before != after {
        return Err(
            format!("P04 StartWeekly changed actual experience from {before} to {after}").into(),
        );
    }
    Ok(())
}

fn durable_delivery_amounts(custody: &Custody) -> TestResult<std::collections::BTreeMap<u32, u32>> {
    let mut amounts = std::collections::BTreeMap::<u32, u32>::new();
    for (_, _, _, key, _, quantity, _) in custody {
        if let Some(id) = key.strip_prefix("oteryn:item.tibia.i") {
            let total = amounts.entry(id.parse()?).or_default();
            *total = total
                .checked_add(u32::try_from(*quantity)?)
                .ok_or("P04 durable inventory quantity overflow")?;
        }
    }
    Ok(amounts)
}

// Count every eligible item against the complete custody snapshot. The sum of
// zero matching rows is a measured zero. A missing measurement is an error.
fn measure_master_deliveries(pool: &DeliveryPool, custody: &Custody) -> TestResult<std::collections::BTreeMap<u32, u32>> {
    let carried = durable_delivery_amounts(custody)?;
    Ok(pool.keys().map(|&item| {
        (item, carried.get(&item).into_iter().copied().sum())
    }).collect())
}

fn measured_delivery_count(available: &std::collections::BTreeMap<u32, u32>, item: u32) -> TestResult<u32> {
    available.get(&item).copied()
        .ok_or_else(|| format!("P04 Master delivery item {item} has no custody measurement").into())
}

fn seeded_carried(client: &DevClientSession) -> TestResult<std::collections::BTreeMap<u32, u32>> {
    let inventory = client.inventory().ok_or("P04 seed inventory absent")?;
    let index = provisioning::item_index()?;
    let mut amounts = std::collections::BTreeMap::<u32, u32>::new();
    // Fresh accounts enter with a starter backpack and no prior stash, depot or nested bags.
    for item in inventory
        .entries
        .iter()
        .chain(inventory.main_backpack.iter())
        .chain(inventory.equipment.iter().map(|slot| &slot.item))
    {
        let (key, _) = index
            .definition_at(item.item_definition_ref)
            .ok_or("P04 carried reference absent")?;
        if let Some(id) = key.strip_prefix("oteryn:item.tibia.i") {
            let total = amounts.entry(id.parse()?).or_default();
            *total = total
                .checked_add(item.count.get())
                .ok_or("P04 inventory quantity overflow")?;
        }
    }
    Ok(amounts)
}

fn verify_delivery_availability(before: &Reply, after: &Reply, item: u32, count: u32) -> TestResult {
    let mut expected = before.clone();
    let assignment = expected.weekly.deliveries.iter_mut()
        .find(|assignment| assignment.item == item && assignment.current == 0)
        .ok_or("P04 availability fixture requires a zero-count assigned item")?;
    assignment.current = count;
    if *after != expected {
        return Err(format!("P04 availability query did not expose count {count} for item {item}: {:?}", after.weekly.deliveries).into());
    }
    Ok(())
}

async fn stash_quantity(
    database: &mut sqlx::PgConnection,
    scope: &SeamClients<'_>,
    item: u32,
) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT COALESCE(sum(quantity),0)::bigint FROM game_character_stash_balances
          WHERE character_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid
            AND definition_key=$3",
    )
    .bind(scope.characters[0].as_slice())
    .bind(scope.world.as_slice())
    .bind(format!("oteryn:item.tibia.i{item}"))
    .fetch_one(database)
    .await?)
}

type StashCustody = Vec<(String, String, i64, String)>;

async fn durable_stash(
    database: &mut sqlx::PgConnection,
    scope: &SeamClients<'_>,
) -> TestResult<StashCustody> {
    Ok(sqlx::query_as(
        "SELECT definition_key, definition_revision, quantity, last_entry_id::text
           FROM game_character_stash_balances
          WHERE character_id=$1::uuid AND world_id=$2::uuid
          ORDER BY definition_key, definition_revision",
    )
    .bind(uuid_text(&scope.characters[0]))
    .bind(uuid_text(&scope.world))
    .fetch_all(database)
    .await?)
}

fn verify_unchanged_stash(before: &StashCustody, after: &StashCustody) -> TestResult {
    if before != after {
        return Err("P04 Query changed unrelated Stash custody".into());
    }
    Ok(())
}

async fn stash_command(
    client: &mut DevClientSession,
    action: oteryn_protocol_oteryn::stash::StashAction,
) -> TestResult<oteryn_protocol_oteryn::stash::StashReply> {
    use oteryn_protocol_oteryn::stash;
    let payload = stash::encode_stash_intent(stash::StashIntent { page: 0, action })
        .map_err(|error| format!("P04 Stash encoder: {error:?}"))?;
    let result = client
        .session_mut()
        .gated_command(stash::CAPABILITY_STASH_V1, stash::COMMAND_TYPE_STASH_INTENT, &payload)
        .await?;
    if result.status != CommandStatus::Accepted {
        return Err(format!("P04 Stash transport status {:?}", result.status).into());
    }
    stash::decode_stash_reply(&result.payload)
        .map_err(|error| format!("P04 Stash decoder: {error:?}").into())
}

async fn observe_depot_then_market_inbox(
    client: &mut DevClientSession,
    database: &mut sqlx::PgConnection,
    scope: &SeamClients<'_>,
    board: &Reply,
    item: u32,
    entry: oteryn_protocol_oteryn::item_view::ItemEntry,
) -> TestResult<oteryn_protocol_oteryn::item_view::ItemHandle> {
    use oteryn_protocol_oteryn::{depot, depot_search, market::MarketRequest};
    use super::full_row_e06::{bank_balance, command as market};
    use super::full_row_e08::depot_intent;

    let opened = depot_intent(client, depot::DepotIntent {
        town: None, box_number: 1, page: 0, action: depot::DepotAction::Browse,
    }).await?;
    if opened.outcome != depot::DepotOutcome::Opened || opened.total != 0 || !opened.entries.is_empty() {
        return Err(format!("P04 initial Depot box was not empty: {opened:?}").into());
    }
    let town = opened.town.ok_or("P04 Depot browse omitted its town")?;
    let moved = depot_intent(client, depot::DepotIntent {
        town: Some(town), box_number: 1, page: 0, action: depot::DepotAction::Deposit(entry.handle),
    }).await?;
    if moved.outcome != depot::DepotOutcome::Moved || moved.town != Some(town) {
        return Err(format!("P04 Depot deposit refused: {moved:?}").into());
    }

    let character = uuid_text(&scope.characters[0]);
    let world = uuid_text(&scope.world);
    let key = format!("oteryn:item.tibia.i{item}");
    let locations: Vec<(String, i64)> = sqlx::query_as(
        "SELECT d.item_instance_id::text, i.quantity FROM game_item_character_depot_locations d
         JOIN game_item_instances i USING(item_instance_id)
         WHERE d.character_id=$1::uuid AND d.world_id=$2::uuid
           AND d.town_id=$3 AND d.box_number=1 AND i.definition_production_key=$4
         LIMIT 2",
    ).bind(&character).bind(&world).bind(i32::from(town)).bind(&key)
     .fetch_all(&mut *database).await?;
    let [(instance, 1)] = locations.as_slice() else {
        return Err(format!("P04 expected one assigned item in Depot: {locations:?}").into());
    };
    if stash_quantity(database, scope, item).await? != 0
        || durable_delivery_amounts(&durable_carried(database, &scope.characters[0]).await?)?
            .contains_key(&item)
    {
        return Err("P04 Depot case still has assigned items in carried inventory or Stash".into());
    }
    let stored = super::full_row_e09::depot_search(client, item).await?;
    if !matches!(stored.results.as_slice(), [row] if row.depot == 1 && row.stash == 0 && row.inbox == 0) {
        return Err(format!("P04 Depot-only source counts were wrong: {stored:?}").into());
    }
    let (depot_board, depot_frame, depot_wire) = send_live(client, 4, 0).await?;
    verify_delivery_availability(board, &depot_board, item, 1)?;
    evidence(&format!("P04_DELIVERY_DEPOT_ONLY item={item} instance={instance} current=1 command_id={} server_sequence={}", depot_frame.command_id, depot_frame.server_sequence));

    let offer = market(client, MarketRequest {
        action: 6, definition: entry.item_definition_ref.get(), offer: [0; 16],
        amount: 1, price: 1, anonymous: false, page: 0,
    }).await?;
    if offer.code != 1 || offer.action != 6 || offer.offer == [0; 16] {
        return Err(format!("P04 Market sell offer refused: {offer:?}").into());
    }
    let cancelled = market(client, MarketRequest {
        action: 7, definition: 0, offer: offer.offer, amount: 0, price: 0, anonymous: false, page: 0,
    }).await?;
    if cancelled.code != 1 || cancelled.action != 7 || cancelled.offer != offer.offer
        || bank_balance(scope, 0).await? != 0
    {
        return Err(format!("P04 Market cancel or exact 20-gold fee disagreed: {cancelled:?}").into());
    }
    let market_origin: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM game_item_character_inbox_locations l
         JOIN game_character_inbox_deliveries d USING(item_instance_id,world_id,character_id,ordinal)
         JOIN game_market_settlements s ON s.transaction_id::text=d.cause_ref
         JOIN game_item_instances i USING(item_instance_id)
         WHERE l.item_instance_id=$1::uuid AND l.character_id=$2::uuid
           AND l.world_id=$3::uuid AND d.cause_kind='MARKET' AND s.offer_id=$4::uuid
           AND i.quantity=1 AND i.definition_production_key=$5)",
    ).bind(instance).bind(&character).bind(&world).bind(uuid_text(&offer.offer)).bind(&key)
     .fetch_one(&mut *database).await?;
    let stored = super::full_row_e09::depot_search(client, item).await?;
    if !market_origin || !matches!(stored.results.as_slice(), [row] if row.depot == 0 && row.stash == 0 && row.inbox == 1)
        || durable_delivery_amounts(&durable_carried(database, &scope.characters[0]).await?)?
            .contains_key(&item)
    {
        return Err(format!("P04 exact sold item was not held only in Market Inbox: {stored:?}").into());
    }
    let (inbox_board, inbox_frame, inbox_wire) = send_live(client, 4, 0).await?;
    verify_delivery_availability(board, &inbox_board, item, 0)?;
    evidence(&format!("P04_DELIVERY_MARKET_INBOX_ONLY item={item} instance={instance} current=0 command_id={} server_sequence={}", inbox_frame.command_id, inbox_frame.server_sequence));

    let session = client.join_snapshot().game_session_id;
    capture("p04-master-depot-inbox.json", &serde_json::to_vec(&[
        (depot_frame.command_id, depot_frame.server_sequence,
            serde_json::from_slice::<serde_json::Value>(&frame_envelope(session.as_bytes(), &depot_wire)?)?),
        (inbox_frame.command_id, inbox_frame.server_sequence,
            serde_json::from_slice::<serde_json::Value>(&frame_envelope(session.as_bytes(), &inbox_wire)?)?),
    ])?)?;

    let payload = depot_search::encode_request(depot_search::Request::Retrieve { client_id: item, all: false })
        .map_err(|error| format!("P04 Inbox retrieval input: {error:?}"))?;
    let result = client.session_mut().gated_command(
        depot_search::CAPABILITY_DEPOT_SEARCH_V1, depot_search::COMMAND_TYPE_DEPOT_SEARCH, &payload,
    ).await?;
    let reply = depot_search::decode_reply(&result.payload)
        .map_err(|error| format!("P04 Inbox retrieval reply: {error:?}"))?;
    if result.status != CommandStatus::Accepted || reply.outcome != depot_search::Outcome::Retrieved
        || reply.retrieved != 1
    {
        return Err(format!("P04 Inbox retrieval refused: {result:?} {reply:?}").into());
    }
    let carried = durable_carried(database, &scope.characters[0]).await?;
    if !carried.iter().any(|row| &row.0 == instance && row.3 == key && row.5 == 1) {
        return Err("P04 retrieved item did not preserve the exact sold item identity".into());
    }
    client.inventory().and_then(|inventory| inventory.entries.iter().find(|item|
        item.item_definition_ref == entry.item_definition_ref && item.count.get() == 1
    )).map(|item| item.handle).ok_or_else(|| "P04 retrieved Inbox item absent from first inventory read".into())
}

async fn observe_positive_delivery(
    mut client: DevClientSession,
    database: &mut sqlx::PgConnection,
    scope: &SeamClients<'_>,
    board: &Reply,
) -> TestResult<String> {
    use crate::content::ReferenceItemField::Known;
    use crate::content::native_gameplay::ItemProfilesDocument;
    use oteryn_protocol_oteryn::stash;

    let source = native_input()?.item_profiles.as_ref().ok_or("P04 Item profiles missing")?;
    let profiles: ItemProfilesDocument = serde_json::from_slice(&source.bytes)?;
    let item = board.weekly.deliveries.iter()
        .filter(|assignment| assignment.current == 0 && assignment.required > 1)
        .find(|assignment| {
            let key = format!("oteryn:item.tibia.i{}", assignment.item);
            profiles.records.iter().any(|profile| {
                profile.production_definition.production_key == key
                    && matches!(&profile.semantics.trade_restrictions, Known(trade) if trade.marketable == Known(true))
                    && !matches!(&profile.semantics.container, Known(_))
            })
        })
        .ok_or("P04 positive availability needs a stashable unfulfilled assignment")?.item;
    let character = &scope.characters[0];
    let carried = durable_carried(database, character).await?;
    if stash_quantity(database, scope, item).await? != 0
        || durable_delivery_amounts(&carried)?.contains_key(&item)
    {
        return Err("P04 availability fixture item already in custody".into());
    }

    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let metadata = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(bytes, &pin, WorldId::decode(&scope.world)?, ChannelId::decode(&scope.channel)?)?;
    let banker = metadata.npcs.npcs.iter().find(|npc| npc.key == "oteryn:npc.naji")
        .ok_or("P04 Market fee requires the authored Thais banker Naji")?;
    let session = client.join_snapshot().game_session_id;
    for profile in ["premium", "item-3031-20"] {
        evidence(&format!("FIXTURE row=P04.client profile={profile} purpose=market-inbox-precondition"));
        request_fixture_control_at("NODE_BOOT_CONTROL_SOCKET", uuid_text(session.as_bytes()),
            "--profile", profile.to_owned()).await?;
    }
    evidence(&format!("FIXTURE row=P04.client item={item} quantity=1 phase=carried"));
    let session = client.join_snapshot().game_session_id;
    request_fixture_control_at(
        "NODE_BOOT_CONTROL_SOCKET",
        uuid_text(session.as_bytes()),
        "--profile",
        format!("item-{item}-1"),
    ).await?;
    logout_released(&mut client, database).await?;
    drop(client);
    let mut client = connect_character_once(scope, 0x28, 0).await?;
    let stow_session = client.join_snapshot().game_session_id;
    if stow_session == session {
        return Err("P04 stash preparation reused the mint session".into());
    }
    let bank_actor = super::client_row_e02::approach(&mut client, world, banker).await?;
    if !client.world_entities().and_then(|entities| entities.get(&bank_actor))
        .is_some_and(|actor| actor.display_name.is_some_and(|name| name.as_str() == Ok("Naji")))
    {
        return Err("P04 Bank fixture did not bind the live Naji actor".into());
    }
    super::client_row_e01::talk(&mut client, bank_actor, "hi", None).await?;
    let quote = super::client_row_e01::talk(&mut client, bank_actor, "deposit 20 gold", None).await?;
    if !quote.lines.iter().any(|line| line == "Do you want to deposit 20 gold?") {
        return Err(format!("P04 exact Market fee deposit quote absent: {quote:?}").into());
    }
    super::client_row_e01::talk(&mut client, bank_actor, "yes", None).await?;
    if super::full_row_e06::bank_balance(scope, 0).await? != 20 {
        return Err("P04 Market fee fixture did not fund exactly 20 bank gold".into());
    }
    let path = route(world, tile(client.world_spatial().actor_position)?, |at| near_locker(world, at))
        .ok_or("P04 no route to an authored Stash locker")?;
    evidence(&format!("P04_STASH_ROUTE steps={}", path.len()));
    for direction in path {
        // Pace each step before sending its single asserted request.
        client.service_liveness(Duration::from_secs(1)).await?;
        super::harness_support::route_step(&mut client, world, direction).await?;
        verdict::Harness::global().progress("p04-stash-step");
    }

    let item_ref = provisioning::item_reference(&provisioning::item_index()?, item)?;
    let entry = client.inventory()
        .and_then(|inventory| inventory.entries.iter().find(|entry| entry.item_definition_ref == item_ref))
        .copied().ok_or("P04 provisioned item missing from the reloaded backpack projection")?;
    if entry.count.get() != 1
        || durable_delivery_amounts(&durable_carried(database, character).await?)?.get(&item) != Some(&1)
    {
        return Err("P04 availability fixture did not provision exactly one carried item".into());
    }
    if stash_quantity(database, scope, item).await? != 0 {
        return Err("P04 carried-only check found the item in Stash".into());
    }
    let (carried_board, carried_frame) = send(&mut client, 4, 0, "p04-master-carried.json").await?;
    verify_delivery_availability(board, &carried_board, item, 1)?;
    evidence(&format!("P04_DELIVERY_CARRIED item={item} carried=1 stash=0 current=1 sequence={}", carried_frame.server_sequence));
    let handle = observe_depot_then_market_inbox(&mut client, database, scope, board, item, entry).await?;
    let opened = stash_command(&mut client, stash::StashAction::Browse).await?;
    if opened.outcome != stash::StashOutcome::Opened || opened.page != 0
        || opened.has_more || !opened.rows.is_empty()
    {
        return Err(format!("P04 Stash did not open as empty: {opened:?}").into());
    }
    let reply = stash_command(&mut client, stash::StashAction::Stow(handle)).await?;
    if (reply.outcome, reply.stowed_quantity) != (stash::StashOutcome::Committed, 1)
        || stash_quantity(database, scope, item).await? != 1
    {
        return Err(format!("P04 Stash stow did not durably move one item {item}: {reply:?}").into());
    }
    verify_durable_carried(&carried, &durable_carried(database, character).await?)?;
    evidence(&format!("FIXTURE row=P04.client item={item} quantity=1 phase=second_stow"));
    // This is a new admission relative to the original mint.
    request_fixture_control_at("NODE_BOOT_CONTROL_SOCKET", uuid_text(stow_session.as_bytes()),
        "--profile", format!("item-{item}-1")).await?;
    logout_released(&mut client, database).await?;
    drop(client);
    let mut second = connect_character_once(scope, 0x2a, 0).await?;
    let entry = second.inventory().and_then(|inventory| inventory.entries.iter()
        .find(|entry| entry.item_definition_ref == item_ref && entry.count.get() == 1))
        .ok_or("P04 second carried unit absent")?;
    let handle = entry.handle;
    let opened = stash_command(&mut second, stash::StashAction::Browse).await?;
    if opened.outcome != stash::StashOutcome::Opened || stash_quantity(database, scope, item).await? != 1 {
        return Err("P04 second Stash operation lacks its one-unit precondition".into());
    }
    let reply = stash_command(&mut second, stash::StashAction::Stow(handle)).await?;
    if (reply.outcome, reply.stowed_quantity) != (stash::StashOutcome::Committed, 1)
        || stash_quantity(database, scope, item).await? != 2
    {
        return Err("P04 second stow did not leave exactly two in Stash".into());
    }
    let second_session = second.join_snapshot().game_session_id;
    logout_released(&mut second, database).await?;
    drop(second);
    let mut fresh = connect_character_once(scope, 0x27, 0).await?;
    let fresh_session = fresh.join_snapshot().game_session_id;
    if fresh_session == session || fresh_session == stow_session || fresh_session == second_session || stash_quantity(database, scope, item).await? != 2 {
        return Err("P04 Stash amount did not survive distinct readmission".into());
    }
    verify_durable_carried(&carried, &durable_carried(database, character).await?)?;
    let stash_before_query = durable_stash(database, scope).await?;
    let board_before_query = durable_board(database, character).await?;
    let experience_before_query = durable_experience(database, character).await?;
    fresh.take_events();
    let (after, frame) = send(&mut fresh, 4, 0, "p04-master-availability.json").await?;
    verify_delivery_availability(board, &after, item, 2)?;
    verify_durable_carried(&carried, &durable_carried(database, character).await?)?;
    verify_unchanged_stash(&stash_before_query, &durable_stash(database, scope).await?)?;
    verify_unchanged_board(&board_before_query, &durable_board(database, character).await?)?;
    verify_experience(experience_before_query, durable_experience(database, character).await?)?;
    verify_query_custody_events(fresh.take_events())?;
    let maximum = *delivery_oracle()?.get(&item).map(|(_, maximum)| maximum)
        .ok_or("P04 mixed delivery item has no authored maximum")?;
    evidence(&format!("FIXTURE row=P04.client item={item} quantity={maximum} phase=mixed"));
    request_fixture_control_at("NODE_BOOT_CONTROL_SOCKET", uuid_text(fresh_session.as_bytes()),
        "--profile", format!("p04-max-item-{item_ref}")).await?;
    let mixed_carried = durable_carried(database, character).await?;
    if stash_quantity(database, scope, item).await? != 2
        || durable_delivery_amounts(&mixed_carried)?.get(&item) != Some(&maximum)
    {
        return Err("P04 mixed delivery custody does not match its fixture".into());
    }
    let mixed_stash = stash_before_query;
    let mixed_experience = experience_before_query;
    let mixed_durable_board = board_before_query;
    verify_unchanged_stash(&mixed_stash, &durable_stash(database, scope).await?)?;
    verify_unchanged_board(&mixed_durable_board, &durable_board(database, character).await?)?;
    verify_experience(mixed_experience, durable_experience(database, character).await?)?;
    let (mixed_board, mixed_frame) = send(&mut fresh, 4, 0, "p04-master-mixed.json").await?;
    verify_delivery_availability(board, &mixed_board, item, maximum + 2)?;
    logout_released(&mut fresh, database).await?;
    verify_durable_carried(&mixed_carried, &durable_carried(database, character).await?)?;
    if durable_stash(database, scope).await? != mixed_stash
        || durable_board(database, character).await? != mixed_durable_board
    {
        return Err("P04 mixed Query changed durable Stash custody or Task Board".into());
    }
    verify_experience(mixed_experience, durable_experience(database, character).await?)?;
    verify_query_custody_events(fresh.take_events())?;
    drop(fresh);
    let mut relog = connect_character_once(scope, 0x27, 0).await?;
    if relog.join_snapshot().game_session_id == fresh_session {
        return Err("P04 mixed custody readmission reused the query session".into());
    }
    // Admission can publish inventory. Start the read-only interval after admission.
    relog.take_events();
    let (persisted, _, _) = send_live(&mut relog, 4, 0).await?;
    verify_delivery_availability(board, &persisted, item, maximum + 2)?;
    logout_released(&mut relog, database).await?;
    verify_query_custody_events(relog.take_events())?;
    verify_durable_carried(&mixed_carried, &durable_carried(database, character).await?)?;
    if durable_stash(database, scope).await? != mixed_stash
        || durable_board(database, character).await? != mixed_durable_board
    {
        return Err("P04 mixed Stash custody or Task Board changed after readmission".into());
    }
    verify_experience(mixed_experience, durable_experience(database, character).await?)?;
    evidence(&format!("P04_DELIVERY_MIXED item={item} carried={maximum} stash=2 current={}", maximum + 2));
    evidence(&format!("P04_DELIVERY_AVAILABILITY item={item} stash=2 carried=0 after_relog=2"));
    Ok(format!("{},{},{},{item};carried={},{},{};mixed={},{},{},{maximum}", uuid_text(fresh_session.as_bytes()), frame.command_id, frame.server_sequence, uuid_text(stow_session.as_bytes()), carried_frame.command_id, carried_frame.server_sequence, uuid_text(fresh_session.as_bytes()), mixed_frame.command_id, mixed_frame.server_sequence))
}

fn verify_query_custody_events(events: Vec<SessionEvent>) -> TestResult {
    for event in events {
        if matches!(event, SessionEvent::Inventory(_) | SessionEvent::OpenContainer(_)
            | SessionEvent::ContainerViews(_) | SessionEvent::AchievementEarned(_))
        {
            return Err(format!("P04 mixed Query published a collateral change: {event:?}").into());
        }
    }
    Ok(())
}

fn verify_locked_difficulty(started: &Reply, refused: &Reply) -> TestResult {
    let mut expected = started.clone();
    expected.refusal = 2;
    if *refused != expected {
        return Err("P04 changing Weekly difficulty must refuse with WrongState and preserve the board".into());
    }
    Ok(())
}

struct Boundary {
    level: u32,
    account: &'static str,
    profile: &'static str,
    files: [&'static str; 3],
}

async fn admission_weight(
    database: &mut sqlx::PgConnection,
    character: &[u8; 16],
) -> TestResult<u64> {
    use crate::content::{ReferenceItemField::Known, native_gameplay::ItemProfilesDocument};

    let source = native_input()?.item_profiles.as_ref().ok_or("P04 Item profiles missing")?;
    let profiles: ItemProfilesDocument = serde_json::from_slice(&source.bytes)?;
    let weights: std::collections::BTreeMap<_, _> = profiles.records.iter().filter_map(|profile| {
        let Known(physical) = &profile.semantics.physical else { return None };
        let Known(weight) = physical.weight else { return None };
        let definition = &profile.production_definition;
        Some(((definition.production_key.as_str(), definition.revision_ref.as_str()), weight))
    }).collect();
    let has_pouch_contents: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM game_item_character_inbox_locations p
         JOIN game_item_instances i USING(item_instance_id)
         JOIN game_item_nested_entries n ON n.parent_item_instance_id=p.item_instance_id
         WHERE p.character_id=$1::uuid AND i.definition_production_key='oteryn:item.tibia.i23721')",
    ).bind(uuid_text(character)).fetch_one(&mut *database).await?;
    if has_pouch_contents {
        return Err("P04 admission expected an empty coin pouch".into());
    }
    durable_carried(database, character).await?.iter().try_fold(
        0u64,
        |total, (_, _, _, key, revision, quantity, _)| {
            let unit = weights.get(&(key.as_str(), revision.as_str()))
                .ok_or_else(|| format!("P04 missing qualified weight for {key}/{revision}"))?;
            let weight = u64::from(*unit).checked_mul(u64::try_from(*quantity)?)
                .ok_or("P04 item weight overflow")?;
            total.checked_add(weight).ok_or_else(|| "P04 carried weight overflow".into())
        },
    )
}

async fn verify_boundary_transcript(
    request: oteryn_dev_client::JoinRequest<'_>,
    wire: oteryn_dev_client::WireCapture,
    session_id: [u8; 16],
    snapshot_sequence: u64,
    capabilities: &[u32],
    // The admitted level and the carried weight at admission.
    (level, carried): (u32, u64),
    commands: &[(oteryn_dev_client::client_ui::task_board::FullIntent, &GatedCommandResult)],
) -> TestResult {
    use oteryn_dev_client::{client_runtime::raw_feature, client_ui::task_board as ui};
    use oteryn_protocol_oteryn::inventory_capacity::{CAPABILITY_INVENTORY_CAPACITY_V1, InventoryCapacity};

    let oteryn_dev_client::WireBytes {
        server,
        client: outgoing,
    } = wire.take().await?;
    if !capabilities.contains(&CAPABILITY_INVENTORY_CAPACITY_V1) {
        return Err("P04 admission did not negotiate inventory capacity".into());
    }
    // Global Formulae: Sorcerer gains 10 oz per level. The accepted common-base
    // profile starts at 600 oz at level 1. Capacity wire units are centi-ounces.
    let total = (590 + 10 * u64::from(level)) * 100;
    let committed = InventoryCapacity::from_carried(total, carried).ok_or("P04 capacity out of range")?;
    let mut capacity = super::harness_support::CapacityAssertions::new(
        capabilities, committed, carried, snapshot_sequence.checked_add(1).ok_or("P04 sequence overflow")?,
    )?;
    let mut frames = server.as_slice();
    while !frames.is_empty() {
        let bytes = oteryn_dev_client::native_session::read_frame(&mut frames).await?;
        let envelope = decode_wire_envelope(&bytes)?;
        if envelope.message_type() == MessageType::StateDelta {
            capacity.observe_delta(
                oteryn_protocol_oteryn::decode_state_delta(envelope.payload())?,
                envelope.server_sequence(),
                &mut None,
            )?;
        }
    }
    capacity.require_publication()?;

    super::harness_support::replay_production_path(
        &server,
        &outgoing,
        oteryn_dev_client::native_session::Admission {
            appearance_items: None,
            schema_revision: request.schema_revision,
            character_id: request.character_id,
            admission_material: request.admission_material,
            client_build_id: request.client_build_id,
            supported_capabilities: oteryn_dev_client::CLIENT_SUPPORTED_CAPABILITIES,
            deadline: request.deadline,
        },
        async |session| {
            if session.join_snapshot().game_session_id.as_bytes() != &session_id {
                return Err("P04 replay admitted a different session".into());
            }
            let tab = oteryn_protocol_oteryn::cyclopedia_character::CharacterTab::GeneralStats as u8;
            let stats = session.gated_command(
                oteryn_protocol_oteryn::cyclopedia_character::CAPABILITY_CYCLOPEDIA_CHARACTER_V1,
                oteryn_protocol_oteryn::cyclopedia_character::COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB,
                &[tab, 0, 0, 50],
            ).await?;
            if stats.status != CommandStatus::Accepted
                || stats.payload.first() != Some(&tab)
                || stats.payload.get(9..13) != Some(level.to_le_bytes().as_slice())
            {
                return Err("P04 replay GeneralStats differs from the admitted level".into());
            }
            let mut panel = ui::TaskBoardPanel { open: true, ..Default::default() };
            panel.selected = session.selected_capabilities().contains(
                &task_board::task_board::CAPABILITY_TASK_BOARD_V1,
            );
            for (intent, expected) in commands {
                if matches!(intent, ui::FullIntent::StartWeekly(3)) {
                    let click = ui::weekly_start_click(&panel, Some(level), 3);
                    if (level == 399 && click.is_some())
                        || (level == 400 && click != Some(ui::FullIntent::StartWeekly(3)))
                    {
                        return Err("P04 Weekly click eligibility did not match the live admitted level".into());
                    }
                    // The recorded adversarial request still proves the authoritative refusal.
                }
                let command = ui::full_request(&mut panel, intent.clone())
                    .ok_or("P04 native panel declined its recorded intent")?;
                let reply = raw_feature::send(session, &command).await?;
                if (reply.command_id, reply.server_sequence, reply.status, &reply.payload)
                    != (expected.command_id, expected.server_sequence, expected.status, &expected.payload)
                {
                    return Err("P04 production session result differs from its live capture".into());
                }
                ui::apply_full_result(&mut panel, &reply);
                if ui::panel_text(&panel).is_empty() {
                    return Err("P04 native panel rendered empty".into());
                }
            }
            super::harness_support::asserted_replay_logout(session).await
        },
    ).await?;
    evidence(&format!("P04_PRODUCTION_REPLAY session={} level={level} capacity={} free={}",
        uuid_text(&session_id), committed.capacity, committed.free));
    Ok(())
}

async fn verify_boundary(
    scope: &SeamClients<'_>,
    database: &mut sqlx::PgConnection,
    period: u64,
    shop: &[ShopOffer],
    case: Boundary,
) -> TestResult<String> {
    let identity = character_prep::dedicated_character(scope, case.account).await?;
    let clients = identity.clients(scope);
    let mut setup = connect_character_once(&clients, 0x26, 0).await?;
    let setup_session = setup.join_snapshot().game_session_id;
    evidence(&format!("FIXTURE row=P04.client level={} profile={}", case.level, case.profile));
    request_fixture_control_at(
        "NODE_BOOT_CONTROL_SOCKET",
        uuid_text(setup_session.as_bytes()),
        "--profile",
        case.profile.to_owned(),
    )
    .await?;
    logout_released(&mut setup, database).await?;
    drop(setup);
    let carried_at_admission = admission_weight(database, &clients.characters[0]).await?;
    let token = character_admission_token(&clients, 0x26, 0).await?;
    let request = character_join_request(&clients, 0, &token)?;
    let wire = oteryn_dev_client::WireCapture::default();
    let mut client = oteryn_dev_client::connect_session_recording(request, Some(wire.clone())).await?;
    let snapshot_sequence = client.last_server_sequence();
    let capabilities = client.selected_capabilities().to_vec();
    verdict::Harness::global().progress("admission");
    if client.join_snapshot().game_session_id == setup_session {
        return Err("P04 seed readmission reused the setup session".into());
    }
    let (hp, mana, _) = oteryn_gameplay_characters::vitals::maxima(
        "sorcerer",
        case.level,
        oteryn_protocol_oteryn::actor_spell::MAX_VITAL_POOL,
        oteryn_protocol_oteryn::actor_spell::MAX_SOUL,
    )
    .ok_or("P04 fixture maxima")?;
    if full_e2ef7::player_level(&mut client).await? != case.level
        || !client
            .actor_vitals()
            .is_some_and(|v| (v.max_health, v.max_mana) == (hp, mana))
    {
        return Err(format!(
            "P04 fixture did not admit at level {} with derived vitals",
            case.level
        )
        .into());
    }
    let session = client.join_snapshot().game_session_id;
    let (initial, query) = send(&mut client, 4, 0, case.files[0]).await?;
    verify_fresh_query(&initial, period, shop)?;
    if client
        .selected_capabilities()
        .contains(&task_board::task_board::full::CAPABILITY_TASK_BOARD_DAILY_BOUNTY_V1)
    {
        return Err("P04 authored delivery oracle requires legacy Task Board identifiers".into());
    }
    let projected_before = seeded_carried(&client)?;
    let character = &clients.characters[0];
    let durable_before = durable_carried(database, character).await?;
    let experience_before = durable_experience(database, character).await?;
    let catalogue = (case.level == 400)
        .then(MasterCatalogue::load)
        .transpose()?;
    if catalogue.is_some() {
        request_fixture_control_at(
            "NODE_BOOT_CONTROL_SOCKET",
            uuid_text(session.as_bytes()),
            "--profile",
            "p04-master-pool".to_owned(),
        ).await?;
    }
    let board_before_start = durable_board(database, character).await?;
    let (start, frame) = send(&mut client, 5, 3, case.files[1]).await?;
    verify_start(&initial, &start, case.level)?;
    let committed_board = durable_board(database, character).await?;
    if case.level == 399 {
        verify_unchanged_board(&board_before_start, &committed_board)?;
    }
    let durable_baseline = if case.level == 399 { &board_before_start } else { &committed_board };
    if let Some(catalogue) = &catalogue {
        if !durable_stash(database, &clients).await?.is_empty() {
            return Err("P04 fresh Master character already has Stash custody".into());
        }
        let available = measure_master_deliveries(&catalogue.amounts, &durable_before)?;
        catalogue.verify(&start.weekly, &available)?;
        capture_master_assignments(
            database,
            character,
            session.as_bytes(),
            frame.command_id,
            &available,
            &start.weekly,
        )
        .await?;
    }
    use oteryn_dev_client::client_ui::task_board::FullIntent;
    let locked_frame = if catalogue.is_some() {
        let (refused, locked_frame) = send(&mut client, 5, 2, "p04-master-locked.json").await?;
        verify_locked_difficulty(&start, &refused)?;
        evidence("P04_WEEKLY_DIFFICULTY_LOCKED selected=2 difficulty=3 refusal=2");
        Some(locked_frame)
    } else { None };
    if seeded_carried(&client)? != projected_before {
        return Err("P04 StartWeekly changed the delivery inventory".into());
    }
    verify_durable_carried(
        &durable_before,
        &durable_carried(database, character).await?,
    )?;
    verify_experience(
        experience_before,
        durable_experience(database, character).await?,
    )?;
    logout_released(&mut client, database).await?;
    drop(client);
    let mut replay_commands = vec![(FullIntent::Refresh, &query), (FullIntent::StartWeekly(3), &frame)];
    if let Some(locked) = &locked_frame {
        replay_commands.push((FullIntent::StartWeekly(2), locked));
    }
    verify_boundary_transcript(
        request, wire, *session.as_bytes(), snapshot_sequence, &capabilities,
        (case.level, carried_at_admission), &replay_commands,
    ).await?;
    let locked = locked_frame.map_or_else(String::new, |frame| {
        format!(";locked={},{}", frame.command_id, frame.server_sequence)
    });
    let mut fresh = connect_character_once(&clients, 0x27, 0).await?;
    let readmission = fresh.join_snapshot().game_session_id;
    let (after, after_frame) = send(&mut fresh, 4, 0, case.files[2]).await?;
    let start_refusal = start.refusal;
    let mut expected_after = start;
    expected_after.refusal = 0;
    if readmission == session || after != expected_after {
        return Err(format!(
            "P04 Master board at level {} changed after relog",
            case.level
        )
        .into());
    }
    verify_durable_carried(
        &durable_before,
        &durable_carried(database, character).await?,
    )?;
    verify_experience(
        experience_before,
        durable_experience(database, character).await?,
    )?;
    verify_unchanged_board(durable_baseline, &durable_board(database, character).await?)?;
    let availability = if let Some(catalogue) = catalogue {
        let (refused, relog_lock) = send(&mut fresh, 5, 2, "p04-master-relog-locked.json").await?;
        verify_locked_difficulty(&after, &refused)?;
        verify_unchanged_board(durable_baseline, &durable_board(database, character).await?)?;
        let proof = observe_positive_delivery(fresh, database, &clients, &after).await?;
        verify_delivery_pool(&catalogue.amounts, &production_delivery_pool()?)?;
        verify_master_pool(&catalogue.races, PRODUCTION_MASTER_CREATURES)?;
        format!(";availability={proof};relock={},{}", relog_lock.command_id, relog_lock.server_sequence)
    } else {
        logout_released(&mut fresh, database).await?;
        verify_unchanged_board(durable_baseline, &durable_board(database, character).await?)?;
        String::new()
    };
    evidence(&format!(
        "P04_DURABLE_ASSERTIONS level={} custody_entries={} total_experience={} refusal={}",
        case.level,
        durable_before.len(),
        experience_before,
        start_refusal,
    ));
    Ok(format!(
        "{},{},{},{},{},{},{},{}{availability}{locked}",
        uuid_text(session.as_bytes()),
        uuid_text(readmission.as_bytes()),
        query.command_id,
        query.server_sequence,
        frame.command_id,
        frame.server_sequence,
        after_frame.command_id,
        after_frame.server_sequence
    ))
}

async fn journey(clients: &SeamClients<'_>) -> TestResult<String> {
    // Global Weekly Tasks: https://www.tibiawiki.com.br/wiki/Weekly_Tasks
    character_prep::declare_seeded(
        "P04.client",
        "sorcerer-level-399,400",
        "Global Master boundary",
    );
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let period = global_period(&mut database, &clients.world).await?;
    let shop = expected_shop();
    let below = verify_boundary(
        clients,
        &mut database,
        period,
        &shop,
        Boundary {
            level: 399,
            account: "NODE_BOOT_Q_P04_399_ACCOUNT",
            profile: "p04-master-399",
            files: ["p04-query.json", "p04-refused.json", "p04-readmission.json"],
        },
    )
    .await?;
    let at = verify_boundary(
        clients,
        &mut database,
        period,
        &shop,
        Boundary {
            level: 400,
            account: "NODE_BOOT_Q_P04_400_ACCOUNT",
            profile: "p04-master-400",
            files: [
                "p04-master-query.json",
                "p04-master-start.json",
                "p04-master-readmission.json",
            ],
        },
    )
    .await?;
    let expected = format!(
        "period={period}\npoints=0\nbounty_points=0\nsoulseals=0\nstarted=false\nkills=0\ndeliveries=0\nshop_count=24\nrefusal=3\n"
    );
    capture("p04-expected.txt", expected.as_bytes())?;
    // The client replay reads the session and frame binding from the capture itself.
    capture("p04-binding.txt", format!("below={below};at={at}").as_bytes())?;
    Ok(format!(
        "below={below};at={at};{}",
        expected.replace('\n', ";")
    ))
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    match verdict::indexed_timeout(Duration::from_secs(240), verdict::observe(journey(clients)))
        .await
    {
        Ok(Ok(expected)) => evidence(&format!(
            "e2e_all scenario=P04.client status=CAPTURED evidence={expected}"
        )),
        Ok(Err(error)) => evidence(&format!(
            "e2e_all scenario=P04.client status=FAIL evidence={error}"
        )),
        Err(_) => evidence("e2e_all scenario=P04.client status=FAIL evidence=timeout"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use task_board::task_board::full::{DeliveryTask, KillTask};

    #[test]
    fn p04_capture_reports_written_bytes_once() -> TestResult {
        let root = std::env::temp_dir().join(format!(
            "p04-capture-{}-{}", std::process::id(), now_seconds()?
        ));
        std::fs::create_dir(&root)?;
        let result = (|| -> TestResult {
            let mut reports = Vec::new();
            write_capture(&root, "p04-query.json", b"abc", |line| reports.push(line.to_owned()))?;
            assert_eq!(std::fs::read(root.join("p04-query.json"))?, b"abc");
            assert!(write_capture(&root, "p04-query.json", b"other", |line| {
                reports.push(line.to_owned());
            }).is_err());
            let expected = "P04_CAPTURE_FILE name=p04-query.json sha256=ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
            if reports != [expected] {
                return Err(format!("unexpected capture evidence: {reports:?}").into());
            }
            Ok(())
        })();
        std::fs::remove_dir_all(root)?;
        result
    }

    #[test]
    fn p04_logout_proof_rejects_commit_after_server_write_and_wrong_binding() -> TestResult {
        let log = "oteryn-game-server event=qualification_logout_ack_write trace=trace session_id=session command_id=2 server_sequence=9 unix_us=100 commit_visible=true";
        let at = logout_ack_write_time(log, "session", 2, 9)?;
        let early = log.replace("commit_visible=true", "commit_visible=false");
        assert!(logout_ack_write_time(&early, "session", 2, 9).is_err());
        assert!(logout_ack_write_time(log, "session", 2, 8).is_err());
        assert!(logout_ack_write_time(log, "other", 2, 9).is_err());
        assert!(logout_ack_write_time(&format!("{log}\n{log}"), "session", 2, 9).is_err());
        verify_release((3, false, true, Some(99), false, false), at)?;
        assert!(verify_release((3, false, true, Some(101), false, false), at).is_err());
        Ok(())
    }

    #[test]
    fn p04_refusal_cannot_create_an_empty_durable_board() {
        let empty_board = Some(serde_json::json!({"weekly": null}));
        assert!(verify_unchanged_board(&None, &empty_board).is_err());
    }

    #[test]
    fn p04_stash_only_query_cannot_credit_an_unassigned_item() {
        let before = vec![("assigned".into(), "v1".into(), 2, "entry-1".into())];
        let mut after = before.clone();
        after.push(("unassigned".into(), "v1".into(), 1, "entry-2".into()));
        assert!(verify_unchanged_stash(&before, &after).is_err());
    }

    #[test]
    fn p04_nonzero_availability_rejects_a_constant_zero_report() -> TestResult {
        let mut board = Reply {
            refusal: 0,
            period: 20780,
            points: 0,
            bounty_points: 0,
            soulseals: 0,
            weekly: fresh_weekly(),
            weekly_results: None,
            bounty: fresh_bounty(),
            talisman: FRESH_TALISMAN,
            shop: expected_shop(),
        };
        board.weekly.deliveries.push(DeliveryTask {
            item: 813,
            required: 10,
            current: 0,
            delivered: false,
        });
        // A zero count when only Depot holds the item would be a false positive.
        assert!(verify_delivery_availability(&board, &board, 813, 1).is_err());
        let mut changed = board.clone();
        changed.weekly.deliveries[0].current = 1;
        assert!(verify_delivery_availability(&board, &changed, 813, 2).is_err());
        verify_delivery_availability(&board, &changed, 813, 1)?;
        // A positive count when only Market Inbox holds the item must also fail.
        assert!(verify_delivery_availability(&board, &changed, 813, 0).is_err());
        verify_delivery_availability(&board, &board, 813, 0)?;
        // Ten carried plus two stashed for a requirement of ten.
        changed.weekly.deliveries[0].current = 10;
        assert!(verify_delivery_availability(&board, &changed, 813, 12).is_err());
        changed.weekly.deliveries[0].current = 12;
        verify_delivery_availability(&board, &changed, 813, 12)
    }

    #[test]
    fn p04_delivery_requires_items_omitted_by_the_projection() -> TestResult {
        let custody = vec![(
            "item".into(),
            Some("backpack".into()),
            "1".into(),
            "oteryn:item.tibia.i28568".into(),
            "definition-r1".into(),
            7,
            1,
        )];
        let catalogue = MasterCatalogue::load()?;
        let available = measure_master_deliveries(&catalogue.amounts, &custody)?;
        let mut week = fresh_weekly();
        week.deliveries.push(DeliveryTask {
            item: 28568,
            required: 250,
            current: 0,
            delivered: false,
        });
        assert!(catalogue.verify(&week, &available).is_err());
        week.deliveries[0].current = 7;
        catalogue.verify(&week, &available)
    }

    #[test]
    fn p04_pool_rejects_the_audited_inkwell_and_basalt_omissions() -> TestResult {
        let oracle = delivery_oracle()?;
        assert_eq!(oracle.get(&28568), Some(&(250, 500)));
        assert_eq!(oracle.get(&43859), Some(&(5, 10)));
        assert!(!oracle.contains_key(&3509));
        verify_delivery_pool(&oracle, &oracle)?;
        let mut legacy = oracle.clone();
        legacy.remove(&28568);
        legacy.remove(&43859);
        legacy.insert(3509, (50, 50));
        let Err(error) = verify_delivery_pool(&oracle, &legacy) else {
            return Err("legacy delivery pool was accepted".into());
        };
        let message = error.to_string();
        for id in ["28568", "43859", "3509"] {
            assert!(message.contains(id), "{message}");
        }
        Ok(())
    }

    #[test]
    fn p04_durable_inventory_rejects_a_debit_hidden_by_an_unchanged_projection() -> TestResult {
        let before = vec![(
            "instance".into(),
            None,
            "1".into(),
            "item".into(),
            "r1".into(),
            2,
            1,
        )];
        verify_durable_carried(&before, &before)?;
        let mut debited = before.clone();
        debited[0].5 -= 1;
        assert!(verify_durable_carried(&before, &debited).is_err());
        assert!(verify_durable_carried(&before, &before[..0].to_vec()).is_err());
        Ok(())
    }

    #[test]
    fn p04_rejects_duplicate_delivery_rows() -> TestResult {
        let mut pool = DeliveryPool::new();
        insert_delivery_range(&mut pool, 28568, (250, 500))?;
        assert!(insert_delivery_range(&mut pool, 28568, (250, 500)).is_err());
        Ok(())
    }

    #[test]
    fn p04_master_pool_rejects_an_ineligible_candidate_even_when_undrawn() -> TestResult {
        let expected = master_creature_keys(include_str!("p04_master_creature_oracle.txt"));
        let valid = PRODUCTION_MASTER_CREATURES;
        verify_master_pool(&expected, valid)?;
        assert!(verify_master_pool(&expected, &format!("{valid}oteryn:creature.day_night_harpy\n")).is_err());
        assert!(verify_master_pool(&expected, &valid.replace(
            "oteryn:creature.sabretooth",
            "oteryn:creature.sabretooth_creature",
        )).is_err());
        assert!(verify_master_pool(&expected, &valid.replace(
            "oteryn:creature.cliff_strider",
            "oteryn:creature.moonspawn_juggernaut",
        )).is_err());
        Ok(())
    }

    #[test]
    fn p04_master_creature_oracle_rejects_a_medium_assignment() -> TestResult {
        let catalogue = MasterCatalogue::load()?;
        let mut week = fresh_weekly();
        week.kills.push(KillTask {
            race: "oteryn:creature.demon".into(),
            required: 300,
            current: 0,
        });
        let available = std::collections::BTreeMap::new();
        catalogue.verify(&week, &available)?;
        for ineligible in [
            "oteryn:creature.dragon",
            "oteryn:creature.moonspawn_juggernaut",
        ] {
            week.kills[0].race = ineligible.into();
            assert!(catalogue.verify(&week, &available).is_err());
        }
        Ok(())
    }

    #[test]
    fn p04_rejects_reordered_inventory_and_a_real_xp_award() -> TestResult {
        let before = vec![
            (
                "first".into(),
                Some("backpack".into()),
                "1".into(),
                "item".into(),
                "r1".into(),
                2,
                1,
            ),
            (
                "second".into(),
                Some("backpack".into()),
                "2".into(),
                "item".into(),
                "r1".into(),
                2,
                1,
            ),
        ];
        let mut reordered = before.clone();
        reordered[0].2 = "2".into();
        reordered[1].2 = "1".into();
        assert!(verify_durable_carried(&before, &reordered).is_err());
        verify_experience(1000, 1000)?;
        assert!(verify_experience(1000, 1001).is_err());
        Ok(())
    }

    #[test]
    fn p04_writer_preserves_original_wire_bytes() -> TestResult {
        let session = v7(4, 2);
        let raw = oteryn_protocol_oteryn::encode_command_result(
            1, 31, 11, CommandStatus::Rejected, &[0, 255, 2],
        )?;
        let envelope: serde_json::Value = serde_json::from_slice(&frame_envelope(&session, &raw)?)?;
        assert_eq!(envelope, serde_json::json!({
            "game_session_id": uuid_text(&session),
            "wire": raw,
        }));
        Ok(())
    }

    #[test]
    fn p04_logout_rejects_active_loss_and_uncleared_guards() -> TestResult {
        verify_release((3, false, true, Some(10), false, false), 11)?;
        for wrong in [
            ACTIVE,
            (1, false, false, None, true, true),
            (3, false, false, Some(10), false, false),
            (3, false, true, None, false, false),
            (3, false, true, Some(10), true, false),
            (3, false, true, Some(10), false, true),
            (3, false, true, Some(12), false, false),
        ] {
            assert!(verify_release(wrong, 11).is_err());
        }
        Ok(())
    }

    #[test]
    fn p04_master_catalogue_rejects_unknown_creatures_wrong_quantities_and_progress() -> TestResult
    {
        let catalogue = MasterCatalogue {
            races: ["oteryn:creature.demon".into()].into_iter().collect(),
            amounts: [(813, (100, 200))].into_iter().collect(),
        };
        let mut week = fresh_weekly();
        week.kills.push(KillTask {
            race: "oteryn:creature.demon".into(),
            required: 300,
            current: 0,
        });
        week.deliveries.push(DeliveryTask {
            item: 813,
            required: 100,
            current: 0,
            delivered: false,
        });
        let missing = std::collections::BTreeMap::new();
        assert!(catalogue.verify(&week, &missing).is_err());
        let available = measure_master_deliveries(&catalogue.amounts, &Vec::new())?;
        catalogue.verify(&week, &available)?;
        for mutate in [
            (|week: &mut Weekly| week.kills[0].race = "oteryn:creature.rat".into())
                as fn(&mut Weekly),
            |week| week.deliveries[0].item = 999_999,
            |week| week.deliveries[0].required = 20,
            |week| week.deliveries[0].current = 1,
        ] {
            let mut reply = week.clone();
            mutate(&mut reply);
            assert!(catalogue.verify(&reply, &available).is_err());
        }
        Ok(())
    }

    #[test]
    fn p04_fresh_expectations_reject_self_consistent_wrong_replies() -> TestResult {
        let shop = expected_shop();
        let initial = Reply {
            refusal: 0,
            period: 20780,
            points: 0,
            bounty_points: 0,
            soulseals: 0,
            weekly: fresh_weekly(),
            weekly_results: None,
            bounty: fresh_bounty(),
            talisman: FRESH_TALISMAN,
            shop: shop.clone(),
        };
        verify_fresh_query(&initial, 20780, &shop)?;
        let mut refused = initial.clone();
        refused.refusal = 3;
        verify_start(&initial, &refused, 399)?;
        assert!(verify_start(&initial, &refused, 400).is_err());
        assert!(verify_start(&initial, &initial, 400).is_err());
        for mutate in [
            (|r: &mut Reply| r.period += 7) as fn(&mut Reply),
            |r| r.points += 1,
            |r| r.bounty_points += 1,
            |r| r.soulseals += 1,
            |r| r.weekly.expanded = true,
            |r| r.bounty.state = 2,
            |r| r.bounty.lists[1].unlocked = true,
            |r| r.talisman[1].level = 1,
            |r| {
                r.weekly_results = Some(oteryn_protocol_oteryn::task_board::full::WeeklyResults {
                    period: 20773,
                    points: 1,
                    soulseals: 1,
                })
            },
            |r| {
                r.weekly.kills.push(KillTask {
                    race: "oteryn:creature.rat".into(),
                    required: 1,
                    current: 0,
                })
            },
            |r| {
                r.weekly.deliveries.push(DeliveryTask {
                    item: 1,
                    required: 1,
                    current: 0,
                    delivered: false,
                })
            },
            |r| r.shop[0].kind = 1,
            |r| {
                r.shop.pop();
            },
            |r| r.shop[0].price -= 1,
        ] {
            let mut reply = initial.clone();
            mutate(&mut reply);
            assert!(verify_fresh_query(&reply, 20780, &shop).is_err());
        }
        Ok(())
    }
}
