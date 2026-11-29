//! W17 client replay capture: the player opens the Svargrond catalogue and status, sends an
//! out-of-state Advance (refused with `WrongState`), then asks the Tibiadrome for its status and
//! tries to enter it. The raw `CommandResult` payloads the server sent are written byte for byte
//! (`Session::gated_command`); the native arena panel consumes them through `apply_result`
//! (`crates/client-ui/src/features/0170-arena/protocol.rs`, `tests/e2e_w17.rs`).
use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_protocol_oteryn::arena::{
    self as wire, ArenaAction, ArenaDisposition, DromeAction, DromeResult,
};

fn capture_digest(root: &std::path::Path) -> Result<String, Box<dyn std::error::Error>> {
    use sha2::{Digest, Sha256};
    let mut digest = Sha256::new();
    for name in [
        "w17-advance.bin",
        "w17-catalogue.bin",
        "w17-drome-after-refusal.bin",
        "w17-drome-enter.bin",
        "w17-drome-status.bin",
        "w17-expected.txt",
        "w17-relog-drome.bin",
        "w17-relog-status.bin",
        "w17-status.bin",
        "w17-status-after-refusal.bin",
    ] {
        let bytes = std::fs::read(root.join(name))?;
        digest.update((bytes.len() as u64).to_be_bytes());
        digest.update(bytes);
    }
    Ok(digest
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

fn capture(name: &str, bytes: &[u8]) -> TestResult {
    use std::io::Write;
    let root = required("E2E_ALL_CAPTURE_DIR")?;
    std::fs::File::create_new(Path::new(&root).join(name))?.write_all(bytes)?;
    Ok(())
}

async fn request(
    client: &mut DevClientSession,
    kind: u32,
    payload: &[u8],
    step: &str,
) -> TestResult<Vec<u8>> {
    let reply = client
        .session_mut()
        .gated_command(wire::CAPABILITY_ARENA_V1, kind, payload)
        .await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!(
            "step={step} command_id={} server_sequence={} status={:?} payload={:?}",
            reply.command_id, reply.server_sequence, reply.status, reply.payload
        )
        .into());
    }
    let mut bytes = Vec::new();
    bytes.extend_from_slice(client.join_snapshot().game_session_id.as_bytes());
    bytes.extend_from_slice(&reply.command_id.to_be_bytes());
    bytes.extend_from_slice(&reply.server_sequence.to_be_bytes());
    bytes.extend_from_slice(&(reply.status as u32).to_be_bytes());
    bytes.extend_from_slice(&reply.payload);
    capture(&format!("w17-{step}.bin"), &bytes)?;
    Ok(reply.payload)
}

async fn action(
    client: &mut DevClientSession,
    action: ArenaAction,
    step: &str,
) -> TestResult<Vec<u8>> {
    let payload = wire::encode_match_request(action)
        .map_err(|error| format!("step={step} encode: {error:?}"))?;
    request(client, wire::COMMAND_TYPE_ARENA_MATCH, &payload, step).await
}

fn state_text(result: &wire::ArenaResult) -> String {
    let s = result.state;
    format!(
        "{:?}|{}|{}|{}|{}|{}|{},{},{}",
        result.disposition,
        s.completed_rank,
        s.active_rank,
        s.pit,
        s.phase,
        s.remaining_seconds,
        s.claimed_masks[0],
        s.claimed_masks[1],
        s.claimed_masks[2]
    )
}

fn drome_text(result: &DromeResult) -> String {
    format!(
        "{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}",
        result.disposition,
        result.level,
        result.start,
        result.points,
        result.phase,
        result.wave,
        result.remaining,
        result.cooldown,
        result.rank,
        result.potions,
        result.rotation_ends
    )
}

