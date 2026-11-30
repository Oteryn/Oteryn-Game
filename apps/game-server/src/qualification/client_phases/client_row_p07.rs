//! P07 client replay capture: the real Atelier current-state frames (gems, quotes, resource
//! balances) and a stale-revision Reveal refusal. The consumer is `apply_result` in
//! `crates/client-ui/src/features/0148-wheel-allocation/protocol.rs`.
use super::*;
use atelier::v2;
use oteryn_dev_client::DevClientSession;
use oteryn_dev_client::client_runtime::wheel_allocation::{self, WheelCommand, WheelResponse};
use oteryn_protocol_oteryn::{atelier, wheel};

fn capture(root: &Path, name: &str, bytes: &[u8]) -> TestResult {
    use std::io::Write;
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(root.join(name))?;
    file.write_all(bytes)?;
    Ok(())
}

async fn send(
    client: &mut DevClientSession,
    kind: u32,
    payload: Vec<u8>,
    name: &str,
    root: &Path,
) -> TestResult<(WheelResponse, v2::AtelierReply)> {
    let command = WheelCommand::new(kind, payload).ok_or("Wheel runtime rejected the command")?;
    let response = wheel_allocation::send(client.session_mut(), &command).await?;
    if response.status != CommandStatus::Accepted {
        return Err(format!("{name} status={:?}", response.status).into());
    }
    capture(root, &format!("p07-{name}-receipt.bin"), &response.payload)?;
    for (suffix, frame) in [
        ("wheel", &response.wheel),
        ("atelier", &response.atelier),
        ("resources", &response.resources),
    ] {
        let bytes = frame
            .as_deref()
            .ok_or_else(|| format!("{name} missing {suffix}"))?;
        capture(root, &format!("p07-{name}-{suffix}.bin"), bytes)?;
    }
    let current = response
        .atelier
        .as_deref()
        .ok_or("current Atelier frame absent")?;
    let current =
        v2::decode_reply(current).map_err(|error| format!("{name} current Atelier: {error:?}"))?;
    Ok((response, current))
}

async fn eligible_client(clients: &SeamClients<'_>) -> TestResult<DevClientSession> {
    use super::client_row_p20::{approach_npc, talk};
    let dedicated =
        character_prep::dedicated_character(clients, "NODE_BOOT_C11_KNIGHT_ACCOUNT").await?;
    let scope = dedicated.clients(clients);
    let mut client = connect_character(&scope, 0x29, 0).await?;
    let session = uuid_text(client.join_snapshot().game_session_id.as_bytes());
    let start = tile(client.world_spatial().actor_position)?;
    evidence("P07 FIXTURE profile=c11-knight level=625 vocation=knight");
    request_fixture_control(session, "--profile", Some("c11-knight".to_owned())).await?;
    evidence("P07 FIXTURE item=3043 quantity=1 purpose=promotion_fee");
    character_prep::grant_item(&client, 3043, 1).await?;
    evidence("P07 FIXTURE premium=true");
    character_prep::grant_premium(&client).await?;
    let logout = client.session_mut().logout().await?;
    if logout.result != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted) {
        return Err(format!("P07 preparation logout: {logout:?}").into());
    }
    drop(client);
    let mut client = connect_character(&scope, 0x29, 0).await?;

    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let metadata = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?;
    let world = full_e2ef7::qualification_world(clients)?;
    let king = approach_npc(
        &mut client,
        world,
        &metadata.npcs,
        "oteryn:npc.king_tibianus",
    )
    .await?;
    if talk(&mut client, king, "hi").await?.1.is_empty()
        || talk(&mut client, king, "promotion").await?.1
            != ["Do you want to be promoted for 20000 gold coins?"]
        || talk(&mut client, king, "yes").await?.1 != ["You are now promoted."]
    {
        return Err("P07 live Knight promotion did not confirm purchase".into());
    }
    let path = route(world, tile(client.world_spatial().actor_position)?, |at| {
        at == start
    })
    .ok_or("P07 return route to the admission tile absent")?;
    walk(&mut client, world, &path).await?;
    Ok(client)
}

fn funded_reveal(balances: &atelier::resources::ResourceBalances) -> bool {
    balances.lesser_gems != 0 && balances.carried_gold.saturating_add(balances.bank_gold) >= 125_000
}

#[test]
fn stale_reveal_rejects_unfunded_or_missing_gem() {
    let mut balances = atelier::resources::ResourceBalances {
        carried_gold: 124_999,
        lesser_gems: 1,
        ..Default::default()
    };
    assert!(!funded_reveal(&balances));
    balances.bank_gold = 1;
    assert!(funded_reveal(&balances));
    balances.lesser_gems = 0;
    assert!(!funded_reveal(&balances));
}

