//! P09 client replay: drive the daily-reward panel with the current journey's wire replies.
use super::*;
use oteryn_dev_client::client_runtime::daily_reward::{
    DailyRewardCommand, DailyRewardReply, decode_reply,
};
use oteryn_protocol_oteryn::daily_reward as wire;

use sha2::{Digest, Sha256};
#[path = "p09_wire.rs"]
mod p09_wire;
use p09_wire::{Tap, Transcript};

const CAPABILITIES: &[u32] = &[4, 6, 11, 12, 14, 15, 18, 21, 30, 182, 371, 508];
type LiveClient = oteryn_dev_client::DevClientSession<Tap<oteryn_dev_client::TcpTlsStream>>;

async fn journey(clients: &SeamClients<'_>) -> TestResult {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let generation = load_world_generation(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let world = &generation.bundle;
    let trace = Transcript::default();
    let mut client = connect_character_on(clients, 0x2b, 1, CAPABILITIES, |stream| {
        Tap(stream, trace.clone())
    })
    .await?;
    let session = client.join_snapshot().game_session_id;
    let before = reward_state(clients).await?;
    let mut capacity =
        harness_support::capacity_baseline(clients, &client, &generation.native, 1, &before.6)
            .await?;
    let start = tile(client.world_spatial().actor_position)?;
    let shrine = full_row_p09::shrine_tile(world, start)?;
    let path = route(world, start, |at| {
        require_shrine_reach(at, shrine).is_ok() && shrine_exit(world, at, shrine).is_some()
    })
    .ok_or("no route to the daily shrine")?;
    let route_steps: Vec<_> = path.iter().map(|direction| *direction as u8).collect();
    for direction in path {
        harness_support::route_step(&mut client, world, direction).await?;
    }
    let refusal_position = tile(client.world_spatial().actor_position)?;
    require_shrine_reach(refusal_position, shrine)?;
    evidence(&format!(
        "P09_TARGET placement=oteryn:placement/daily-reward-shrine shrine={shrine:?} actor={refusal_position:?}"
    ));
    let inventory = client
        .inventory()
        .ok_or("P09 inventory snapshot missing")?
        .clone();
    if before.3 {
        return Err("daily refusal needs a character with no prior claims".into());
    }
    let query = daily_command(&mut client, wire::COMMAND_TYPE_DAILY_REWARD_QUERY).await?;
    require_fresh_unopened_wall(query.status, &query.payload)?;
    require_unchanged_inventory(&mut client, &inventory, Some(&mut capacity))?;
    capacity.require_admission_capacity()?;
    let details = daily_command(&mut client, wire::details::COMMAND_TYPE).await?;
    if details.status != CommandStatus::Accepted || details.server_sequence <= query.server_sequence
    {
        return Err("daily catalogue did not arrive as an accepted live reply".into());
    }
    let claim = daily_command(&mut client, wire::COMMAND_TYPE_DAILY_REWARD_CLAIM).await?;
    require_refusal(&claim)?;
    let after = daily_command(&mut client, wire::COMMAND_TYPE_DAILY_REWARD_QUERY).await?;
    if details.server_sequence >= claim.server_sequence
        || claim.server_sequence >= after.server_sequence
    {
        return Err("daily capture sequences did not advance".into());
    }
    if after.status != CommandStatus::Accepted || after.payload != query.payload {
        return Err("unopened claim changed the server wall".into());
    }
    unchanged_rewards(&before, &reward_state(clients).await?)?;
    if tile(client.world_spatial().actor_position)? != refusal_position {
        return Err("actor moved between refusal and shrine use".into());
    }
    // The shipped play loop queries Returner once when capability 182 initializes.
    // Capture its real read so replay can start the ordinary play loop unmodified.
    daily_command(&mut client, wire::returner::QUERY).await?;
    use oteryn_dev_client::client_runtime::daily_reward::send_frame;
    let (shrine_use, ready) = send_frame(client.session_mut(), &DailyRewardCommand::Query).await?;
    log_shrine_use(shrine_use.as_ref());
    require_shrine_commit(shrine_use.as_ref())?;
    let refreshed_details = daily_command(&mut client, wire::details::COMMAND_TYPE).await?;
    let (out, back, outside) = shrine_exit(world, refusal_position, shrine)
        .ok_or("no exact single-step route out of shrine reach and back")?;
    harness_support::route_step(&mut client, world, out).await?;
    let outside_claim = daily_command(&mut client, wire::COMMAND_TYPE_DAILY_REWARD_CLAIM).await?;
    require_refusal(&outside_claim)?;
    unchanged_rewards(&before, &reward_state(clients).await?)?;
    let (outside_use, outside_wall) =
        send_frame(client.session_mut(), &DailyRewardCommand::Query).await?;
    let outside_use = outside_use.ok_or("outside query omitted shrine use")?;
    log_shrine_use(Some(&outside_use));
    use oteryn_protocol_oteryn::world_object::UseDisposition;
    if outside_use.status != CommandStatus::Accepted
        || outside_use.disposition != UseDisposition::TooFar
    {
        return Err(format!("expected a typed TooFar shrine use, got {outside_use:?}").into());
    }
    require_fresh_unopened_wall(outside_wall.status, &outside_wall.payload)?;
    let outside_details = daily_command(&mut client, wire::details::COMMAND_TYPE).await?;
    if outside_details.status != CommandStatus::Accepted
        || outside_details.payload != details.payload
    {
        return Err("outside shrine refresh changed the reward catalogue".into());
    }
    harness_support::route_step(&mut client, world, back).await?;
    let (shrine_use, refresh) =
        send_frame(client.session_mut(), &DailyRewardCommand::Query).await?;
    log_shrine_use(shrine_use.as_ref());
    require_shrine_commit(shrine_use.as_ref())?;
    let refresh_catalogue = daily_command(&mut client, wire::details::COMMAND_TYPE).await?;
    let expected_ready = wire::DailyRewardWall {
        lane_day: 1,
        streak: 0,
        jokers: 1,
        claimed: false,
        claim_enabled: true,
    };
    if ready.server_sequence <= after.server_sequence
        || refreshed_details.server_sequence <= ready.server_sequence
        || refresh.server_sequence <= refreshed_details.server_sequence
        || refresh_catalogue.server_sequence <= refresh.server_sequence
        || refreshed_details.status != CommandStatus::Accepted
        || refresh_catalogue.status != CommandStatus::Accepted
        || refreshed_details.payload != details.payload
        || refresh_catalogue.payload != details.payload
    {
        return Err("playable open or refresh catalogue did not match the live baseline".into());
    }
    for reply in [&ready, &refresh] {
        if reply.status != CommandStatus::Accepted
            || decode_reply(DailyRewardCommand::Query, &reply.payload)?
                != DailyRewardReply::Wall(expected_ready)
        {
            return Err(format!("playable shrine query did not enable claim: {reply:?}").into());
        }
    }
    harness_support::asserted_logout(&mut client, clients.url).await?;
    require_unchanged_inventory(&mut client, &inventory, Some(&mut capacity))?;
    capacity.require_admission_capacity()?;
    let mut transcript = trace.take()?;
    // The TLS recording starts at ClientBootstrap. Drop the admission credential.
    if transcript.first().is_none_or(|(outgoing, _)| !outgoing) {
        return Err("P09 missing captured bootstrap".into());
    }
    transcript.remove(0);
    drop(client);
    let mut client = connect_character_on(clients, 0x2c, 1, CAPABILITIES, |stream| {
        Tap(stream, Transcript::default())
    })
    .await?;
    let relog_durable = reward_state(clients).await?;
    unchanged_rewards(&before, &relog_durable)?;
    let mut capacity = harness_support::capacity_baseline(
        clients,
        &client,
        &generation.native,
        1,
        &relog_durable.6,
    )
    .await?;
    if client.join_snapshot().game_session_id == session {
        return Err("daily relog reused the original session".into());
    }
    require_shrine_reach(tile(client.world_spatial().actor_position)?, shrine)?;
    if client.inventory() != Some(&inventory) {
        return Err("P09 relog changed the inventory".into());
    }
    let persisted = daily_command(&mut client, wire::COMMAND_TYPE_DAILY_REWARD_QUERY).await?;
    unchanged_rewards(&before, &reward_state(clients).await?)?;
    if persisted.status != CommandStatus::Accepted || persisted.payload != query.payload {
        return Err(format!(
            "daily wall differed after relog: before_status={:?} before_payload={:02x?} relog_status={:?} relog_payload={:02x?}",
            query.status, query.payload, persisted.status, persisted.payload
        ).into());
    }
    harness_support::asserted_logout(&mut client, clients.url).await?;
    require_unchanged_inventory(&mut client, &inventory, Some(&mut capacity))?;
    capacity.require_admission_capacity()?;
    evidence("P09_CHECK relog reward and nested custody assertions reached");

    let root = required("E2E_ALL_CAPTURE_DIR")?;
    let output = std::process::Command::new("mktemp")
        .arg("-d")
        .arg(format!("{root}/p09.XXXXXXXXXX"))
        .output()?;
    if !output.status.success() {
        return Err("could not create private daily capture directory".into());
    }
    let dir = std::path::PathBuf::from(String::from_utf8(output.stdout)?.trim_end());
    let capture = serde_json::json!({
        "character": clients.characters[1],
        "capabilities": CAPABILITIES,
        "session": session.as_bytes(),
        "route": route_steps,
        "departure": out as u8,
        "return": back as u8,
        "outside": [i32::try_from(outside.x)?, i32::try_from(outside.y)?, -i32::from(outside.floor)],
        "shrine_position": [i32::try_from(refusal_position.x)?, i32::try_from(refusal_position.y)?, -i32::from(refusal_position.floor)],
        "transcript": transcript,
    });
    let file = dir.join("transcript.json");
    let capture = serde_json::to_vec(&capture)?;
    std::io::Write::write_all(&mut std::fs::File::create_new(&file)?, &capture)?;
    let digest = Sha256::digest(&capture)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    evidence(&format!(
        "P09_CAPTURE session={session:?} directory={dir:?} records={} sha256={digest}",
        transcript.len()
    ));
    let replay_binary = required("P09_REPLAY_BINARY")?;
    let replay_output = tokio::task::spawn_blocking(move || {
        std::process::Command::new("timeout")
            .args([
                "60",
                &replay_binary,
                "bevy_shell::game_ui::reward_wall::tests::p09_live_reward_wall_replay",
                "--ignored",
                "--exact",
            ])
            .env("P09_LIVE_CAPTURE", file)
            .env("P09_LIVE_CAPTURE_SHA256", digest)
            .output()
    })
    .await??;
    std::io::Write::write_all(
        &mut std::fs::File::create_new(dir.join("replay.stdout"))?,
        &replay_output.stdout,
    )?;
    std::io::Write::write_all(
        &mut std::fs::File::create_new(dir.join("replay.stderr"))?,
        &replay_output.stderr,
    )?;
    let stdout = String::from_utf8_lossy(&replay_output.stdout);
    if !replay_output.status.success()
        || !stdout.lines().any(|line| {
            line.starts_with("test ") && line.ends_with("::p09_live_reward_wall_replay ... ok")
        })
        || !stdout.contains("test result: ok. 1 passed; 0 failed;")
    {
        return Err(format!(
            "playable Reward Wall replay failed (session {session:?}): {stdout} {}",
            String::from_utf8_lossy(&replay_output.stderr)
        )
        .into());
    }
    evidence(&format!(
        "P09_REPLAY directory={dir:?} status=PASS session={session:?} {}",
        stdout
            .lines()
            .filter(|line| line.starts_with("test "))
            .collect::<Vec<_>>()
            .join(" | ")
    ));
    Ok(())
}

