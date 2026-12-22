//! G19 battle list metadata query (capability 17, command 740).
//! 1. Admit both provisioned characters, walk the first next to the second and wait until
//!    each sees the other.
//! 2. Each queries the metadata of the other player entity plus an unknown entity: the server
//!    must fill in the other player's vocation and shared-guild flag (read-only SQL) and answer
//!    nothing for the unknown reference.
//! 3. Log both out.

use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_dev_client::EntityRef;
use oteryn_protocol_oteryn::CommandStatus;
use oteryn_protocol_oteryn::battle_metadata as wire;
use sqlx::Connection;

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let result =
        verdict::indexed_timeout(Duration::from_secs(120), verdict::observe(journey(clients)))
            .await;
    let (status, detail) = match result {
        Ok(Ok(())) => (
            "PASS",
            "battle-metadata-vocation-for-visible-players".to_owned(),
        ),
        Ok(Err(error)) => ("FAIL", compact(&error.to_string())),
        Err(_) => ("FAIL", "step=journey-observed=timeout".to_owned()),
    };
    evidence(&format!(
        "e2e_all scenario=G19.full status={status} seconds={:.3} evidence={detail}",
        started.elapsed().as_secs_f64()
    ));
}

fn compact(value: &str) -> String {
    let joined = value.split_whitespace().collect::<Vec<_>>().join("-");
    joined.chars().take(400).collect()
}

fn gate(client: &DevClientSession, capability: u32) -> TestResult {
    if client.selected_capabilities().contains(&capability) {
        return Ok(());
    }
    Err(format!(
        "step=admit observed=capability-{capability}-not-selected needed=capability-{capability}-selected"
    )
    .into())
}

async fn send(
    client: &mut DevClientSession,
    capability: u32,
    command: u32,
    payload: &[u8],
) -> TestResult<(CommandStatus, Vec<u8>)> {
    gate(client, capability)?;
    let reply = client
        .session_mut()
        .gated_command(capability, command, payload)
        .await?;
    client.service_liveness(Duration::from_millis(50)).await?;
    Ok((reply.status, reply.payload))
}

async fn accepted(
    client: &mut DevClientSession,
    capability: u32,
    command: u32,
    payload: &[u8],
) -> TestResult<Vec<u8>> {
    let (status, payload) = send(client, capability, command, payload).await?;
    if status != CommandStatus::Accepted {
        return Err(format!(
            "step=command-{command} observed=status:{status:?} needed=accepted-reply"
        )
        .into());
    }
    Ok(payload)
}

async fn finish(client: &mut DevClientSession) -> TestResult {
    let (result, reply, attempts, busy_timed_out) = logout_retrying_busy(client).await?;
    if result != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted) {
        return Err(format!(
            "step=logout observed={reply} attempts={attempts} busy_timed_out={busy_timed_out}"
        )
        .into());
    }
    Ok(())
}

const CAPABILITY: u32 = 17;

fn own(client: &DevClientSession) -> TestResult<EntityRef> {
    let entities = client
        .world_entities()
        .ok_or("step=admit observed=no-entity-view")?;
    entities
        .iter()
        .find(|entry| entry.entity.identity == *entities.own_identity())
        .map(|entry| entry.entity)
        .ok_or_else(|| "step=admit observed=own-entity-absent".into())
}

fn seen(client: &DevClientSession, identity: [u8; 16]) -> Option<EntityRef> {
    client
        .world_entities()?
        .iter()
        .find(|entry| entry.entity.identity == identity)
        .map(|entry| entry.entity)
}

async fn pump(a: &mut DevClientSession, b: &mut DevClientSession) -> TestResult {
    a.service_liveness(Duration::from_millis(25)).await?;
    b.service_liveness(Duration::from_millis(25)).await?;
    a.take_events();
    b.take_events();
    Ok(())
}

/// Waits until `b` sees `a`; returns `a` as `b` sees it.
async fn seen_back(a: &mut DevClientSession, b: &mut DevClientSession) -> TestResult<EntityRef> {
    let target = own(a)?.identity;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(12);
    loop {
        if let Some(found) = seen(b, target) {
            return Ok(found);
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(
                "step=admit observed=other-player-not-in-view needed=two-players-in-view".into(),
            );
        }
        pump(a, b).await?;
    }
}

fn unknown_entity() -> EntityRef {
    EntityRef {
        identity: [0x5a; 16],
        generation: 1,
    }
}

/// The durable vocation family of a provisioned character (0 none .. 5 monk), read-only SQL.
async fn durable_family(clients: &SeamClients<'_>, index: usize) -> TestResult<u8> {
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let family: i16 = sqlx::query_scalar(
        "SELECT CASE COALESCE((SELECT vocation::text FROM game_character_build_state \
         WHERE character_id = encode($1, 'hex')::uuid), 'none') \
         WHEN 'sorcerer' THEN 1 WHEN 'master_sorcerer' THEN 1 \
         WHEN 'druid' THEN 2 WHEN 'elder_druid' THEN 2 \
         WHEN 'paladin' THEN 3 WHEN 'royal_paladin' THEN 3 \
         WHEN 'knight' THEN 4 WHEN 'elite_knight' THEN 4 \
         WHEN 'monk' THEN 5 WHEN 'exalted_monk' THEN 5 ELSE 0 END::smallint",
    )
    .bind(clients.characters[index].as_slice())
    .fetch_one(&mut database)
    .await?;
    database.close().await?;
    Ok(u8::try_from(family)?)
}

