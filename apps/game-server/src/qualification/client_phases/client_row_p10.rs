//! P10 checks that Premium resting bonuses are independent of a live daily claim.
use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_dev_client::client_runtime::daily_reward::{
    DailyRewardCommand, DailyRewardReply, decode_reply, send,
};
use oteryn_dev_client::client_ui::rest_status::RestStatusPanel;
use oteryn_protocol_oteryn::{daily_reward, rest_status, world_object::UseDisposition};
use sqlx::Connection;
use std::io::Write;

async fn wall(client: &mut DevClientSession) -> TestResult<daily_reward::DailyRewardWall> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    loop {
        let reply = client
            .session_mut()
            .gated_command(
                daily_reward::CAPABILITY_DAILY_REWARD_V2,
                daily_reward::COMMAND_TYPE_DAILY_REWARD_QUERY,
                &[],
            )
            .await?;
        if reply.status != CommandStatus::Accepted {
            return Err(format!("P10 wall refused: {reply:?}").into());
        }
        match decode_reply(DailyRewardCommand::Query, &reply.payload)? {
            DailyRewardReply::Wall(wall) => return Ok(wall),
            // The server answers a query "unavailable" (5) while its durable view cannot
            // be read (a busy or not-yet-ready durability root); ask again.
            DailyRewardReply::Result(result)
                if result.disposition == 5 && tokio::time::Instant::now() < deadline =>
            {
                client.service_liveness(Duration::from_millis(250)).await?;
            }
            _ => return Err("P10 invalid wall".into()),
        }
    }
}

fn shrine_route(world: &BundleWorld, start: TilePos) -> TestResult<Vec<StepDirection>> {
    use crate::map::view::MapFacts;
    use oteryn_protocol_oteryn::world_map::MapDefinition;
    let content = crate::content::daily_reward::DailyRewardContent::catalogue()
        .ok_or("P10 daily catalogue missing")?;
    let index = provisioning::item_index()?;
    let references = content
        .shrine_source_ids
        .iter()
        .map(|id| provisioning::item_reference(&index, *id))
        .collect::<TestResult<Vec<_>>>()?;
    let facts = world.facts().pinned();
    let shrine = world.base().tiles()
        .filter(|(floor, x, y, _)| *floor == start.floor && start.x.abs_diff(*x) <= 160 && start.y.abs_diff(*y) <= 160)
        .filter_map(|(floor, x, y, data)| {
            let at = TilePos { floor, x, y };
            data.ids().iter().zip(data.depths()).filter(|(_, depth)| **depth == 0)
                .enumerate().any(|(ordinal, (id, _))| {
                    u8::try_from(ordinal).ok().and_then(|n| facts.base_entry(at, n, *id))
                        .is_some_and(|entry| matches!(entry.definition, MapDefinition::Item(reference) if references.contains(&reference)))
                }).then_some(at)
        })
        .min_by_key(|at| (start.x.abs_diff(at.x).max(start.y.abs_diff(at.y)), *at))
        .ok_or("P10 no daily shrine on the starting floor")?;
    route(world, start, |at| {
        at.floor == shrine.floor
            && at.x.abs_diff(shrine.x).max(at.y.abs_diff(shrine.y)) <= 1
            && world
                .base()
                .tile(at.x, at.y, at.floor)
                .is_some_and(|data| data.protection_zone())
    })
    .ok_or_else(|| format!("P10 no resting approach to shrine {shrine:?}").into())
}

async fn capture_status(
    client: &mut DevClientSession,
    root: &Path,
) -> TestResult<std::path::PathBuf> {
    let session = client.join_snapshot().game_session_id;
    let reply = client
        .session_mut()
        .gated_command(
            rest_status::CAPABILITY_REST_STATUS_V1,
            rest_status::COMMAND_TYPE_REST_STATUS_QUERY,
            &[],
        )
        .await?;
    if reply.status != CommandStatus::Accepted || reply.server_sequence == 0 {
        return Err(format!("P10 rest status refused: {reply:?}").into());
    }
    let path = root.join(format!(
        "p10-{}-{}.bin",
        uuid_text(session.as_bytes()),
        reply.server_sequence
    ));
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)?
        .write_all(&reply.payload)?;
    evidence(&format!(
        "P10_CAPTURE session={} command_id={} server_sequence={} file={}",
        uuid_text(session.as_bytes()),
        reply.command_id,
        reply.server_sequence,
        path.display()
    ));
    Ok(path)
}

