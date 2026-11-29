//! W12 full-row player scenario on the production Cyclopedia routes.
//! Movement completes the automatically activated POIs. Full area discovery grants a
//! player speed contribution. Donations fund creature respawns for a future server save.
//! Read the server's speed contribution before and after donating, then after fresh
//! admission at the saved tile, alongside fresh in-area and durable donation readback.
use super::*;
use client_row_w12::{CheckedClient, log_command_send};
use oteryn_dev_client::DevClientSession;
use oteryn_protocol_oteryn::cyclopedia as wire;
use oteryn_protocol_oteryn::item_view::{CharacterInventory, ItemEntry};

#[derive(Debug)]
pub(super) struct Failure {
    step: u8,
    observed: String,
    source: Option<Box<dyn std::error::Error>>,
}

impl Failure {
    fn new(step: u8, observed: impl Into<String>) -> Box<Self> {
        Box::new(Self {
            step,
            observed: observed.into(),
            source: None,
        })
    }
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "step-{}:{}", self.step, self.observed)
    }
}

impl std::error::Error for Failure {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.source.as_deref()
    }
}

fn intent(operation: u8, area: u32, amount: u32) -> [u8; wire::MAX_REQUEST_BYTES] {
    let mut bytes = [0; wire::MAX_REQUEST_BYTES];
    bytes[0] = operation;
    bytes[1..5].copy_from_slice(&area.to_le_bytes());
    bytes[5..9].copy_from_slice(&amount.to_le_bytes());
    bytes
}

async fn exchange(
    client: &mut DevClientSession,
    kind: u32,
    payload: &[u8],
) -> TestResult<oteryn_dev_client::client_runtime::server_mechanic::ServerMechanicResponse> {
    log_command_send(client, kind);
    Ok(client
        .session_mut()
        .gated_command(wire::CAPABILITY_CYCLOPEDIA_MAP_V1, kind, payload)
        .await?)
}

async fn query(client: &mut DevClientSession, step: u8) -> Result<wire::MapResult, Box<Failure>> {
    let reply = exchange(client, wire::COMMAND_TYPE_CYCLOPEDIA_QUERY, &[])
        .await
        .map_err(|error| {
            verdict::record_error(verdict::IndexedError::as_error(&error));
            let mut failure = Failure::new(step, format!("query-error={error}"));
            failure.source = Some(error);
            failure
        })?;
    if reply.status != CommandStatus::Accepted {
        return Err(Failure::new(step, format!("query-reply={reply:?}")));
    }
    wire::decode_result(&reply.payload)
        .map_err(|error| Failure::new(step, format!("result-decode={error:?};reply={reply:?}")))
}

async fn discovery_speed(client: &mut DevClientSession, step: u8) -> Result<u16, Box<Failure>> {
    let reply = exchange(client, wire::COMMAND_TYPE_CYCLOPEDIA_SPEED_QUERY, &[])
        .await
        .map_err(|error| {
            verdict::record_error(verdict::IndexedError::as_error(&error));
            let mut failure = Failure::new(step, format!("speed-query={error}"));
            failure.source = Some(error);
            failure
        })?;
    match (reply.status, reply.payload.as_slice()) {
        (CommandStatus::Accepted, [low, high]) => Ok(u16::from_le_bytes([*low, *high])),
        _ => Err(Failure::new(step, format!("speed-reply={reply:?}"))),
    }
}

async fn action(
    client: &mut DevClientSession,
    step: u8,
    operation: u8,
    amount: u32,
) -> Result<wire::MapResult, Box<Failure>> {
    let reply = exchange(
        client,
        wire::COMMAND_TYPE_CYCLOPEDIA_INTENT,
        &intent(operation, 1, amount),
    )
    .await
    .map_err(|error| {
        verdict::record_error(verdict::IndexedError::as_error(&error));
        let mut failure = Failure::new(step, format!("command-error={error}"));
        failure.source = Some(error);
        failure
    })?;
    if reply.status != CommandStatus::Accepted {
        return Err(Failure::new(step, format!("command-reply={reply:?}")));
    }
    let outcome = wire::decode_result(&reply.payload)
        .map_err(|error| Failure::new(step, format!("result-decode={error:?};reply={reply:?}")))?;
    if outcome.code != 0 {
        evidence(&format!(
            "W12_REFUSAL operation={operation} code={} command_id={} server_sequence={}",
            outcome.code, reply.command_id, reply.server_sequence
        ));
    }
    Ok(outcome)
}

fn stable(before: &wire::MapResult, after: &wire::MapResult) -> bool {
    before.discovered == after.discovered
        && before.found == after.found
        && before.area_percent == after.area_percent
        && before.pool == after.pool
        && before.epoch == after.epoch
        && before.improved == after.improved
}