pub(super) fn log_shrine_use(result: Option<&oteryn_dev_client::native_session::UseOutcome>) {
    if let Some(reply) = result {
        evidence(&format!(
            "P09_SHRINE command_id={} server_sequence={} status={:?} disposition={:?}",
            reply.command_id, reply.result_server_sequence, reply.status, reply.disposition
        ));
    }
}

fn require_shrine_commit(
    result: Option<&oteryn_dev_client::native_session::UseOutcome>,
) -> TestResult {
    use oteryn_protocol_oteryn::world_object::UseDisposition;
    if !result.is_some_and(|frame| {
        frame.status == CommandStatus::Accepted && frame.disposition == UseDisposition::Committed
    }) {
        return Err(format!("playable shrine use did not commit: {result:?}").into());
    }
    Ok(())
}

pub(super) fn require_unchanged_inventory<S: oteryn_dev_client::native_session::SessionStream>(
    client: &mut oteryn_dev_client::DevClientSession<S>,
    before: &oteryn_dev_client::CharacterInventory,
    mut capacity: Option<&mut harness_support::CapacityAssertions>,
) -> TestResult {
    use oteryn_dev_client::SessionEvent;
    for frame in client.take_events() {
        if let SessionEvent::InventoryCapacity(delta) = &frame
            && let Some(assertions) = capacity.as_deref_mut()
        {
            assertions.observe_capacity(delta.value, delta.server_sequence, &mut None)?;
        }
        if (capacity.is_some() && frame.domain_id() == wire::STATE_DOMAIN_DAILY_REWARD)
            || matches!(
                frame,
                SessionEvent::Inventory(_)
                    | SessionEvent::ContainerViews(_)
                    | SessionEvent::OpenContainer(_)
            )
        {
            return Err(format!("unexpected P09 custody frame: {frame:?}").into());
        }
    }
    if client.inventory() != Some(before) {
        return Err("P09 changed character inventory".into());
    }
    Ok(())
}

