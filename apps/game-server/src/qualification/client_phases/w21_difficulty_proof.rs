//! Capture command 431 on the live node after checking its PostgreSQL draft and fresh-session fence.
use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_dev_client::client_runtime::{
    boss_difficulty::{Refusal, Reply},
    raw_feature,
};
use oteryn_dev_client::client_ui::boss_difficulty::{
    BossDifficultyPanel, Intent, apply_result, request,
};
use oteryn_protocol_oteryn::boss_difficulty::{
    CAPABILITY_BOSS_DIFFICULTY_PITY_V1, CAPABILITY_BOSS_DIFFICULTY_V1, boss_maximum,
};
use oteryn_protocol_oteryn::boss_encounter::CAPABILITY_BOSS_ENCOUNTER_V1;
use oteryn_protocol_oteryn::logout::LogoutResult;
use serde_json::{Value, json};

async fn act(
    client: &mut DevClientSession,
    panel: &mut BossDifficultyPanel,
    exchanges: &mut Vec<Value>,
    intent: Intent,
    step: &'static str,
) -> TestResult<Reply> {
    verdict::Harness::global().progress(step);
    let command = request(panel, intent).ok_or_else(|| format!("step={step} no-command"))?;
    let result = raw_feature::send(client.session_mut(), &command).await?;
    if result.status != CommandStatus::Accepted || !apply_result(panel, &result) {
        return Err(format!("step={step} status={:?}", result.status).into());
    }
    exchanges.push(json!({
        "step": step,
        "capability": command.capability,
        "command_type": command.kind,
        "request": command.payload,
        "command_id": result.command_id,
        "server_sequence": result.server_sequence,
        "status": result.status as u32,
        "reply": result.payload,
    }));
    panel
        .reply
        .clone()
        .ok_or_else(|| format!("step={step} no-reply").into())
}

async fn context_row(
    clients: &SeamClients<'_>,
    context: [u8; 16],
) -> TestResult<(i16, bool, bool)> {
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let row = sqlx::query_as(
        "SELECT selected_difficulty, closed, start_command_id IS NOT NULL
         FROM game_boss_difficulty_contexts WHERE context_id = encode($1,'hex')::uuid",
    )
    .bind(context.as_slice())
    .fetch_one(&mut database)
    .await?;
    database.close().await?;
    Ok(row)
}

async fn logout(client: &mut DevClientSession) -> TestResult {
    let reply = client.session_mut().logout().await?;
    if reply.result != Some(LogoutResult::Accepted) {
        return Err(format!("step=logout result={:?}", reply.result).into());
    }
    Ok(())
}