fn matches_relog(expected: &wire::MapResult, actual: &wire::MapResult) -> bool {
    actual.code == 0
        && actual.revision >= expected.revision
        && stable(expected, actual)
        && actual.visible == expected.visible
}

fn qualification_world(clients: &SeamClients<'_>) -> TestResult<&'static BundleWorld> {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )
}

fn membership(world: &BundleWorld, at: TilePos) -> Option<(u32, u32)> {
    world.base().subareas.resolve(at.x, at.y, at.floor)
}

async fn paced_probe(
    client: &mut CheckedClient,
    direction: StepDirection,
    expected: ActorPosition,
    step: u8,
) -> Result<u32, Box<Failure>> {
    log_command_send(
        client,
        oteryn_protocol_oteryn::world_spatial::COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
    );
    let outcome = client
        .session_mut()
        .step(direction)
        .await
        .map_err(|error| {
            verdict::record_error(verdict::IndexedError::as_error(&error));
            let mut failure = Failure::new(step, format!("paced-step={error}"));
            failure.source = Some(error.into());
            failure
        })?;
    if outcome.status != CommandStatus::Accepted
        || outcome.disposition != StepDisposition::Moved
        || outcome.step_wait_ms == 0
        || !outcome
            .world_spatial_delta
            .as_ref()
            .is_some_and(|delta| delta.value.actor_position == expected)
    {
        return Err(Failure::new(
            step,
            format!("expected Accepted/Moved at {expected:?}; observed {outcome:?}"),
        ));
    }
    client_row_w12::check_events(client).map_err(|error| Failure::new(step, error.to_string()))?;
    verdict::Harness::global().progress("w12-paced-step");
    tokio::time::sleep(Duration::from_millis(outcome.step_wait_ms.into())).await;
    Ok(outcome.step_wait_ms)
}

async fn follow_relog_route(
    client: &mut CheckedClient,
    world: &BundleWorld,
    mut at: TilePos,
    path: Vec<StepDirection>,
) -> Result<(), Box<Failure>> {
    let basis =
        spatial_basis::current(client).map_err(|error| Failure::new(7, error.to_string()))?;
    for direction in path {
        at = destination(world, at, direction)
            .ok_or_else(|| Failure::new(7, "relog route has no landing"))?;
        paced_probe(client, direction, basis.position(at), 7).await?;
    }
    Ok(())
}

pub(super) async fn assert_outside_pace(
    client: &mut CheckedClient,
    world: &BundleWorld,
    exit: TilePos,
    baseline_ground: u16,
    baseline_wait: u32,
) -> Result<(), Box<Failure>> {
    let basis =
        spatial_basis::current(client).map_err(|error| Failure::new(7, error.to_string()))?;
    let steps = [
        (StepDirection::East, 33800, 31356),
        (StepDirection::South, 33800, 31357),
        (StepDirection::South, 33802, 31384),
        (StepDirection::North, 33802, 31383),
        (StepDirection::North, exit.x, exit.y),
    ];
    let mut from = exit;
    for (i, (direction, x, y)) in steps.into_iter().enumerate() {
        let at = TilePos { x, y, floor: -7 };
        if membership(world, at) != Some((355, 394))
            || destination(world, from, direction) != Some(at)
        {
            return Err(Failure::new(
                7,
                format!("outside pacing route changed: {from:?} -> {at:?}"),
            ));
        }
        let actual = paced_probe(client, direction, basis.position(at), 7).await?;
        if i == 3 {
            if world.base().ground_speed(x, y, at.floor) != baseline_ground
                || actual != baseline_wait
            {
                return Err(Failure::new(
                    7,
                    format!("outside pace={actual}; pre-discovery={baseline_wait}"),
                ));
            }
            evidence(&format!(
                "W12_OUTSIDE_PACE at={at:?} wait_ms={actual} baseline_ms={baseline_wait}"
            ));
        }
        from = at;
    }
    Ok(())
}

#[derive(Debug, PartialEq, Eq)]
struct Wallet {
    coins: u64,
    bank: u64,
    non_coin_entries: Vec<String>,
}

fn debit_matches(before: &Wallet, after: &Wallet, amount: u64) -> bool {
    let carried_part = before.coins.min(amount);
    before.coins - carried_part == after.coins
        && before.bank.checked_sub(amount - carried_part) == Some(after.bank)
        && before.non_coin_entries == after.non_coin_entries
}