#[test]
fn p09_rejects_refused_shrine_even_if_wall_stays_enabled() {
    use oteryn_protocol_oteryn::world_object::UseDisposition;
    let mut frame = oteryn_dev_client::native_session::UseOutcome {
        command_id: 1,
        status: CommandStatus::Accepted,
        disposition: UseDisposition::Committed,
        result_server_sequence: 2,
        world_spatial_delta: None,
        world_object_overlay_delta: None,
        gate_message_id: None,
    };
    assert!(require_shrine_commit(Some(&frame)).is_ok());
    frame.disposition = UseDisposition::TooFar;
    assert!(require_shrine_commit(Some(&frame)).is_err());
    assert!(require_shrine_commit(None).is_err());
}

fn shrine_exit(
    world: &BundleWorld,
    actor: TilePos,
    shrine: TilePos,
) -> Option<(StepDirection, StepDirection, TilePos)> {
    [
        (StepDirection::North, StepDirection::South),
        (StepDirection::East, StepDirection::West),
        (StepDirection::South, StepDirection::North),
        (StepDirection::West, StepDirection::East),
    ]
    .into_iter()
    .find_map(|(out, back)| {
        let outside = destination(world, actor, out)?;
        (outside.floor == shrine.floor
            && outside
                .x
                .abs_diff(shrine.x)
                .max(outside.y.abs_diff(shrine.y))
                == 2
            && destination(world, outside, back) == Some(actor))
        .then_some((out, back, outside))
    })
}