pub(super) async fn journey(clients: &SeamClients<'_>) -> TestResult<String> {
    let mut client = connect_world(clients, 0xd1).await?;
    let session = client.join_snapshot().game_session_id;
    let capabilities = client.selected_capabilities().to_vec();
    if !capabilities.contains(&CAPABILITY_BOSS_ENCOUNTER_V1)
        || !capabilities.contains(&CAPABILITY_BOSS_DIFFICULTY_V1)
    {
        return Err("step=admission missing-capability-117-or-225".into());
    }
    let pity_selected = capabilities.contains(&CAPABILITY_BOSS_DIFFICULTY_PITY_V1);
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    // The captured lever set is bounded to 256 candidates plus First Dragon.
    let rooms: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT boss_key, boss_creature_key, content_revision
         FROM game_boss_room_catalogue WHERE enabled ORDER BY boss_key LIMIT 257",
    )
    .fetch_all(&mut database)
    .await?;
    database.close().await?;
    let profiled_rooms = rooms
        .iter()
        .filter(|(boss, creature, _)| {
            boss_maximum(boss)
                .or_else(|| boss_maximum(creature))
                .is_some()
        })
        .count();
    evidence(&format!(
        "W21_DIFFICULTY_CATALOGUE enabled_rooms={} accepted_profiles={profiled_rooms}",
        rooms.len()
    ));
    let (boss, creature, revision) = rooms.first().ok_or("step=open no-enabled-boss-room")?;

    let mut exchanges = Vec::new();
    let mut panel = BossDifficultyPanel {
        selected: true,
        pity_selected,
        boss_key: boss.clone(),
        ..Default::default()
    };
    let (context, opening) = match act(
        &mut client,
        &mut panel,
        &mut exchanges,
        Intent::Open,
        "open",
    )
    .await?
    {
        Reply::Window {
            context,
            boss_key,
            boss_creature_key,
            content_revision,
            selected_difficulty,
            unlocked_max,
            ..
        } if context != [0; 16]
            && &boss_key == boss
            // Non-progress windows omit the creature field; the decoder uses the boss key.
            && &boss_creature_key == if unlocked_max == 0 { boss } else { creature }
            && &content_revision == revision =>
        {
            (context, selected_difficulty)
        }
        other => return Err(format!("step=open observed={other:?}").into()),
    };
    if context_row(clients, context).await? != (i16::try_from(opening)?, false, false) {
        return Err("step=open durable-draft-mismatch".into());
    }

    let chosen = if opening == 5 { 4 } else { 5 };
    let draft = i16::try_from(chosen)?;
    panel.difficulty = chosen;
    match act(
        &mut client,
        &mut panel,
        &mut exchanges,
        Intent::Preview,
        "preview",
    )
    .await?
    {
        Reply::Window {
            context: returned,
            boss_key,
            selected_difficulty,
            ..
        } if returned == context && &boss_key == boss && selected_difficulty == chosen => {}
        other => return Err(format!("step=preview observed={other:?}").into()),
    }
    if context_row(clients, context).await? != (draft, false, false) {
        return Err("step=preview durable-selection-mismatch".into());
    }

    let start = act(
        &mut client,
        &mut panel,
        &mut exchanges,
        Intent::Start,
        "start",
    )
    .await?;
    if start
        != (Reply::Refused {
            context: Some(context),
            reason: Refusal::NoAcceptedProfile,
        })
    {
        return Err(format!("step=start observed={start:?}").into());
    }
    if context_row(clients, context).await? != (draft, false, false) {
        return Err("step=start refusal-mutated-draft".into());
    }

    // The native form accepts the context text retained from the preview.
    panel.context = Some(context);
    let cancel = act(
        &mut client,
        &mut panel,
        &mut exchanges,
        Intent::Cancel,
        "cancel",
    )
    .await?;
    if cancel != (Reply::Closed { context })
        || context_row(clients, context).await? != (draft, true, false)
    {
        return Err(format!("step=cancel observed={cancel:?} durable-close-required").into());
    }
    logout(&mut client).await?;
    drop(client);

    let mut fresh = connect_world(clients, 0xd2).await?;
    if fresh.join_snapshot().game_session_id == session {
        return Err("step=relog session-reused".into());
    }
    panel.context = Some(context);
    let stale = act(
        &mut fresh,
        &mut panel,
        &mut exchanges,
        Intent::Preview,
        "fresh-preview",
    )
    .await?;
    if stale
        != (Reply::Refused {
            context: Some(context),
            reason: Refusal::ContextMissing,
        })
        || context_row(clients, context).await? != (draft, true, false)
    {
        return Err(format!("step=relog observed={stale:?} closed-draft-required").into());
    }
    logout(&mut fresh).await?;

    if let Some(directory) = std::env::var_os("E2E_ALL_CAPTURE_DIR") {
        let capture = json!({
            "scenario": "W21.full",
            "selected_capabilities": capabilities,
            "boss_key": boss,
            "difficulty": chosen,
            "exchanges": exchanges,
        });
        std::fs::write(
            Path::new(&directory).join("w21_difficulty.json"),
            serde_json::to_vec(&capture)?,
        )?;
    }
    evidence(
        "W21_DIFFICULTY_PROOF status=PASS opened=true preview_persisted=true refusal_preserved_draft=true cancelled=true fresh_session_readback=true",
    );
    Ok(boss.clone())
}
