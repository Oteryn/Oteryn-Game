//! W21 checks a fresh Mimar Haffar difficulty draft.
//! Global reference: https://tibia.fandom.com/wiki/Boss_Difficulty_System
//! Difficulty unlocks are individual and higher difficulties require a lower-difficulty victory.
use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_dev_client::client_runtime::{
    boss_difficulty::{Refusal, Reply},
    raw_feature,
};
use oteryn_dev_client::client_ui::boss_difficulty::{
    BossDifficultyPanel, Intent, apply_result, request,
};
use oteryn_protocol_oteryn::boss_difficulty::CAPABILITY_BOSS_DIFFICULTY_V1;
use std::io::Write;

const BOSS: &str = "oteryn:boss.mimar_haffar";
const CREATURE: &str = "oteryn:creature.mimar_haffar";
const MAXIMUM: u16 = 25;
const OPENING: u16 = 1;
const PREVIEW: u16 = 1;
const LOCKED: u16 = 2;

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let result =
        verdict::indexed_timeout(Duration::from_secs(90), verdict::observe(journey(clients))).await;
    let (status, detail) = match result {
        Ok(Ok(())) => return,
        Ok(Err(error)) => ("FAIL", compact(&error.to_string())),
        Err(_) => ("FAIL", "step=journey-observed=timeout".to_owned()),
    };
    evidence(&format!(
        "W21 journey={status} seconds={:.3} evidence={detail}",
        started.elapsed().as_secs_f64()
    ));
}

fn compact(value: &str) -> String {
    let token: String = value
        .split_whitespace()
        .collect::<Vec<_>>()
        .join("-")
        .chars()
        .take(300)
        .collect();
    if token.is_empty() {
        "unknown".to_owned()
    } else {
        token
    }
}

/// Send one panel intent and retain the wire identifiers for the outcome.
async fn act(
    client: &mut DevClientSession,
    panel: &mut BossDifficultyPanel,
    intent: Intent,
    step: &str,
    capture: &mut std::fs::File,
) -> TestResult<Reply> {
    let source = client.join_snapshot().game_session_id;
    let (payload, result) = if matches!(intent, Intent::Open) {
        use oteryn_protocol_oteryn::boss_encounter as wire;
        let payload =
            wire::encode_boss_key(BOSS).map_err(|error| format!("W21 lever: {error:?}"))?;
        let result = client
            .session_mut()
            .gated_command(
                wire::CAPABILITY_BOSS_ENCOUNTER_V1,
                wire::COMMAND_TYPE_BOSS_LEVER,
                &payload,
            )
            .await?;
        (payload, result)
    } else {
        let command = request(panel, intent)
            .ok_or_else(|| format!("step={step} observed=client-panel-built-no-command"))?;
        let result = raw_feature::send(client.session_mut(), &command).await?;
        (command.payload, result)
    };
    evidence(&format!(
        "W21 step={step} command_id={} server_sequence={} status={:?}",
        result.command_id, result.server_sequence, result.status
    ));
    if result.status != oteryn_protocol_oteryn::CommandStatus::Accepted
        || !apply_result(panel, &result)
    {
        return Err(format!(
            "step={step} observed=status:{:?},payload-bytes:{}",
            result.status,
            result.payload.len()
        )
        .into());
    }
    writeln!(
        capture,
        "{step} {} {} {} {} {} {}",
        uuid_text(source.as_bytes()),
        panel.pity_selected,
        result.command_id,
        result.server_sequence,
        hex(&payload),
        hex(&result.payload),
    )?;
    let (reply, _) = oteryn_dev_client::client_ui::boss_difficulty_pity::decode(
        panel.pity_selected,
        &result.payload,
    )
    .ok_or_else(|| format!("step={step} observed=no-reply"))?;
    if let Reply::Refused { reason, .. } = &reply {
        evidence(&format!(
            "W21 refusal={reason:?} step={step} command_id={} server_sequence={}",
            result.command_id, result.server_sequence
        ));
    }
    Ok(reply)
}