async fn wallet(clients: &SeamClients<'_>, step: u8) -> Result<Wallet, Box<Failure>> {
    async fn read(clients: &SeamClients<'_>) -> TestResult<Wallet> {
        let mut db = sqlx::PgConnection::connect(clients.url).await?;
        let (coins, non_coin_entries): (i64, Vec<String>) =
            sqlx::query_as(sqlx::AssertSqlSafe(format!(
                "{}
             SELECT COALESCE(sum(i.quantity * CASE i.definition_production_key
                       WHEN 'oteryn:item.tibia.i3031' THEN 1
                       WHEN 'oteryn:item.tibia.i3035' THEN 100
                       WHEN 'oteryn:item.tibia.i3043' THEN 10000 ELSE 0 END), 0)::bigint,
               COALESCE(array_agg(concat_ws('|',i.item_instance_id,i.definition_production_key,
                 i.definition_revision_ref,i.quantity,i.state_revision,c.parent,c.ordinal,c.path)
                   ORDER BY i.item_instance_id) FILTER (WHERE i.definition_production_key NOT IN
                  ('oteryn:item.tibia.i3031','oteryn:item.tibia.i3035','oteryn:item.tibia.i3043')),
                  '{{}}'::text[])
             FROM carried c JOIN game_item_instances i ON i.item_instance_id=c.item
             WHERE i.lifecycle=1 HAVING count(*)<=256",
                client_row_w12::CARRIED_ITEMS
            )))
            .bind(clients.characters[0].as_slice())
            .fetch_one(&mut db)
            .await?;
        Ok(Wallet {
            coins: u64::try_from(coins)?,
            bank: full_row_e06::bank_balance(clients, 0).await?,
            non_coin_entries,
        })
    }
    read(clients)
        .await
        .map_err(|error| Failure::new(step, error.to_string()))
}

async fn verify_funding_receipt(
    clients: &SeamClients<'_>,
    session: &[u8],
    command: u64,
    area: u32,
) -> Result<(), Box<Failure>> {
    async fn read(
        clients: &SeamClients<'_>,
        session: &[u8],
        command: u64,
        area: u32,
    ) -> TestResult<()> {
        let mut db = sqlx::PgConnection::connect(clients.url).await?;
        let (occurrence, donation, pool_before, pool_after, fee_recorded, result): (
            String,
            i64,
            i64,
            i64,
            bool,
            Vec<u8>,
        ) = sqlx::query_as(
            "SELECT occurrence::text, donation, pool_before, pool_after,
                        fee_transaction_id IS NOT NULL, result
                 FROM game_character_cyclopedia_receipts
                 WHERE character_id = encode($1,'hex')::uuid
                   AND world_id = encode($2,'hex')::uuid
                   AND command_session_id = encode($3,'hex')::uuid
                   AND command_id = $4::text::numeric AND area_id = $5",
        )
        .bind(clients.characters[0].as_slice())
        .bind(WorldId::decode(&clients.world)?.as_bytes().as_slice())
        .bind(session)
        .bind(command.to_string())
        .bind(i64::from(area))
        .fetch_one(&mut db)
        .await?;
        let goal = i64::from(client_row_w12::DONATION_GOAL);
        let result = wire::decode_retained_result(&result)
            .map_err(|error| format!("invalid funding receipt result: {error:?}"))?;
        if (donation, pool_before, pool_after, fee_recorded) != (goal, 1, goal + 1, true)
            || result.code != 0
            || result.pool != u64::try_from(goal + 1)?
            || result.improved
        {
            return Err(format!(
                "W12 funding receipt {occurrence}: donation={donation} pool={pool_before}->{pool_after} fee={fee_recorded} result={result:?}"
            ).into());
        }
        evidence(&format!(
            "W12_FUNDING_RECEIPT occurrence={occurrence} command_id={command} area={area} donation={donation} pool_before={pool_before} pool_after={pool_after} improved=false"
        ));
        Ok(())
    }

    read(clients, session, command, area)
        .await
        .map_err(|error| Failure::new(5, error.to_string()))
}