async fn journey(clients: &SeamClients<'_>) -> TestResult<String> {
    let root = std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("P07 capture directory absent")?;
    let root = Path::new(&root);
    if root.read_dir()?.any(|entry| {
        entry.map_or(true, |entry| {
            entry.file_name().to_string_lossy().starts_with("p07-")
        })
    }) {
        return Err("P07 capture directory already contains P07 evidence".into());
    }
    let invocation = std::env::var("P07_CAPTURE_INVOCATION")?;
    if invocation.len() != 64 || !invocation.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("P07 capture invocation is invalid".into());
    }
    let mut client = eligible_client(clients).await?;
    if !client
        .selected_capabilities()
        .contains(&v2::CAPABILITY_GEM_ATELIER_V2)
    {
        return Err("admission omitted Gem Atelier v2 capability 483".into());
    }
    let (query, initial) = send(
        &mut client,
        wheel::COMMAND_TYPE_WHEEL_ALLOCATION,
        vec![8, 0],
        "query",
        root,
    )
    .await?;
    if initial.refused || !initial.premium || !initial.in_temple {
        return Err(format!("Atelier query refused: {initial:?}").into());
    }
    let balances = query
        .resources
        .as_deref()
        .and_then(|bytes| atelier::resources::decode_reply(bytes).ok())
        .ok_or("resource balance frame absent or malformed")?;
    let receipt = wheel::decode_wheel_reply(&query.payload)
        .map_err(|error| format!("initial Wheel receipt: {error:?}"))?;
    if receipt.refused
        || query
            .wheel
            .as_deref()
            .and_then(|bytes| wheel::decode_wheel_reply(bytes).ok())
            .as_ref()
            != Some(&receipt)
    {
        return Err("initial Wheel receipt refused or diverged from the view".into());
    }
    // Global client observation, 2026-11-15, ct-wheel.md.
    if initial
        .quality_quotes
        .iter()
        .filter(|quote| quote.quality == 0)
        .map(|quote| quote.reveal_gold)
        .collect::<Vec<_>>()
        != [125_000]
        || !funded_reveal(&balances)
    {
        return Err(
            format!("P07 Reveal funding or Global Lesser quote missing: {balances:?}").into(),
        );
    }
    let mut occurrence = [0x29; 16];
    occurrence[6] = 0x70;
    occurrence[8] = 0x80;
    let payload = v2::encode_mutate(&v2::MutateRequest {
        occurrence,
        expected_revision: initial.revision + 99,
        mutation: v2::Mutation::Reveal { quality: 0 },
    })
    .map_err(|error| format!("reveal encoder: {error:?}"))?;
    capture(root, "p07-stale-command.bin", &payload)?;
    let (stale, after) = send(
        &mut client,
        v2::COMMAND_TYPE_ATELIER_V2_MUTATE,
        payload,
        "stale",
        root,
    )
    .await?;
    let receipt =
        v2::decode_reply(&stale.payload).map_err(|error| format!("stale receipt: {error:?}"))?;
    let after_balances = stale
        .resources
        .as_deref()
        .ok_or("stale resource frame absent")?;
    let after_balances = atelier::resources::decode_reply(after_balances)
        .map_err(|error| format!("stale resource frame: {error:?}"))?;
    if !receipt.refused
        || receipt.revision != initial.revision
        || stale.wheel != query.wheel
        || after != initial
        || after_balances != balances
    {
        return Err(format!("stale Reveal was not refused unchanged: {receipt:?}").into());
    }
    let old_session = client.join_snapshot().game_session_id;
    let logout = client.session_mut().logout().await?;
    if logout.result != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted) {
        return Err(format!("P07 post-refusal logout: {logout:?}").into());
    }
    drop(client);
    let dedicated =
        character_prep::dedicated_character(clients, "NODE_BOOT_C11_KNIGHT_ACCOUNT").await?;
    let scope = dedicated.clients(clients);
    let mut fresh = connect_character(&scope, 0x2a, 0).await?;
    if fresh.join_snapshot().game_session_id == old_session {
        return Err("P07 readback reused the original session".into());
    }
    let (relog, durable) = send(
        &mut fresh,
        wheel::COMMAND_TYPE_WHEEL_ALLOCATION,
        vec![8, 0],
        "relog",
        root,
    )
    .await?;
    if durable != initial
        || relog.resources != query.resources
        || relog.wheel != query.wheel
        || relog.payload != query.payload
    {
        return Err("P07 post-relog readback diverged from the initial projection".into());
    }
    let quote = initial
        .quality_quotes
        .iter()
        .find(|quote| quote.quality == 0)
        .ok_or("Lesser reveal quote missing")?;
    let expected = format!(
        "revision={}\ngems={}\ngrades={}\nreveal_gold_q0={}\ncarried_gold={}\nstale_refused={}\nstale_current_revision={}\n",
        initial.revision,
        initial.gems.len(),
        initial.grades.len(),
        quote.reveal_gold,
        balances.carried_gold,
        receipt.refused,
        after.revision
    );
    capture(root, "p07-expected.txt", expected.as_bytes())?;
    capture(root, "p07-invocation.txt", invocation.as_bytes())?;
    Ok(expected.replace('\n', ";"))
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    match verdict::indexed_timeout(Duration::from_secs(120), verdict::observe(journey(clients)))
        .await
    {
        Ok(Ok(expected)) => evidence(&format!(
            "e2e_all scenario=P07.client status=CAPTURED evidence={expected}"
        )),
        Ok(Err(error)) => evidence(&format!(
            "e2e_all scenario=P07.client status=FAIL evidence={error}"
        )),
        Err(_) => evidence("e2e_all scenario=P07.client status=FAIL evidence=timeout"),
    }
}