/// Whether the second character shares a guild with the first, read-only SQL.
async fn durable_same_guild(clients: &SeamClients<'_>) -> TestResult<bool> {
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let same = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM game_guild_members a JOIN game_guild_members b \
         USING (guild_id) WHERE a.character_id = encode($1, 'hex')::uuid \
         AND b.character_id = encode($2, 'hex')::uuid)",
    )
    .bind(clients.characters[0].as_slice())
    .bind(clients.characters[1].as_slice())
    .fetch_one(&mut database)
    .await?;
    database.close().await?;
    Ok(same)
}

fn judge(
    rows: &[wire::PlayerMetadata],
    player: EntityRef,
    expected: u8,
    same_guild: bool,
) -> TestResult {
    let row = rows
        .iter()
        .find(|row| row.entity == player)
        .ok_or("step=metadata observed=no-row-for-visible-player")?;
    if row.vocation != Some(expected) {
        return Err(format!(
            "step=metadata observed=vocation:{:?} needed=durable-family:{expected}",
            row.vocation
        )
        .into());
    }
    if row.same_guild != Some(same_guild) {
        return Err(format!(
            "step=metadata observed=same-guild:{:?};needed=durable:{same_guild}",
            row.same_guild
        )
        .into());
    }
    if rows.iter().any(|row| {
        row.entity == unknown_entity() && (row.vocation.is_some() || row.same_guild.is_some())
    }) {
        return Err("step=metadata observed=data-for-unknown-entity".into());
    }
    Ok(())
}

async fn ask(
    client: &mut DevClientSession,
    player: EntityRef,
) -> TestResult<Vec<wire::PlayerMetadata>> {
    let payload = wire::encode_query(&[player, unknown_entity()])
        .ok_or("step=metadata observed=query-encode")?;
    let reply = accepted(
        client,
        CAPABILITY,
        wire::COMMAND_TYPE_BATTLE_METADATA_QUERY,
        &payload,
    )
    .await?;
    wire::decode_reply(&reply).ok_or_else(|| "step=metadata observed=decode-failed".into())
}

async fn body(
    a: &mut DevClientSession,
    b: &mut DevClientSession,
    clients: &SeamClients<'_>,
) -> TestResult {
    let (a_family, b_family) = (
        durable_family(clients, 0).await?,
        durable_family(clients, 1).await?,
    );
    let same_guild = durable_same_guild(clients).await?;
    // Walk the first player next to the second, then wait for the view in both directions.
    let b_seen = full_row_g15::see_each_other(a, b, clients).await?;
    let a_seen = seen_back(a, b).await?;
    judge(&ask(a, b_seen).await?, b_seen, b_family, same_guild)?;
    judge(&ask(b, a_seen).await?, a_seen, a_family, same_guild)
}

async fn journey(clients: &SeamClients<'_>) -> TestResult {
    let mut a = connect_character(clients, 0x80, 0).await?;
    let mut b = match connect_character(clients, 0x81, 1).await {
        Ok(b) => b,
        Err(error) => {
            verdict::record_error(error.as_ref());
            finish(&mut a).await.ok();
            return Err(error);
        }
    };
    let outcome = verdict::observe(body(&mut a, &mut b, clients)).await;

    let closed_b = verdict::observe(finish(&mut b)).await;
    let closed_a = verdict::observe(finish(&mut a)).await;
    outcome?;
    closed_b?;
    closed_a
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compact_is_one_bounded_token() {
        assert_eq!(
            compact("step=a  observed=b\nneeded=c"),
            "step=a-observed=b-needed=c"
        );
        assert!(!compact(&"x ".repeat(500)).contains(' '));
        assert!(compact(&"y".repeat(900)).len() <= 400);
    }

    #[test]
    fn judge_requires_vocation_and_silence_for_unknowns() {
        let player = EntityRef {
            identity: [1; 16],
            generation: 3,
        };
        let row = |entity, vocation| wire::PlayerMetadata {
            entity,
            vocation,
            same_guild: Some(false),
        };
        assert!(judge(&[row(player, Some(2))], player, 2, false).is_ok());
        assert!(judge(&[row(player, Some(2))], player, 2, true).is_err());
        assert!(judge(&[row(player, None)], player, 0, false).is_err());
        assert!(judge(&[row(player, Some(1))], player, 2, false).is_err());
        assert!(judge(&[], player, 2, false).is_err());
        let unknown = wire::PlayerMetadata {
            same_guild: None,
            ..row(unknown_entity(), Some(1))
        };
        assert!(judge(&[row(player, Some(2)), unknown], player, 2, false).is_err());
    }
}