fn require_shrine_reach(actor: TilePos, shrine: TilePos) -> TestResult {
    if actor.floor != shrine.floor || actor.x.abs_diff(shrine.x).max(actor.y.abs_diff(shrine.y)) > 1
    {
        return Err(
            format!("refusal occurred outside shrine reach: {actor:?} -> {shrine:?}").into(),
        );
    }
    Ok(())
}

pub(super) type RewardState = (i64, i64, i16, bool, Option<String>, Option<String>, String);

pub(super) async fn reward_state(clients: &SeamClients<'_>) -> TestResult<RewardState> {
    use sqlx::Connection;
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    Ok(sqlx::query_as(
        "WITH RECURSIVE roots AS (
          SELECT item_instance_id, to_jsonb(b) AS location
            FROM game_item_container_slots b
            WHERE character_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid
          UNION ALL
          SELECT item_instance_id, to_jsonb(e) FROM game_character_equipment_slots e
            WHERE character_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid
          UNION ALL
          SELECT n.item_instance_id, to_jsonb(n)
            FROM game_item_character_inbox_locations p
            JOIN game_item_instances i USING (item_instance_id, world_id)
            JOIN game_item_nested_entries n ON n.parent_item_instance_id=p.item_instance_id
              AND n.world_id=p.world_id
            WHERE p.character_id=encode($1,'hex')::uuid AND p.world_id=encode($2,'hex')::uuid
              AND i.definition_production_key='oteryn:item.tibia.i23721'
        ), edges AS (
          SELECT item_instance_id, parent_item_instance_id, to_jsonb(c) AS location
            FROM game_item_container_entries c WHERE world_id=encode($2,'hex')::uuid
          UNION ALL
          SELECT item_instance_id, parent_item_instance_id, to_jsonb(n)
            FROM game_item_nested_entries n WHERE world_id=encode($2,'hex')::uuid
        ), carried AS (
          SELECT item_instance_id, location, ARRAY[item_instance_id] AS path, false AS cycle
            FROM roots
          UNION ALL
          SELECT e.item_instance_id, e.location, c.path || e.item_instance_id,
                 e.item_instance_id = ANY(c.path)
            FROM carried c JOIN edges e ON e.parent_item_instance_id=c.item_instance_id
            WHERE NOT c.cycle
        )
        SELECT
          coalesce((SELECT balance FROM game_character_cosmetic_tokens WHERE character_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid),0),
          coalesce((SELECT balance FROM game_character_bounty_reroll_tokens WHERE character_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid),0),
          coalesce((SELECT balance FROM game_account_prey_wildcards WHERE account_id=$3::text::uuid AND world_id=encode($2,'hex')::uuid),0::smallint),
          EXISTS(SELECT 1 FROM game_character_daily_reward_claims WHERE character_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid),
          (SELECT to_jsonb(j)::text FROM game_account_daily_reward_jokers j
             WHERE account_id=$3::text::uuid AND world_id=encode($2,'hex')::uuid),
          (SELECT jsonb_agg(to_jsonb(e) ORDER BY entry_id)::text
             FROM game_account_daily_reward_joker_entries e
             WHERE account_id=$3::text::uuid AND world_id=encode($2,'hex')::uuid),
          (SELECT coalesce(jsonb_agg(jsonb_build_array(c.location, to_jsonb(i))
                    ORDER BY c.item_instance_id), '[]'::jsonb)::text
             FROM carried c JOIN game_item_instances i USING(item_instance_id)
             WHERE i.world_id=encode($2,'hex')::uuid)",
    )
    .bind(clients.characters[1].as_slice())
    .bind(clients.world.as_slice())
    .bind(&clients.accounts[1])
    .fetch_one(&mut db)
    .await?)
}

