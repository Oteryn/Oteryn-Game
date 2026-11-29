//! G35: Soul War, Rotten Blood and Primal Hazard selection, private boss loot, Svargrond arena.
//! The entry owner is `endgame_boss_entry` (`crates/gameplay/dispatch/src/gameplay_transport/
//! endgame_entry.rs`): BOSS_LEVER (capability 117, command 178) checks quest access, boss chain
//! and level from durable character state.
//! Probe the three encounter families with the dedicated level-prepared character and
//! retain each typed reply. Qualification also needs live access progression, hazard
//! selection, private loot, the arena journey and their native client replay.
use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_protocol_oteryn::boss_encounter as wire;

const BOSSES: [&str; 3] = [
    "oteryn:creature.goshnar_s_cruelty",
    "oteryn:creature.ichgahal",
    "oteryn:creature.the_primal_menace",
];

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let result =
        verdict::indexed_timeout(Duration::from_secs(90), verdict::observe(journey(clients))).await;
    let detail = match result {
        Ok(Ok(observed)) => format!(
            "needed:quest-access-boss-chain-lever-position-hazard-selection-private-loot-svargrond-arena-native-replay;observed={observed}"
        ),
        Ok(Err(error)) => token(&error.to_string()),
        Err(_) => "step=journey;observed=timeout".to_owned(),
    };
    evidence(&format!(
        "e2e_all scenario=G35.full status=FAIL seconds={:.3} evidence={detail}",
        started.elapsed().as_secs_f64()
    ));
}

fn token(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join("-")
}

/// One word describing the lever reply.
fn classify(status: CommandStatus, reply: Option<&wire::BossActivityReply>) -> String {
    match (status, reply) {
        (CommandStatus::Accepted, Some(wire::BossActivityReply::Accepted { .. })) => {
            "entered".to_owned()
        }
        (CommandStatus::Rejected, Some(wire::BossActivityReply::Refused(reason))) => {
            format!("refused-{reason:?}")
        }
        (status, _) => format!("status-{status:?}"),
    }
}

async fn lever(client: &mut DevClientSession, key: &str) -> TestResult<String> {
    let payload = wire::encode_boss_key(key).map_err(|error| format!("encode:{error:?}"))?;
    let response = client
        .session_mut()
        .gated_command(
            wire::CAPABILITY_BOSS_ENCOUNTER_V1,
            wire::COMMAND_TYPE_BOSS_LEVER,
            &payload,
        )
        .await?;
    let reply = wire::decode_boss_activity_reply(&response.payload);
    let outcome = classify(response.status, reply.as_ref().ok());
    evidence(&format!(
        "G35_LEVER boss={key} session={} command_id={} server_sequence={} status={:?} reply={reply:?}",
        uuid_text(client.join_snapshot().game_session_id.as_bytes()),
        response.command_id,
        response.server_sequence,
        response.status,
    ));
    Ok(outcome)
}

async fn journey(clients: &SeamClients<'_>) -> TestResult<String> {
    let dedicated = character_prep::dedicated_character(clients, "NODE_BOOT_G35_ACCOUNT").await?;
    let (accounts, characters) = dedicated.replace_slot(clients, 1)?;
    let clients = &SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    let mut initial = connect_character(clients, 0xe5, 1).await?;
    // TibiaWiki lists the quest prerequisites. The lever level is 500 in Crystal
    // 201189f, data-global/scripts/actions/bosses_levers/the_primal_manace.lua.
    let previous_level = full_e2ef7::player_level(&mut initial).await?;
    if previous_level >= 500 {
        return Err(format!("step=seed-precondition observed={previous_level}").into());
    }
    let initial_session = initial.join_snapshot().game_session_id;
    request_fixture_control(
        uuid_text(initial_session.as_bytes()),
        "--profile",
        "g35-knight".to_owned(),
    )
    .await?;
    evidence(&format!(
        "FIXTURE row=G35.full profile=g35-knight level=500 session={}",
        uuid_text(initial_session.as_bytes())
    ));
    harness_support::asserted_logout(&mut initial, clients.url).await?;
    drop(initial);
    let mut client = connect_character(clients, 0xe6, 1).await?;
    if client.join_snapshot().game_session_id == initial_session {
        return Err("step=seed-relog observed=reused-session".into());
    }
    let level = full_e2ef7::player_level(&mut client).await?;
    if level != 500 {
        return Err(format!("step=derived-level expected=500 observed={level}").into());
    }
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let durable_level: i32 = sqlx::query_scalar(
        "SELECT level::integer FROM game_character_progression_state WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(characters[1].as_slice())
    .fetch_one(&mut database)
    .await?;
    if durable_level != 500 {
        return Err(format!("step=durable-level expected=500 observed={durable_level}").into());
    }
    evidence("G35_CHECK step=derived-level expected=500 client=500 postgres=500");
    let mut observed = Vec::new();
    for key in BOSSES {
        let outcome = lever(&mut client, key).await?;
        observed.push(format!(
            "{}={outcome}",
            key.rsplit('.').next().unwrap_or(key)
        ));
    }
    harness_support::asserted_logout(&mut client, clients.url).await?;
    Ok(observed.join(","))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classify_names_each_reply_shape() {
        let refused = wire::BossActivityReply::Refused(wire::BossActivityRefusal::Level);
        assert_eq!(
            classify(CommandStatus::Rejected, Some(&refused)),
            "refused-Level"
        );
        assert_eq!(classify(CommandStatus::Rejected, None), "status-Rejected");
        let entered = wire::BossActivityReply::Accepted {
            handoff: [0; 16],
            deadline_unix_ms: None,
        };
        assert_eq!(classify(CommandStatus::Accepted, Some(&entered)), "entered");
    }
}