async fn context_row(
    clients: &SeamClients<'_>,
    context: [u8; 16],
) -> TestResult<Option<(Option<i32>, bool)>> {
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let row = sqlx::query_as("SELECT selected_difficulty::int4, closed FROM game_boss_difficulty_contexts WHERE context_id = encode($1,'hex')::uuid")
        .bind(context.as_slice())
        .fetch_optional(&mut database)
        .await?;
    database.close().await?;
    Ok(row)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

async fn journey(clients: &SeamClients<'_>) -> TestResult {
    let dir = std::env::var_os("OTERYN_W21_CAPTURE_DIR")
        .ok_or("W21 replay capture directory required")?;
    let dir = std::path::PathBuf::from(dir);
    let mut capture = std::fs::File::create_new(dir.join("commands.txt"))?;
    let mut client = connect_world(clients, 0xd1).await?;
    if !client
        .selected_capabilities()
        .contains(&CAPABILITY_BOSS_DIFFICULTY_V1)
    {
        return Err("step=admission observed=capability-225-not-selected".into());
    }
    let mut panel = BossDifficultyPanel {
        selected: true,
        pity_selected: client
            .selected_capabilities()
            .contains(&oteryn_protocol_oteryn::boss_difficulty::CAPABILITY_BOSS_DIFFICULTY_PITY_V1),
        boss_key: BOSS.to_owned(),
        ..Default::default()
    };
    let context = expect_window(
        act(&mut client, &mut panel, Intent::Open, "open", &mut capture).await?,
        OPENING,
    )?;
    panel.difficulty = PREVIEW;
    let preview_context = expect_window(
        act(
            &mut client,
            &mut panel,
            Intent::Preview,
            "preview",
            &mut capture,
        )
        .await?,
        PREVIEW,
    )?;
    let open_preview = Some((Some(i32::from(PREVIEW)), false));
    if preview_context != context || context_row(clients, context).await? != open_preview {
        return Err("step=preview observed=wrong-context-or-durable-preview".into());
    }

    match act(
        &mut client,
        &mut panel,
        Intent::Cancel,
        "cancel",
        &mut capture,
    )
    .await?
    {
        Reply::Closed { context: closed } if closed == context => {}
        other => return Err(format!("step=cancel observed={other:?}").into()),
    }
    let closed_preview = Some((Some(i32::from(PREVIEW)), true));
    if context_row(clients, context).await? != closed_preview {
        return Err("step=cancel observed=wrong-durable-preview".into());
    }

    let locked_context = expect_window(
        act(
            &mut client,
            &mut panel,
            Intent::Open,
            "open-locked",
            &mut capture,
        )
        .await?,
        OPENING,
    )?;
    if locked_context == context {
        return Err("step=open-locked observed=reused-context".into());
    }
    // Probe the server rule directly. The native client must block this choice.
    panel.difficulty = LOCKED;
    match act(
        &mut client,
        &mut panel,
        Intent::Start,
        "start-locked",
        &mut capture,
    )
    .await?
    {
        Reply::Refused {
            context: Some(replied),
            reason: Refusal::DifficultyLocked,
        } if replied == locked_context => {}
        other => return Err(format!("step=start-locked observed={other:?}").into()),
    }
    if context_row(clients, locked_context).await? != Some((Some(i32::from(OPENING)), false)) {
        return Err("step=start-locked observed=refusal-mutated-context".into());
    }
    if panel.context != Some(locked_context) || panel.difficulty != OPENING {
        return Err("step=start-locked observed=client-lost-draft".into());
    }
    let retained = expect_window(
        act(
            &mut client,
            &mut panel,
            Intent::Preview,
            "preview-retained",
            &mut capture,
        )
        .await?,
        OPENING,
    )?;
    if retained != locked_context {
        return Err("step=preview-retained observed=replaced-context".into());
    }
    let logout = client.session_mut().logout().await?;
    if logout.status != oteryn_protocol_oteryn::CommandStatus::Accepted
        || logout.result != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted)
    {
        return Err("step=logout observed=refused".into());
    }
    let mut relog = connect_world(clients, 0xd2).await?;
    if relog.join_snapshot().game_session_id == client.join_snapshot().game_session_id
        || context_row(clients, context).await? != closed_preview
        || context_row(clients, locked_context).await? != Some((Some(i32::from(OPENING)), false))
    {
        return Err("step=relog observed=wrong-session-or-durable-selection".into());
    }
    panel.boss_key = BOSS.to_owned();
    let fresh = expect_window(
        act(
            &mut relog,
            &mut panel,
            Intent::Open,
            "relog-open",
            &mut capture,
        )
        .await?,
        OPENING,
    )?;
    if fresh == context || fresh == locked_context {
        return Err("step=relog-open observed=reused-context".into());
    }
    let source = relog.join_snapshot().game_session_id;
    panel.difficulty = OPENING;
    match act(
        &mut relog,
        &mut panel,
        Intent::Start,
        "start-unlocked",
        &mut capture,
    )
    .await?
    {
        Reply::Closed { context } if context == fresh => {}
        other => return Err(format!("step=start-unlocked observed={other:?}").into()),
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while relog.join_snapshot().game_session_id == source {
        if tokio::time::Instant::now() >= deadline {
            return Err("step=start-unlocked missing=instance-admission".into());
        }
        relog.service_liveness(Duration::from_millis(25)).await?;
    }
    let destination = relog.join_snapshot().game_session_id;
    let scope = relog
        .session_mut()
        .activity_scope()
        .ok_or("missing W21 activity scope")?;
    if scope.source_session != *source.as_bytes()
        || scope.session != *destination.as_bytes()
        || !matches!(
            scope.scope,
            oteryn_protocol_oteryn::activity_scope::ActivityScope::Instance { .. }
        )
    {
        return Err("step=start-unlocked observed=wrong-instance-scope".into());
    }
    capture.sync_all()?;
    std::fs::File::create_new(dir.join("complete"))?;
    Ok(())
}

fn expect_window(reply: Reply, difficulty: u16) -> TestResult<[u8; 16]> {
    match reply {
        Reply::Window {
            context,
            boss_key,
            boss_creature_key,
            selected_difficulty,
            personal_highest: 0,
            unlocked_max: OPENING,
            maximum_difficulty: MAXIMUM,
            ..
        } if context != [0; 16]
            && boss_key == BOSS
            && boss_creature_key == CREATURE
            && selected_difficulty == difficulty =>
        {
            Ok(context)
        }
        other => Err(format!("expected-difficulty={difficulty} observed={other:?}").into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compact_is_one_token() {
        assert!(!compact("a b\nc").contains(char::is_whitespace));
    }
}