fn unchanged_rewards(before: &RewardState, after: &RewardState) -> TestResult {
    if before != after {
        return Err(format!("unopened claim changed rewards: {before:?} -> {after:?}").into());
    }
    Ok(())
}

fn require_refusal(frame: &oteryn_dev_client::native_session::GatedCommandResult) -> TestResult {
    let DailyRewardReply::Result(result) = decode_reply(DailyRewardCommand::Claim, &frame.payload)?
    else {
        return Err("expected a typed daily claim result".into());
    };
    if frame.status != CommandStatus::Rejected
        || result.disposition != 4
        || result.transaction_id.is_some()
    {
        return Err(format!("expected shrine claim refusal, got {frame:?}").into());
    }
    Ok(())
}

async fn daily_command(
    client: &mut LiveClient,
    command: u32,
) -> TestResult<oteryn_dev_client::native_session::GatedCommandResult> {
    let result = client
        .session_mut()
        .gated_command(wire::CAPABILITY_DAILY_REWARD_V2, command, &[])
        .await?;
    if result.status != CommandStatus::Accepted {
        evidence(&format!(
            "P09_REFUSAL kind={command} command_id={} server_sequence={} status={:?} payload={:02x?}",
            result.command_id, result.server_sequence, result.status, result.payload
        ));
    }
    Ok(result)
}

