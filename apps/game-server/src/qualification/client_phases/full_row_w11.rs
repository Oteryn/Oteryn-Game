//! W11 live qualification: both pinned boss chains, settlement and fresh admission.

use super::*;
use crate::node::serve::{W11_BOSS_LEVEL, W11_BOSS_PROFILE};
use oteryn_dev_client::DevClientSession;
use oteryn_dev_client::client_runtime::boss_encounter as client_boss;
use oteryn_protocol_oteryn::boss_encounter as wire;

#[path = "full_row_w11_journey.rs"]
mod live;

const CHARACTER: usize = 0;

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let result = verdict::indexed_timeout(
        Duration::from_secs(3600),
        verdict::observe(journey(clients)),
    )
    .await;
    let (status, detail) = match result {
        Ok(Ok(detail)) => ("PASS", detail),
        Ok(Err(error)) => ("FAIL", error.to_string()),
        Err(_) => (
            "FAIL",
            "step=journey observed=timeout waiting for server frames".into(),
        ),
    };
    evidence(&format!(
        "e2e_all scenario=W11.full status={status} seconds={:.3} evidence={}",
        started.elapsed().as_secs_f64(),
        compact(&detail),
    ));
}

pub(super) async fn command(
    client: &mut DevClientSession,
    kind: u32,
    payload: &[u8],
) -> TestResult<oteryn_dev_client::client_runtime::server_mechanic::ServerMechanicResponse> {
    let reply = client
        .session_mut()
        .gated_command(wire::CAPABILITY_BOSS_ENCOUNTER_V1, kind, payload)
        .await?;
    if reply.status != CommandStatus::Accepted {
        evidence(&format!(
            "W11_REFUSAL session={:?} kind={kind} command_id={} server_sequence={} status={:?} payload={:?}",
            client.join_snapshot().game_session_id,
            reply.command_id,
            reply.server_sequence,
            reply.status,
            reply.payload,
        ));
    }
    Ok(reply)
}

pub(super) const STARTER_TAINTS: client_boss::Taints = client_boss::Taints {
    soul_war: 0,
    rotten_blood: 0,
    rotten_blood_flags: 0,
    rotten_blood_final: false,
};

pub(super) async fn durable_starter_state(
    character: &[u8],
) -> TestResult<(Option<String>, Option<String>, Option<String>)> {
    use sqlx::Connection;
    let url = std::env::var("NODE_BOOT_DATABASE_URL")?;
    let mut database = sqlx::PgConnection::connect(&url).await?;
    Ok(sqlx::query_as(
        "WITH RECURSIVE actor AS (
           SELECT character_id FROM game_character_roots WHERE character_id = encode($1, 'hex')::uuid
         ), placements AS (
           SELECT item_instance_id, to_jsonb(p) AS location FROM game_item_container_slots p JOIN actor USING (character_id)
           UNION ALL
           SELECT item_instance_id, to_jsonb(p) FROM game_item_container_entries p JOIN actor USING (character_id)
           UNION ALL
           SELECT item_instance_id, to_jsonb(p) FROM game_character_equipment_slots p JOIN actor USING (character_id)
         ), inventory AS (
           SELECT * FROM placements
           UNION
           SELECT n.item_instance_id, to_jsonb(n) FROM game_item_nested_entries n
           JOIN inventory p ON p.item_instance_id = n.parent_item_instance_id
         )
         SELECT
           (SELECT to_jsonb(s)::text FROM game_character_soul_war s WHERE s.character_id = c.character_id),
           (SELECT to_jsonb(r)::text FROM game_character_rotten_blood r WHERE r.character_id = c.character_id),
           (SELECT jsonb_agg(jsonb_build_array(i.location, to_jsonb(v)) ORDER BY i.item_instance_id)::text
            FROM inventory i JOIN game_item_instances v USING (item_instance_id))
         FROM actor c",
    ).bind(character).fetch_one(&mut database).await?)
}

async fn taints(client: &mut DevClientSession) -> TestResult<client_boss::Taints> {
    let request =
        client_boss::query_taints("").ok_or("taint query encoder refused empty cursor")?;
    let reply = command(client, request.kind, &request.payload).await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!(
            "step=taint-query observed=status:{:?},payload:{:?}",
            reply.status, reply.payload
        )
        .into());
    }
    client_boss::decode(&reply.payload)
        .and_then(|snapshot| snapshot.taints)
        .ok_or_else(|| {
            format!(
                "step=taint-query observed=missing-or-invalid-delta:{:?}",
                reply.payload
            )
            .into()
        })
}

pub(super) async fn logout(client: &mut DevClientSession) -> TestResult {
    harness_support::asserted_logout(client, &std::env::var("NODE_BOOT_DATABASE_URL")?).await?;
    Ok(())
}

async fn journey(clients: &SeamClients<'_>) -> TestResult<String> {
    let accounts = [required("NODE_BOOT_W11_ACCOUNT")?];
    let characters = [full_row_g01::fixture_character(clients, &accounts[CHARACTER]).await?];
    let clients = &SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    let client = connect_character(clients, 0xb1, CHARACTER).await?;
    let mut client = provisioning::provision_profile(
        client,
        clients,
        CHARACTER,
        W11_BOSS_LEVEL,
        W11_BOSS_PROFILE,
    )
    .await?;
    if taints(&mut client).await? != STARTER_TAINTS {
        return Err("W11 challenger starts with unexpected taints".into());
    }
    let rewards = live::complete(clients, &mut client).await?;
    let completed = taints(&mut client).await?;
    let old_session = client.join_snapshot().game_session_id;
    logout(&mut client).await?;
    drop(client);
    let mut fresh = connect_character(clients, 0xb2, CHARACTER).await?;
    let retained = taints(&mut fresh).await?;
    if fresh.join_snapshot().game_session_id == old_session || retained != completed {
        return Err(format!(
            "step=fresh-admission observed=same-session:{},before:{completed:?},after:{retained:?}",
            fresh.join_snapshot().game_session_id == old_session
        )
        .into());
    }
    live::verify_rewards(clients, &mut fresh, &rewards).await?;
    logout(&mut fresh).await?;
    Ok("all pinned levers, native victories, one-time grants and relog verified".into())
}

fn compact(detail: &str) -> String {
    detail
        .chars()
        .map(|character| {
            if character.is_whitespace() {
                '-'
            } else {
                character
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evidence_detail_is_one_token() {
        assert_eq!(
            compact("step=entry observed=Level\nneed=instance"),
            "step=entry-observed=Level-need=instance"
        );
    }
}