fn replay(captures: &[std::path::PathBuf; 3]) -> TestResult {
    let mut panel = RestStatusPanel {
        selected: true,
        ..Default::default()
    };
    for (streak, path) in [0, 1, 1].into_iter().zip(captures) {
        if !panel.finish(true, &std::fs::read(path)?) {
            return Err(format!("P10 client reducer rejected streak {streak}").into());
        }
        // Global's Winter Update 2026 ties bonuses to account type.
        // https://www.tibiawiki.com.br/wiki/Daily_Reward_System#Áreas_de_Descanso
        let expected = rest_status::RestStatus {
            inside_resting_area: true,
            streak,
            food_remaining_ms: 0,
            health_multiplier: 2,
            mana_multiplier: 2,
            stamina: true,
            soul: true,
        };
        if panel.snapshot != Some(expected) {
            return Err(
                format!("P10 replay expected {expected:?}, got {:?}", panel.snapshot).into(),
            );
        }
    }
    Ok(())
}

async fn journey(clients: &SeamClients<'_>, world: &BundleWorld) -> TestResult<String> {
    let root =
        std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("P10 fresh capture directory required")?;
    let root = Path::new(&root);
    let _ = required("NODE_BOOT_CONTROL_SOCKET")?;
    let dedicated = character_prep::dedicated_character(clients, "NODE_BOOT_P10_ACCOUNT").await?;
    let scope = dedicated.clients(clients);
    let clients = &scope;
    let world_id = uuid_text(&clients.world);
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let mut client = connect_character(clients, 0x2c, 0).await?;
    let start = tile(client.world_spatial().actor_position)?;
    let path = shrine_route(world, start)?;
    walk(&mut client, world, &path).await?;
    let resting_tile = tile(client.world_spatial().actor_position)?;
    let before_claim = capture_status(&mut client, root).await?;
    let before = wall(&mut client).await?;
    if before.claimed || before.streak != 0 {
        return Err(format!("P10 unexpected pre-claim wall: {before:?}").into());
    }
    let opened = client
        .session_mut()
        .use_object(b"oteryn:placement/daily-reward-shrine", 0)
        .await?;
    let ready = wall(&mut client).await?;
    if opened.disposition != UseDisposition::Committed
        || !ready.claim_enabled
        || ready.claimed
        || ready.streak != 0
        || ready.lane_day != before.lane_day
    {
        return Err(format!("P10 shrine {resting_tile:?}: {opened:?}, {ready:?}").into());
    }
    let reply = send(client.session_mut(), &DailyRewardCommand::Claim).await?;
    let after_claim = capture_status(&mut client, root).await?;
    let persisted = wall(&mut client).await?;
    if reply.status != CommandStatus::Accepted
        || !matches!(reply.reply, Some(DailyRewardReply::Result(r)) if r.disposition == 1 && r.transaction_id.is_some())
        || !persisted.claimed
        || persisted.claim_enabled
        || persisted.streak != 1
    {
        return Err(format!("P10 first claim: {reply:?}, {persisted:?}").into());
    }
    let previous = client.join_snapshot().game_session_id;
    let logout = client.session_mut().logout().await?;
    if logout.result != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted) {
        return Err(format!("P10 logout refused: {logout:?}").into());
    }
    drop(client);
    let mut client = connect_character(clients, 0x2d, 0).await?;
    if client.join_snapshot().game_session_id == previous
        || tile(client.world_spatial().actor_position)? != resting_tile
    {
        return Err("P10 streak or resting position did not survive relog".into());
    }
    let after_relog = capture_status(&mut client, root).await?;
    if wall(&mut client).await? != persisted {
        return Err("P10 daily wall did not survive relog".into());
    }
    let claims: Vec<(i64, i32, bool)> = sqlx::query_as(
        "SELECT reset_epoch::bigint, streak_after, premium
           FROM game_character_daily_reward_claims
          WHERE world_id=$1::uuid AND character_id=encode($2,'hex')::uuid
          ORDER BY reset_epoch LIMIT 2",
    )
    .bind(&world_id)
    .bind(clients.characters[0].as_slice())
    .fetch_all(&mut database)
    .await?;
    if claims != [(1, 1, true)] {
        return Err(format!("P10 durable claim epochs/streak/Premium: {claims:?}").into());
    }
    replay(&[before_claim, after_claim, after_relog])?;
    Ok(
        "one_wire_claim;streak=0,1,1;hp=2;mana=2;stamina=true;soul=true;relog=true;client_replay=3"
            .into(),
    )
}

pub(super) async fn run_packet(clients: &SeamClients<'_>, world: &BundleWorld) {
    match verdict::indexed_timeout(
        Duration::from_secs(120),
        verdict::observe(journey(clients, world)),
    )
    .await
    {
        Ok(Ok(observed)) => evidence(&format!(
            "e2e_all scenario=P10.client status=PASS evidence={observed}"
        )),
        Ok(Err(error)) => evidence(&format!(
            "e2e_all scenario=P10.client status=FAIL evidence={error}"
        )),
        Err(_) => evidence("e2e_all scenario=P10.client status=FAIL evidence=timeout"),
    }
}
