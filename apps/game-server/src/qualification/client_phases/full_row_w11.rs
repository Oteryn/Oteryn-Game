//! W11: Soul War, taints, and Rotten Blood encounters.
//!
//! Concrete player scenario derived from the W11 audit/matrix row and the live endgame-entry,
//! taint-query, and quest-state owners:
//! 1. Admit the node-boot character and send boss command 133 with the taint projection opt-in;
//!    expect ACCEPTED plus a bounded Soul War/Rotten Blood taint snapshot.
//! 2. Send player boss-lever command 178 for Goshnar's Cruelty as an ordinary starter and
//!    require the typed level refusal before an instance can be entered.
//! 3. Verify the typed refusal leaves the starter's taints unchanged.
//! 4. Log out and re-admit to check the starter's taints on a fresh session.
//! 5. Prepare the dedicated challenger at the donor's level threshold, then read its level
//!    and derived vitals after ordinary admission before attempting the positive leg.

use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_dev_client::client_runtime::boss_encounter as client_boss;
use oteryn_protocol_oteryn::boss_encounter as wire;

const SOURCE_GAP: &str = "crates/gameplay/dispatch/src/gameplay_transport/endgame_entry.rs:55";
const PROFILE: &str = "w11-soul-war";
const ENTRY_LEVEL: u32 = 250;
// TibiaWiki Formulae, Knight: HP = 5*(3*level+13), MP = 5*(level+10).
const ENTRY_MAX_HEALTH: u32 = 3815;
const ENTRY_MAX_MANA: u32 = 1300;

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let result =
        verdict::indexed_timeout(Duration::from_secs(90), verdict::observe(journey(clients))).await;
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
    let mut client = connect_world(clients, 0xb1).await?;
    let durable_before = durable_starter_state(&clients.characters[1]).await?;
    let before = taints(&mut client).await?;
    if before != STARTER_TAINTS {
        return Err(format!("unexpected starter taints: {before:?}").into());
    }
    let inventory_before = client.inventory().cloned();
    let container_before = client.open_container().cloned();
    let nested_before = client.session_mut().container_views().cloned();
    evidence(&format!(
        "W11_CHECK step=1 taints status=PASS observed={before:?}"
    ));

    let payload = wire::encode_boss_key("oteryn:creature.goshnar_s_cruelty")
        .map_err(|error| format!("Soul War boss-key encoding: {error:?}"))?;
    let entry = command(&mut client, wire::COMMAND_TYPE_BOSS_LEVER, &payload).await?;
    let entry_reply = wire::decode_boss_activity_reply(&entry.payload).map_err(|error| {
        format!(
            "step=soul-war-entry observed=status:{:?},payload:{:?},decode:{error:?}",
            entry.status, entry.payload
        )
    })?;
    evidence(&format!(
        "W11_CHECK step=2 soul-war-entry observed_status={:?} observed_reply={entry_reply:?}",
        entry.status
    ));

    if entry.status != CommandStatus::Rejected
        || entry_reply != wire::BossActivityReply::Refused(wire::BossActivityRefusal::Level)
    {
        return Err(format!(
            "step=starter-entry observed=status:{:?},reply:{entry_reply:?}",
            entry.status
        )
        .into());
    }
    let after_refusal = taints(&mut client).await?;
    if after_refusal != before
        || client.inventory() != inventory_before.as_ref()
        || client.open_container() != container_before.as_ref()
        || client.session_mut().container_views() != nested_before.as_ref()
    {
        return Err(format!(
            "step=refusal-state-delta observed=before:{before:?},after:{after_refusal:?}"
        )
        .into());
    }
    evidence("W11_CHECK step=3 level-refusal status=PASS state=unchanged");

    let old_session = client.join_snapshot().game_session_id;
    logout(&mut client).await?;
    if client.inventory() != inventory_before.as_ref()
        || client.open_container() != container_before.as_ref()
        || client.session_mut().container_views() != nested_before.as_ref()
    {
        return Err("late inventory or container change through logout".into());
    }
    drop(client);
    let mut fresh = connect_world(clients, 0xb2).await?;
    let retained = taints(&mut fresh).await?;
    if fresh.join_snapshot().game_session_id == old_session || retained != before {
        return Err(format!(
            "step=fresh-admission observed=same-session:{},before:{before:?},after:{retained:?}",
            fresh.join_snapshot().game_session_id == old_session
        )
        .into());
    }
    if durable_starter_state(&clients.characters[1]).await? != durable_before {
        return Err("starter quest or inventory rows changed after refused entry".into());
    }
    logout(&mut fresh).await?;
    evidence(&format!(
        "W11_CHECK step=4 fresh-admission status=PASS retained={retained:?}"
    ));

    let mut challenger = prepare_challenger(clients).await?;
    let entry = command(&mut challenger, wire::COMMAND_TYPE_BOSS_LEVER, &payload).await?;
    let reply = wire::decode_boss_activity_reply(&entry.payload).map_err(|error| {
        format!(
            "step=challenger-entry status={:?} decode={error:?}",
            entry.status
        )
    })?;
    evidence(&format!(
        "W11_CHECK step=6 challenger-entry observed_status={:?} observed_reply={reply:?}",
        entry.status
    ));
    match (entry.status, reply) {
        (CommandStatus::Accepted, wire::BossActivityReply::Accepted { .. }) => Err(
            "step=encounter-combat observed=activity-handoff;need=complete native boss combat, taint delta, chained fights, reward, and relog verification"
                .into(),
        ),
        (_, wire::BossActivityReply::Refused(reason)) => Err(format!(
            "step=challenger-entry observed=status:{:?},refusal:{reason:?};need=legitimate quest access and qualified boss instance;source={SOURCE_GAP}",
            entry.status
        )
        .into()),
        (status, reply) => Err(format!(
            "step=challenger-entry observed=status:{status:?},reply:{reply:?}",
        )
        .into()),
    }
}

async fn prepare_challenger(clients: &SeamClients<'_>) -> TestResult<DevClientSession> {
    let dedicated = character_prep::dedicated_character(clients, "NODE_BOOT_W11_ACCOUNT").await?;
    let clients = dedicated.clients(clients);
    evidence(
        "FIXTURE row=W11.full profile=w11-soul-war vocation=knight level=250 source=TibiaWiki_Soul_War_Quest",
    );
    let mut client = connect_character(&clients, 0xb3, 0).await?;
    let original = client.join_snapshot().game_session_id;
    request_fixture_control(uuid_text(original.as_bytes()), "--profile", PROFILE.into()).await?;
    logout(&mut client).await?;
    drop(client);

    let mut client = connect_character(&clients, 0xb4, 0).await?;
    let level = full_e2ef7::player_level(&mut client).await?;
    if client.join_snapshot().game_session_id == original
        || level != ENTRY_LEVEL
        || !client.actor_vitals().is_some_and(|vitals| {
            vitals.max_health == ENTRY_MAX_HEALTH && vitals.max_mana == ENTRY_MAX_MANA
        })
    {
        return Err(format!(
            "step=challenger-stats observed=level:{level},vitals:{:?},same-session:{}",
            client.actor_vitals(),
            client.join_snapshot().game_session_id == original
        )
        .into());
    }
    evidence(&format!(
        "W11_CHECK step=5 status=PASS level={level} max_health={ENTRY_MAX_HEALTH} max_mana={ENTRY_MAX_MANA}"
    ));
    Ok(client)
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
