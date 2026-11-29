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

const BOSS: &str = "oteryn:boss.mimar_haffar";
const CREATURE: &str = "oteryn:creature.mimar_haffar";
const MAXIMUM: u16 = 25;
const OPENING: u16 = 1;
const PREVIEW: u16 = 2;

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let result =
        verdict::indexed_timeout(Duration::from_secs(90), verdict::observe(journey(clients))).await;
    let (status, detail) = match result {
        Ok(Ok(())) => ("FAIL", "step=client-replay-required".to_owned()),
        Ok(Err(error)) => ("FAIL", compact(&error.to_string())),
        Err(_) => ("FAIL", "step=journey-observed=timeout".to_owned()),
    };
    evidence(&format!(
        "e2e_all scenario=W21.full status={status} seconds={:.3} evidence={detail}",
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
) -> TestResult<Reply> {
    let command = request(panel, intent)
        .ok_or_else(|| format!("step={step} observed=client-panel-built-no-command"))?;
    let result = raw_feature::send(client.session_mut(), &command).await?;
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
    let reply = panel
        .reply
        .clone()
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

async fn journey(clients: &SeamClients<'_>) -> TestResult {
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
        act(&mut client, &mut panel, Intent::Open, "open").await?,
        OPENING,
    )?;
    panel.difficulty = PREVIEW;
    let preview_context = expect_window(
        act(&mut client, &mut panel, Intent::Preview, "preview").await?,
        PREVIEW,
    )?;
    let open_preview = Some((Some(i32::from(PREVIEW)), false));
    if preview_context != context || context_row(clients, context).await? != open_preview {
        return Err("step=preview observed=wrong-context-or-durable-preview".into());
    }

    match act(&mut client, &mut panel, Intent::Cancel, "cancel").await? {
        Reply::Closed { context: closed } if closed == context => {}
        other => return Err(format!("step=cancel observed={other:?}").into()),
    }
    let closed_preview = Some((Some(i32::from(PREVIEW)), true));
    if context_row(clients, context).await? != closed_preview {
        return Err("step=cancel observed=wrong-durable-preview".into());
    }

    let locked_context = expect_window(
        act(&mut client, &mut panel, Intent::Open, "open-locked").await?,
        OPENING,
    )?;
    if locked_context == context {
        return Err("step=open-locked observed=reused-context".into());
    }
    panel.difficulty = PREVIEW;
    match act(&mut client, &mut panel, Intent::Start, "start-locked").await? {
        Reply::Refused {
            context: Some(replied),
            reason: Refusal::DifficultyLocked,
        } if replied == locked_context => {}
        other => return Err(format!("step=start-locked observed={other:?}").into()),
    }
    if context_row(clients, locked_context).await? != Some((Some(i32::from(OPENING)), false)) {
        return Err("step=start-locked observed=refusal-mutated-context".into());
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
        act(&mut relog, &mut panel, Intent::Open, "relog-open").await?,
        OPENING,
    )?;
    if fresh == context || fresh == locked_context {
        return Err("step=relog-open observed=reused-context".into());
    }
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