async fn verify_queued_funding_after_relog(
    clients: &SeamClients<'_>,
    area: u32,
    subarea: u32,
    shown: &wire::MapResult,
) -> TestResult<()> {
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let world = WorldId::decode(&clients.world)?;
    let (pool, improved, winner, discovered, exploration_cleared): (i64, bool, bool, bool, bool) =
        sqlx::query_as(
            "SELECT pool.pool, epoch.improved, epoch.donation_winner,
                    (progress.progress -> 'subareas' -> $5::text ->> 'discovered')::boolean,
                    (progress.progress -> 'subareas' -> $5::text -> 'exploration') = 'null'::jsonb
             FROM game_world_cyclopedia pool
             JOIN game_world_cyclopedia_epochs epoch USING (world_id, area_id)
             JOIN game_character_cyclopedia progress
               ON progress.character_id = encode($2, 'hex')::uuid
             WHERE pool.world_id = encode($1, 'hex')::uuid AND pool.area_id = $3
               AND epoch.epoch = $4::text::numeric",
        )
        .bind(world.as_bytes().as_slice())
        .bind(clients.characters[0].as_slice())
        .bind(i64::from(area))
        .bind(shown.epoch.to_string())
        .bind(subarea.to_string())
        .fetch_one(&mut db)
        .await?;
    if (pool, improved, winner, discovered, exploration_cleared)
        != (
            i64::from(client_row_w12::DONATION_GOAL) + 1,
            false,
            false,
            true,
            true,
        )
        || u64::try_from(pool)? != shown.pool
        || shown.improved
        || !shown.discovered
        || shown.found != 7
        || shown.area_percent != 100
        || !shown.visible.is_empty()
    {
        return Err(format!(
            "queued funding mismatch: pool={pool} improved={improved} winner={winner} discovered={discovered} exploration_cleared={exploration_cleared} shown={shown:?}"
        ).into());
    }
    evidence(&format!(
        "W12_QUEUED_FUNDING area={area} subarea={subarea} epoch={} pool={pool} improved={improved} discovered={discovered}",
        shown.epoch
    ));
    Ok(())
}

fn coin_value(item: &ItemEntry) -> u64 {
    let value = match item.appearance_id {
        3031 => 1,
        3035 => 100,
        3043 => 10_000,
        _ => 0,
    };
    value * u64::from(item.count.get())
}

fn projected_coins(inventory: &CharacterInventory) -> u64 {
    inventory.entries.iter().map(coin_value).sum()
}

// Handles are scoped to the issuing session. Compare all wire item
// properties, equipment slots and backpack order across admissions.
fn same_inventory_contents(before: &CharacterInventory, after: &CharacterInventory) -> bool {
    let entry = |item: &ItemEntry| {
        (
            item.appearance_id,
            item.item_definition_ref,
            item.count,
            item.sub_type,
        )
    };
    before.main_backpack.as_ref().map(entry) == after.main_backpack.as_ref().map(entry)
        && before
            .entries
            .iter()
            .map(entry)
            .eq(after.entries.iter().map(entry))
        && before
            .equipment
            .iter()
            .map(|item| (item.slot, entry(&item.item)))
            .eq(after
                .equipment
                .iter()
                .map(|item| (item.slot, entry(&item.item))))
}

async fn observe_donation_inventory(
    client: &mut CheckedClient,
    before: &CharacterInventory,
    expected_gold: u64,
) -> TestResult<CharacterInventory> {
    let after = client_row_w12::observe_inventory_change(client).await?;
    let before_non_coins = before.entries.iter().filter(|item| coin_value(item) == 0);
    let after_non_coins = after.entries.iter().filter(|item| coin_value(item) == 0);
    if after.main_backpack != before.main_backpack
        || after.equipment != before.equipment
        || !before_non_coins.eq(after_non_coins)
        || projected_coins(&after) != expected_gold
    {
        return Err(format!(
            "W12 donation inventory debit: expected carried gold={expected_gold}; observed={}",
            projected_coins(&after)
        )
        .into());
    }
    Ok(after)
}