async fn durable_state(
    clients: &SeamClients<'_>,
) -> TestResult<(Option<serde_json::Value>, Option<serde_json::Value>, i64)> {
    use sqlx::Connection;
    let mut conn = sqlx::PgConnection::connect(clients.url).await?;
    Ok(sqlx::query_as(
        "SELECT
           (SELECT body FROM game_character_arena_matches WHERE character_id = character.id),
           (SELECT body FROM game_character_tibiadrome WHERE character_id = character.id),
           (SELECT count(*) FROM game_arena_entry_receipts WHERE character_id = character.id)
         FROM (SELECT encode($1,'hex')::uuid AS id) character",
    )
    .bind(clients.characters[1].as_slice())
    .fetch_one(&mut conn)
    .await?)
}

async fn journey(clients: &SeamClients<'_>) -> TestResult<String> {
    let mut client = connect_world(clients, 0x8d).await?;
    if !client
        .selected_capabilities()
        .contains(&wire::CAPABILITY_ARENA_V1)
    {
        return Err("step=capability arena-v1 not selected".into());
    }
    let catalogue = request(
        &mut client,
        wire::COMMAND_TYPE_ARENA_CATALOGUE,
        &[],
        "catalogue",
    )
    .await?;
    let challenges = wire::decode_catalogue(&catalogue)
        .map_err(|error| format!("step=catalogue decode: {error:?}"))?;
    // https://tibia.fandom.com/wiki/Svargrond_Arena specifies six minutes per pit.
    if challenges
        .iter()
        .map(|c| (c.rank, c.fee, c.rooms, c.room_seconds))
        .ne([
            (wire::ArenaRank::Greenhorn, 1000, 10, 360),
            (wire::ArenaRank::Scrapper, 5000, 10, 360),
            (wire::ArenaRank::Warlord, 10_000, 10, 360),
        ])
    {
        return Err(format!("step=catalogue observed={challenges:?}").into());
    }
    let inventory_before = client.inventory().ok_or("W17 missing inventory")?.clone();
    let status = action(&mut client, ArenaAction::Status, "status").await?;
    let initial = wire::decode_match_result(&status)
        .map_err(|error| format!("step=status decode: {error:?}"))?;
    if initial.disposition != ArenaDisposition::Applied
        || initial.state != wire::ArenaState::default()
    {
        return Err(format!("step=status observed={initial:?}").into());
    }
    let (arena_before, _, fees_before) = durable_state(clients).await?;
    let advance = action(&mut client, ArenaAction::Advance, "advance").await?;
    let refused = wire::decode_match_result(&advance)
        .map_err(|error| format!("step=advance decode: {error:?}"))?;
    if refused.disposition != ArenaDisposition::WrongState || refused.state != initial.state {
        return Err(format!("step=advance observed={refused:?} before={initial:?}").into());
    }
    let status_after = action(&mut client, ArenaAction::Status, "status-after-refusal").await?;
    if status_after != status {
        return Err(format!(
            "step=status-after-refusal expected={status:?} observed={status_after:?}"
        )
        .into());
    }
    let drome_status = action(
        &mut client,
        ArenaAction::Drome(DromeAction::Status),
        "drome-status",
    )
    .await?;
    let before = DromeResult::decode(&drome_status)
        .map_err(|error| format!("step=drome-status decode: {error:?}"))?;
    let (_, drome_before, _) = durable_state(clients).await?;
    let drome_enter = action(
        &mut client,
        ArenaAction::Drome(DromeAction::Enter),
        "drome-enter",
    )
    .await?;
    let entered = DromeResult::decode(&drome_enter)
        .map_err(|error| format!("step=drome-enter decode: {error:?}"))?;
    let hazards = wire::decode_drome_hazards(&drome_status)
        .map_err(|error| format!("step=drome-status hazards: {error:?}"))?;
    if before.disposition != 1
        || before.phase != 0
        || before.wave != 0
        || before.remaining != 0
        || before.cooldown != 0
        || !hazards.entries.is_empty()
        || wire::decode_drome_hazards(&drome_enter).ok().as_ref() != Some(&hazards)
        || entered
            != (DromeResult {
                disposition: 3,
                ..before
            })
    {
        return Err(format!("step=drome-enter before={before:?} observed={entered:?}").into());
    }
    let drome_after = action(
        &mut client,
        ArenaAction::Drome(DromeAction::Status),
        "drome-after-refusal",
    )
    .await?;
    let after = DromeResult::decode(&drome_after)
        .map_err(|error| format!("step=drome-after-refusal decode: {error:?}"))?;
    if after != before || drome_after != drome_status {
        return Err(
            format!("step=drome-after-refusal before={before:?} observed={after:?}").into(),
        );
    }
    let mut expected = String::new();
    for challenge in &challenges {
        expected.push_str(&format!(
            "challenge={:?}|{}|{}|{}\n",
            challenge.rank, challenge.fee, challenge.rooms, challenge.room_seconds
        ));
    }
    expected.push_str(&format!(
        "status={}\nadvance={}\ndrome_status={}\ndrome_enter={}\n",
        state_text(&initial),
        state_text(&refused),
        drome_text(&before),
        drome_text(&entered)
    ));
    let session = client.join_snapshot().game_session_id;
    harness_support::asserted_logout(&mut client, clients.url).await?;
    drop(client);
    let mut fresh = connect_world(clients, 0x8e).await?;
    let relog_session = fresh.join_snapshot().game_session_id;
    if relog_session == session {
        return Err("step=relog reused original session".into());
    }
    let relog_status = action(&mut fresh, ArenaAction::Status, "relog-status").await?;
    let relog_drome = action(
        &mut fresh,
        ArenaAction::Drome(DromeAction::Status),
        "relog-drome",
    )
    .await?;
    if relog_status != status || relog_drome != drome_status {
        return Err(format!(
            "step=relog refusal changed state arena={relog_status:?} drome={relog_drome:?}"
        )
        .into());
    }
    if durable_state(clients).await? != (arena_before, drome_before, fees_before) {
        return Err("W17 refusal changed durable arena or Drome state".into());
    }
    let item_facts = |inventory: &oteryn_protocol_oteryn::item_view::CharacterInventory| {
        let facts = |item: &oteryn_protocol_oteryn::item_view::ItemEntry| {
            (
                item.item_definition_ref,
                item.appearance_id,
                item.count,
                item.sub_type,
            )
        };
        (
            inventory.main_backpack.as_ref().map(facts),
            inventory.entries.iter().map(facts).collect::<Vec<_>>(),
            inventory
                .equipment
                .iter()
                .map(|item| (item.slot, facts(&item.item)))
                .collect::<Vec<_>>(),
        )
    };
    if item_facts(fresh.inventory().ok_or("W17 missing relog inventory")?)
        != item_facts(&inventory_before)
    {
        return Err("W17 refusal changed carried inventory".into());
    }
    harness_support::asserted_logout(&mut fresh, clients.url).await?;
    evidence(&format!(
        "W17_CLIENT_RELOG session={} arena=idle drome=unchanged",
        uuid_text(relog_session.as_bytes())
    ));
    capture("w17-expected.txt", expected.as_bytes())?;
    let digest = capture_digest(Path::new(&required("E2E_ALL_CAPTURE_DIR")?))?;
    Ok(format!(
        "session={} digest={digest} advance={:?} drome_enter={}",
        uuid_text(session.as_bytes()),
        refused.disposition,
        entered.disposition
    ))
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    match verdict::indexed_timeout(Duration::from_secs(90), verdict::observe(journey(clients)))
        .await
    {
        Ok(Ok(observed)) => evidence(&format!(
            "e2e_all scenario=W17.client status=CAPTURED evidence={observed}"
        )),
        Ok(Err(error)) => evidence(&format!(
            "e2e_all scenario=W17.client status=FAIL evidence={}",
            error.to_string().replace(' ', "_")
        )),
        Err(_) => evidence("e2e_all scenario=W17.client status=FAIL evidence=timeout"),
    }
}
