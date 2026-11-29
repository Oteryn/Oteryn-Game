//! W10 client replay capture: the real Hazard query reply (`[unlocked, selected]`), the level-1
//! selection reply and the locked level-2 refusal. The consumer is `apply_result` in
//! `crates/client-ui/src/features/0117-boss-encounter/protocol.rs` (hazard summary in
//! `protocol/auxiliary.rs`).
use super::*;
use oteryn_dev_client::client_runtime::boss_encounter as wire;

fn capture(name: &str, bytes: &[u8]) {
    let Some(root) = std::env::var_os("E2E_ALL_CAPTURE_DIR") else {
        return;
    };
    if let Err(error) = std::fs::write(Path::new(&root).join(name), bytes) {
        evidence(&format!("W10_CLIENT_CAPTURE_WRITE_ERROR file={name} error={error}"));
    }
}

async fn hazard(
    client: &mut oteryn_dev_client::DevClientSession,
    payload: &[u8],
) -> TestResult<oteryn_dev_client::client_runtime::server_mechanic::ServerMechanicResponse> {
    Ok(client
        .session_mut()
        .gated_command(
            wire::CAPABILITY_BOSS_ENCOUNTER_V1,
            wire::hazard::COMMAND_TYPE_HAZARD,
            payload,
        )
        .await?)
}

async fn journey(clients: &SeamClients<'_>) -> TestResult<String> {
    let mut client = connect_world(clients, 0x05).await?;
    let query = hazard(&mut client, &[]).await?;
    let select = hazard(&mut client, &[1]).await?;
    let locked = hazard(&mut client, &[2]).await?;
    for (name, reply) in [("query", &query), ("select", &select)] {
        if reply.status != CommandStatus::Accepted || reply.payload.len() != 2 {
            return Err(format!("hazard {name} reply={reply:?}").into());
        }
    }
    let session = client.join_snapshot().game_session_id;
    use CommandStatus::{Accepted, Rejected};
    probe(&mut client, root, "initial", &[], Accepted, &[1, 1]).await?;
    defeat_primal(&mut client, clients, world).await?;
    let query = probe(&mut client, root, "query", &[], Accepted, &[2, 1]).await?;
    let select = probe(&mut client, root, "select", &[2], Accepted, &[2, 2]).await?;
    probe(&mut client, root, "locked", &[3], Rejected, &[]).await?;
    probe(&mut client, root, "unchanged", &[], Accepted, &[2, 2]).await?;

    let from = tile(client.world_spatial().actor_position)?;
    let path = route(world, from, |at| is_logout_rest_tile(world, at))
        .ok_or("no reachable logout rest tile after the Primal Menace fight")?;
    walk(&mut client, world, &path).await?;
    let (result, observed, _, _) = harness_support::asserted_logout(&mut client, clients.url).await?;
    if result != Some(LogoutResult::Accepted) {
        return Err(format!("Hazard logout refused: {observed}").into());
    }
    drop(client);
    let mut client = connect_character(clients, 0x06, W10_CHARACTER).await?;
    if client.join_snapshot().game_session_id == session {
        return Err("Hazard readmission reused the original session".into());
    }
    capture("w10-query.bin", &query.payload);
    capture("w10-select.bin", &select.payload);
    let expected = format!(
        "query_unlocked={}\nquery_selected={}\nselect_unlocked={}\nselect_selected={}\n",
        query.payload[0], query.payload[1], select.payload[0], select.payload[1]
    );
    capture("w10-expected.txt", expected.as_bytes());
    Ok(expected.replace('\n', ";"))
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    match verdict::indexed_timeout(Duration::from_secs(120), verdict::observe(journey(clients))).await {
        Ok(Ok(observed)) => evidence(&format!(
            "e2e_all scenario=W10.client status=CAPTURED evidence={observed}"
        )),
        Ok(Err(error)) => evidence(&format!(
            "e2e_all scenario=W10.client status=FAIL evidence={error}"
        )),
        Err(_) => evidence("e2e_all scenario=W10.client status=FAIL evidence=timeout"),
    }
}