fn require_fresh_unopened_wall(status: CommandStatus, payload: &[u8]) -> TestResult {
    let expected = wire::DailyRewardWall {
        lane_day: 1,
        streak: 0,
        jokers: 1,
        claimed: false,
        claim_enabled: false,
    };
    if status != CommandStatus::Accepted
        || decode_reply(DailyRewardCommand::Query, payload)? != DailyRewardReply::Wall(expected)
    {
        return Err(format!("expected fresh unopened wall, got {status:?} {payload:02x?}").into());
    }
    Ok(())
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) -> bool {
    let result =
        verdict::indexed_timeout(Duration::from_secs(120), verdict::observe(journey(clients)))
            .await;
    match &result {
        Ok(Ok(())) => evidence(
            "e2e_all scenario=P09.client status=PASS evidence=native-replay-and-durable-refusal",
        ),
        Ok(Err(error)) => evidence(&format!(
            "e2e_all scenario=P09.client status=FAIL evidence={error}"
        )),
        Err(_) => evidence("e2e_all scenario=P09.client status=FAIL evidence=timeout"),
    }
    matches!(result, Ok(Ok(_)))
}

#[test]
fn p09_rejects_incorrect_fresh_wall_values() -> TestResult {
    for (day, streak, jokers, valid) in [
        (1, 0, 1, true),
        (2, 0, 1, false),
        (1, 1, 1, false),
        (1, 0, 2, false),
    ] {
        let wall = wire::DailyRewardWall {
            lane_day: day,
            streak,
            jokers,
            claimed: false,
            claim_enabled: false,
        }
        .encode()
        .map_err(|error| format!("{error:?}"))?;
        assert_eq!(
            require_fresh_unopened_wall(CommandStatus::Accepted, &wall).is_ok(),
            valid
        );
    }
    Ok(())
}

#[test]
fn p09_rejects_unintended_grants() {
    let empty_custody = || "[]".to_owned();
    let before = (0, 0, 0, false, None, None, empty_custody());
    for after in [
        (2, 0, 0, false, None, None, empty_custody()),
        (0, 1, 0, false, None, None, empty_custody()),
        (0, 0, 1, false, None, None, empty_custody()),
        (0, 0, 0, true, None, None, empty_custody()),
        (
            0,
            0,
            0,
            false,
            Some("materialized joker".into()),
            None,
            empty_custody(),
        ),
        (
            0,
            0,
            0,
            false,
            None,
            Some("grant ledger entry".into()),
            empty_custody(),
        ),
        (0, 0, 0, false, None, None, "changed nested item".into()),
    ] {
        assert!(unchanged_rewards(&before, &after).is_err());
    }
    assert!(unchanged_rewards(&before, &before).is_ok());
}

#[test]
fn p09_rejects_out_of_reach_refusal() {
    let shrine = TilePos {
        x: 10,
        y: 10,
        floor: -7,
    };
    assert!(require_shrine_reach(TilePos { x: 11, ..shrine }, shrine).is_ok());
    assert!(require_shrine_reach(TilePos { x: 12, ..shrine }, shrine).is_err());
    assert!(
        require_shrine_reach(
            TilePos {
                floor: -6,
                ..shrine
            },
            shrine
        )
        .is_err()
    );
}