async fn journey(clients: &SeamClients<'_>) -> Result<(), Box<Failure>> {
    let world = qualification_world(clients).map_err(|error| Failure::new(1, error.to_string()))?;
    let dedicated = client_row_w12::staged_character(clients, world, true)
        .await
        .map_err(|error| Failure::new(1, error.to_string()))?;
    let clients = &dedicated.clients(clients);
    let mut client = CheckedClient::admit(clients, 0xb8).await.map_err(|error| {
        verdict::record_error(verdict::IndexedError::as_error(&error));
        let mut failure = Failure::new(1, format!("admission={error}"));
        failure.source = Some(error);
        failure
    })?;
    client_row_w12::check_staged_position(&client, true)
        .map_err(|error| Failure::new(1, error.to_string()))?;
    let first_session = client.join_snapshot().game_session_id;
    let initial = query(&mut client, 1).await?;
    let initial_speed = discovery_speed(&mut client, 1).await?;
    if initial.code != 0
        || initial.area_percent != 0
        || initial.found != 0
        || initial.discovered
        || initial_speed != 0
    {
        return Err(Failure::new(
            1,
            format!(
                "expected-incomplete-area-and-zero-speed;state={initial:?};speed={initial_speed}"
            ),
        ));
    }

    let origin = tile(client.world_spatial().actor_position)
        .map_err(|error| Failure::new(1, error.to_string()))?;
    let (area, subarea) =
        membership(world, origin).ok_or_else(|| Failure::new(1, "missing entry subarea"))?;
    let (direction, reverse, neighbour) = [
        (StepDirection::North, StepDirection::South),
        (StepDirection::East, StepDirection::West),
        (StepDirection::South, StepDirection::North),
        (StepDirection::West, StepDirection::East),
    ]
    .into_iter()
    .find_map(|(direction, reverse)| {
        let next = destination(world, origin, direction)?;
        (next.floor == origin.floor
            && membership(world, next) == Some((area, subarea))
            && destination(world, next, reverse) == Some(origin))
        .then_some((direction, reverse, next))
    })
    .ok_or_else(|| Failure::new(1, "no reversible same-subarea pacing probe"))?;
    let basis =
        spatial_basis::current(&mut client).map_err(|error| Failure::new(1, error.to_string()))?;
    let baseline_wait = paced_probe(&mut client, direction, basis.position(neighbour), 1).await?;

    let progress = query(&mut client, 4).await?;
    if progress.found != 0 || progress.discovered || progress.area_percent != 0 {
        return Err(Failure::new(
            4,
            format!("pacing probe changed discovery: {progress:?}"),
        ));
    }
    let terrain = client_row_w12::exploration_tiles(world, origin, subarea)
        .map_err(|error| Failure::new(4, error.to_string()))?;
    client_row_w12::explore(&mut client, world, subarea, 100, terrain, progress, None)
        .await
        .map_err(|error| Failure::new(4, error.to_string()))?;
    let from = tile(client.world_spatial().actor_position)
        .map_err(|error| Failure::new(4, error.to_string()))?;
    let return_path = route_avoiding(
        world,
        from,
        |at| at == origin,
        |at| membership(world, at) == Some((area, subarea)),
    )
    .ok_or_else(|| Failure::new(4, "no return route to pacing probe"))?;
    let mut at = from;
    for step in return_path {
        at = destination(world, at, step)
            .ok_or_else(|| Failure::new(4, "return route has no landing"))?;
        paced_probe(&mut client, step, basis.position(at), 4).await?;
    }
    let completed_wait = paced_probe(&mut client, direction, basis.position(neighbour), 4).await?;
    if completed_wait >= baseline_wait {
        return Err(Failure::new(
            4,
            format!("discovery-did-not-reduce-pace;before={baseline_wait};after={completed_wait}"),
        ));
    }
    paced_probe(&mut client, reverse, basis.position(origin), 4).await?;
    // TibiaData news 8834 reports increasing earned speed from +100 to +195.
    // This journey proves the first completed main area, the lower endpoint.
    let expected_speed = 100;
    let speed = discovery_speed(&mut client, 4).await?;
    if speed != expected_speed {
        return Err(Failure::new(
            4,
            format!("completed-area-speed={speed};expected={expected_speed}"),
        ));
    }

    let before_wallet = wallet(clients, 5).await?;
    let before_inventory = client
        .session_mut()
        .inventory()
        .cloned()
        .ok_or_else(|| Failure::new(5, "donation has no live starter inventory"))?;
    let before_donation = query(&mut client, 5).await?;
    let goal_amount = client_row_w12::DONATION_GOAL;
    if before_wallet.bank != 0
        || before_wallet.coins != u64::from(goal_amount) + 50
        || projected_coins(&before_inventory) != before_wallet.coins
        || before_donation.pool != 0
        || before_donation.improved
    {
        return Err(Failure::new(
            5,
            format!(
                "expected isolated donation preconditions: {before_donation:?};wallet={before_wallet:?}"
            ),
        ));
    }
    let donate_one_id = client.session_mut().next_command_id();
    let donated = action(&mut client, 5, 4, 1).await?;
    let donated_wallet = wallet(clients, 5).await?;
    if donated.code != 0 || donated.pool != 1 || !debit_matches(&before_wallet, &donated_wallet, 1)
    {
        return Err(Failure::new(
            5,
            format!(
                "one-gold-donation={donated:?};before={before_wallet:?};after={donated_wallet:?}"
            ),
        ));
    }
    client
        .expect_committed_capacity(clients, &format!("donate-one command_id={donate_one_id}"))
        .await
        .map_err(|error| Failure::new(5, error.to_string()))?;
    let after_one =
        observe_donation_inventory(&mut client, &before_inventory, donated_wallet.coins)
            .await
            .map_err(|error| Failure::new(5, error.to_string()))?;
    let donate_goal_id = client.session_mut().next_command_id();
    let goal = action(&mut client, 5, 4, goal_amount).await?;
    let goal_wallet = wallet(clients, 5).await?;
    if goal.code != 0
        || goal.pool != u64::from(goal_amount) + 1
        || goal.epoch != donated.epoch
        || goal.improved != donated.improved
        || !debit_matches(&donated_wallet, &goal_wallet, u64::from(goal_amount))
    {
        return Err(Failure::new(
            5,
            format!("goal-donation={goal:?};before={donated_wallet:?};after={goal_wallet:?}"),
        ));
    }
    client
        .expect_committed_capacity(clients, &format!("donate-goal command_id={donate_goal_id}"))
        .await
        .map_err(|error| Failure::new(5, error.to_string()))?;
    let funded_inventory = observe_donation_inventory(&mut client, &after_one, goal_wallet.coins)
        .await
        .map_err(|error| Failure::new(5, error.to_string()))?;
    let funded_custody = client_row_w12::funding_custody(clients)
        .await
        .map_err(|error| Failure::new(5, error.to_string()))?;
    if funded_custody.len() > 256 {
        return Err(Failure::new(
            5,
            "W12 funded custody exceeds the complete read bound",
        ));
    }
    evidence(&format!(
        "W12_DONATION coins_before={} coins_after={} bank_before={} bank_after={} pool={}",
        before_wallet.coins, goal_wallet.coins, before_wallet.bank, goal_wallet.bank, goal.pool
    ));
    verify_funding_receipt(clients, first_session.as_bytes(), donate_goal_id, area).await?;
    let donated_wait = paced_probe(&mut client, direction, basis.position(neighbour), 5).await?;
    paced_probe(&mut client, reverse, basis.position(origin), 5).await?;
    let donated_speed = discovery_speed(&mut client, 5).await?;
    if donated_speed != speed || donated_wait != completed_wait {
        return Err(Failure::new(
            5,
            format!(
                "donation-changed-player-movement;speed={speed}/{donated_speed};step_wait_ms={completed_wait}/{donated_wait}"
            ),
        ));
    }

    let already_discovered = action(&mut client, 6, 1, 0).await?;
    if already_discovered.code != 3 || !stable(&goal, &already_discovered) {
        return Err(Failure::new(
            6,
            format!("completed START refusal={already_discovered:?}"),
        ));
    }
    let malformed = exchange(
        &mut client,
        wire::COMMAND_TYPE_CYCLOPEDIA_INTENT,
        &intent(1, 2, 0),
    )
    .await
    .map_err(|error| {
        verdict::record_error(verdict::IndexedError::as_error(&error));
        let mut failure = Failure::new(6, format!("malformed-command-error={error}"));
        failure.source = Some(error);
        failure
    })?;
    evidence(&format!(
        "W12_REFUSAL operation=malformed command_id={} server_sequence={} status={:?}",
        malformed.command_id, malformed.server_sequence, malformed.status
    ));
    if malformed.status != CommandStatus::Rejected || !malformed.payload.is_empty() {
        return Err(Failure::new(6, format!("malformed-reply={malformed:?}")));
    }
    let retained = query(&mut client, 6).await?;
    if !matches_relog(&goal, &retained) {
        return Err(Failure::new(
            6,
            format!("before={goal:?};after={retained:?}"),
        ));
    }
    evidence(&format!(
        "W12_CYCLOPEDIA_FUNDING area={area} subarea={subarea} shown_pool={} shown_improved={} shown_epoch={}",
        retained.pool, retained.improved, retained.epoch
    ));
    let approach = TilePos {
        x: 33707,
        y: 31183,
        floor: -7,
    };
    let exit = TilePos {
        x: 33799,
        y: 31356,
        floor: -7,
    };
    if membership(world, exit) != Some((355, 394))
        || !world
            .base()
            .tile(exit.x, exit.y, exit.floor)
            .is_some_and(|tile| !tile.no_logout())
        || destination(world, approach, StepDirection::West) != Some(exit)
    {
        return Err(Failure::new(
            7,
            "authored Boss Lairs exit or logout tile unavailable",
        ));
    }
    let from = tile(client.world_spatial().actor_position)
        .map_err(|error| Failure::new(7, error.to_string()))?;
    let exit_path = route_avoiding(
        world,
        from,
        |at| at == approach,
        |at| membership(world, at) == Some((area, subarea)),
    )
    .ok_or_else(|| Failure::new(7, "no route to the authored Boss Lairs exit"))?;
    let mut at = from;
    for step in exit_path {
        at = destination(world, at, step)
            .ok_or_else(|| Failure::new(7, "exit route has no landing"))?;
        paced_probe(&mut client, step, basis.position(at), 7).await?;
    }
    paced_probe(&mut client, StepDirection::West, basis.position(exit), 7).await?;
    let baseline_ground = world
        .base()
        .ground_speed(neighbour.x, neighbour.y, neighbour.floor);
    assert_outside_pace(&mut client, world, exit, baseline_ground, baseline_wait).await?;
    let saved_position = client.world_spatial().actor_position;
    let outside_speed = discovery_speed(&mut client, 7).await?;
    evidence(&format!(
        "W12_SPEED completed={speed} outside_completed_region={outside_speed} position={exit:?}"
    ));
    if outside_speed != expected_speed {
        return Err(Failure::new(
            7,
            format!(
                "permanent-discovery-speed={outside_speed};expected={expected_speed};position={exit:?}"
            ),
        ));
    }
    log_command_send(
        &mut client,
        oteryn_protocol_oteryn::logout::COMMAND_TYPE_LOGOUT_INTENT,
    );
    harness_support::asserted_logout(&mut client, clients.url)
        .await
        .map_err(|error| Failure::new(7, error.to_string()))?;
    client_row_w12::check_closed_session_events(&mut client)
        .map_err(|error| Failure::new(7, error.to_string()))?;
    drop(client);

    let mut fresh = CheckedClient::admit(clients, 0xb9).await.map_err(|error| {
        verdict::record_error(verdict::IndexedError::as_error(&error));
        let mut failure = Failure::new(7, format!("fresh-admission={error}"));
        failure.source = Some(error);
        failure
    })?;
    if fresh.join_snapshot().game_session_id == first_session
        || fresh.world_spatial().actor_position != saved_position
    {
        return Err(Failure::new(
            7,
            "fresh admission did not restore the exact saved position",
        ));
    }
    client_row_w12::assert_saved_position(clients, exit)
        .await
        .map_err(|error| Failure::new(7, error.to_string()))?;
    let fresh_custody = client_row_w12::funding_custody(clients)
        .await
        .map_err(|error| Failure::new(7, error.to_string()))?;
    if fresh_custody != funded_custody {
        return Err(Failure::new(
            7,
            "W12 committed stack identities or custody changed across relog",
        ));
    }
    assert_outside_pace(&mut fresh, world, exit, baseline_ground, baseline_wait).await?;
    let fresh_speed = discovery_speed(&mut fresh, 7).await?;
    let fresh_inventory = fresh.session_mut().inventory();
    if fresh_speed != expected_speed
        || wallet(clients, 7).await? != goal_wallet
        || !fresh_inventory.is_some_and(|fresh| same_inventory_contents(&funded_inventory, fresh))
    {
        return Err(Failure::new(
            7,
            format!(
                "durable speed={fresh_speed};expected={expected_speed}; check bank and inventory"
            ),
        ));
    }
    assert_outside_pace(&mut fresh, world, exit, baseline_ground, baseline_wait).await?;

    // Boss Lairs publishes discovery and funding on an in-area Query.
    let entry = TilePos {
        x: 33789,
        y: 31106,
        floor: -9,
    };
    let landing = TilePos {
        x: 33754,
        y: 31158,
        floor: -7,
    };
    if destination(world, entry, StepDirection::East) != Some(landing)
        || membership(world, landing) != Some((area, subarea))
    {
        return Err(Failure::new(
            7,
            "authored Boss Lairs re-entry is unavailable",
        ));
    }
    let mut path = find_route(
        exit,
        |at| at == entry,
        |at, direction| {
            let next = destination(world, at, direction)?;
            ((33480..=34000).contains(&next.x) && (31070..=31430).contains(&next.y)).then_some(next)
        },
    )
    .map_err(|visited| {
        Failure::new(
            7,
            format!("no route from {exit:?} to {entry:?}; visited {visited} tiles"),
        )
    })?;
    path.push(StepDirection::East);
    follow_relog_route(&mut fresh, world, exit, path).await?;
    let fresh_map = query(&mut fresh, 7).await?;
    if !matches_relog(&retained, &fresh_map) {
        return Err(Failure::new(
            7,
            format!("fresh Boss Lairs reply changed: {retained:?} -> {fresh_map:?}"),
        ));
    }
    verify_queued_funding_after_relog(clients, area, subarea, &fresh_map)
        .await
        .map_err(|error| Failure::new(7, error.to_string()))?;
    verify_funding_receipt(clients, first_session.as_bytes(), donate_goal_id, area).await?;
    let saved_pool = fresh_map.pool;

    let in_boss_lairs = |at| membership(world, at) == Some((area, subarea));
    let return_to_probe = route_avoiding(world, landing, |at| at == origin, in_boss_lairs)
        .ok_or_else(|| Failure::new(7, "no fresh route to the original speed probe"))?;
    follow_relog_route(&mut fresh, world, landing, return_to_probe).await?;
    let basis =
        spatial_basis::current(&mut fresh).map_err(|error| Failure::new(7, error.to_string()))?;
    let relog_wait = paced_probe(&mut fresh, direction, basis.position(neighbour), 7).await?;
    if relog_wait != completed_wait {
        return Err(Failure::new(
            7,
            format!("fresh in-area cadence was {relog_wait} ms; expected {completed_wait} ms"),
        ));
    }
    let mut path = route_avoiding(world, neighbour, |at| at == approach, in_boss_lairs)
        .ok_or_else(|| Failure::new(7, "no fresh route back to the authored exit"))?;
    path.push(StepDirection::West);
    follow_relog_route(&mut fresh, world, neighbour, path).await?;
    log_command_send(
        &mut fresh,
        oteryn_protocol_oteryn::logout::COMMAND_TYPE_LOGOUT_INTENT,
    );
    harness_support::asserted_logout(&mut fresh, clients.url)
        .await
        .map_err(|error| Failure::new(7, error.to_string()))?;
    client_row_w12::check_closed_session_events(&mut fresh)
        .map_err(|error| Failure::new(7, error.to_string()))?;
    evidence(&format!(
        "W12_SPEED initial={initial_speed} completed={speed} after_donation={donated_speed} outside={outside_speed} relog={fresh_speed} step_wait_ms_initial={baseline_wait} step_wait_ms_completed={completed_wait} step_wait_ms_after_donation={donated_wait} durable_pool={saved_pool}"
    ));
    Ok(())
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let result =
        verdict::indexed_timeout(Duration::from_secs(360), verdict::observe(journey(clients)))
            .await;
    match result {
        Ok(Ok(())) => evidence(&format!(
            "e2e_all scenario=W12.full status=PASS seconds={:.3}",
            started.elapsed().as_secs_f64()
        )),
        Ok(Err(error)) => {
            evidence(&format!(
                "W12_CHECK step={} FAIL observed={}",
                error.step, error.observed
            ));
            evidence(&format!(
                "e2e_all scenario=W12.full status=FAIL seconds={:.3}",
                started.elapsed().as_secs_f64(),
            ));
        }
        Err(_) => evidence(&format!(
            "e2e_all scenario=W12.full status=FAIL seconds={:.3} evidence=step-timeout",
            started.elapsed().as_secs_f64()
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn donation_charges_coins_before_bank_and_preserves_nested_items() {
        let wallet = |coins, bank, nested: &str| Wallet {
            coins,
            bank,
            non_coin_entries: vec![nested.into()],
        };
        let before = wallet(50, 10_000_001, "unchanged");
        let first = wallet(49, 10_000_001, "unchanged");
        let goal = wallet(0, 50, "unchanged");
        assert!(debit_matches(&before, &first, 1));
        assert!(debit_matches(&first, &goal, 10_000_000));
        assert!(!debit_matches(
            &before,
            &wallet(50, 10_000_000, "unchanged"),
            1
        ));
        assert!(!debit_matches(
            &first,
            &wallet(0, 51, "unchanged"),
            10_000_000
        ));
        assert!(!debit_matches(&first, &wallet(0, 50, "moved"), 10_000_000));
    }

    #[test]
    fn intent_encoder_and_durable_comparison_cover_the_wire_facts() {
        assert_eq!(
            wire::decode_request(wire::COMMAND_TYPE_CYCLOPEDIA_INTENT, &intent(4, 1, 7)),
            Ok(wire::MapIntent {
                operation: 4,
                amount: 7
            })
        );
        assert!(
            wire::decode_request(wire::COMMAND_TYPE_CYCLOPEDIA_INTENT, &intent(1, 2, 0)).is_err()
        );
        let state = wire::MapResult {
            code: 0,
            revision: 1,
            discovered: false,
            found: 0,
            area_percent: 0,
            pool: 0,
            epoch: 0,
            improved: false,
            visible: Vec::new(),
        };
        let mut refusal = state.clone();
        refusal.code = 4;
        refusal.revision = 2;
        assert!(stable(&state, &refusal));
        refusal.pool = 1;
        assert!(!stable(&state, &refusal));
    }

    #[test]
    fn relog_rejects_each_wrong_discovery_or_funding_field() {
        let expected = wire::MapResult {
            code: 0,
            revision: 12,
            discovered: true,
            found: 7,
            area_percent: 100,
            pool: 10_000_001,
            epoch: 5,
            improved: false,
            visible: Vec::new(),
        };
        assert!(matches_relog(&expected, &expected));
        let corruptions: [fn(&mut wire::MapResult); 9] = [
            |value| value.code = 3,
            |value| value.revision -= 1,
            |value| value.discovered = false,
            |value| value.found -= 1,
            |value| value.area_percent -= 1,
            |value| value.pool -= 1,
            |value| value.epoch += 1,
            |value| value.improved = true,
            |value| value.visible.push((33713, 31185, 7)),
        ];
        for corrupt in corruptions {
            let mut observed = expected.clone();
            corrupt(&mut observed);
            assert!(!matches_relog(&expected, &observed), "{observed:?}");
        }
    }
}
