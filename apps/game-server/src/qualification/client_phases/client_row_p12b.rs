//! P12b client row (Cyclopedia badges) over a live Session: read the account's badges, hide one
//! earned badge from the public view, refuse a foreign query, read the choice again after a fresh
//! admission and restore it. Every reply is compared with the durable rows (read-only SQL), and
//! the captured request and reply bytes are replayed through the native Cyclopedia character
//! panel in `crates/client-ui/src/features/0199-cyclopedia-character/tests/e2e_p12b.rs`.
use super::client_row_i17::{hex, write_capture};
use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_protocol_oteryn::CommandStatus;
use oteryn_protocol_oteryn::cyclopedia_character::{
    CAPABILITY_CYCLOPEDIA_CHARACTER_V1, COMMAND_TYPE_CYCLOPEDIA_BADGES, badge_visibility as vis,
};
use sqlx::Connection;

const ACCOUNT_OF: &str =
    "(SELECT account_id FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid)";

/// Earned badge ids, the ids hidden from the public view and the visibility receipts.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Durable {
    earned: Vec<u8>,
    hidden: Vec<u8>,
    receipts: i64,
}

async fn ids(
    database: &mut sqlx::PgConnection,
    sql: String,
    character: &[u8],
) -> TestResult<Vec<u8>> {
    let rows: Vec<i16> = sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
        .bind(character)
        .fetch_all(database)
        .await?;
    Ok(rows
        .into_iter()
        .map(u8::try_from)
        .collect::<Result<_, _>>()?)
}

async fn durable(clients: &SeamClients<'_>) -> TestResult<Durable> {
    let character = clients.characters[1].as_slice();
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let earned = ids(
        &mut database,
        format!(
            "SELECT badge FROM game_account_badges WHERE account_id={ACCOUNT_OF} ORDER BY badge"
        ),
        character,
    )
    .await?;
    let hidden = ids(
        &mut database,
        format!(
            "SELECT badge FROM game_account_badge_visibility WHERE account_id={ACCOUNT_OF} AND NOT is_public ORDER BY badge"
        ),
        character,
    )
    .await?;
    let receipts = sqlx::query_scalar(
        "SELECT count(*) FROM game_account_badge_visibility_receipts WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(character)
    .fetch_one(&mut database)
    .await?;
    Ok(Durable {
        earned,
        hidden,
        receipts,
    })
}

/// Send one badge request, record it, and return the reply of an accepted request.
async fn exchange(
    client: &mut DevClientSession,
    log: &mut String,
    label: &str,
    request: vis::Request,
    accepted: bool,
) -> TestResult<Option<vis::Reply>> {
    let payload = request.encode();
    let reply = client
        .session_mut()
        .gated_command(
            CAPABILITY_CYCLOPEDIA_CHARACTER_V1,
            COMMAND_TYPE_CYCLOPEDIA_BADGES,
            &payload,
        )
        .await?;
    let wanted = if accepted {
        CommandStatus::Accepted
    } else {
        CommandStatus::Rejected
    };
    if reply.status != wanted {
        return Err(format!("step={label};observed={:?};needed={wanted:?}", reply.status).into());
    }
    log.push_str(&format!(
        "cmd {label} {CAPABILITY_CYCLOPEDIA_CHARACTER_V1} {COMMAND_TYPE_CYCLOPEDIA_BADGES} {} {:?} {}\n",
        hex(&payload),
        reply.status,
        if reply.payload.is_empty() {
            "-".to_owned()
        } else {
            hex(&reply.payload)
        }
    ));
    if !accepted {
        return Ok(None);
    }
    Ok(Some(vis::Reply::decode(&reply.payload).map_err(
        |error| format!("step={label};observed=undecodable:{error:?}"),
    )?))
}

/// The reply must list exactly the durable earned and hidden badges.
fn matches(label: &str, reply: Option<vis::Reply>, truth: &Durable) -> TestResult {
    let reply = reply.ok_or("accepted reply absent")?;
    let earned: Vec<u8> = reply.earned.iter().map(|badge| badge.id()).collect();
    let hidden: Vec<u8> = reply.hidden.iter().map(|badge| badge.id()).collect();
    if earned != truth.earned || hidden != truth.hidden {
        return Err(format!(
            "step={label};observed=reply:{earned:?}/{hidden:?};needed=durable:{truth:?}"
        )
        .into());
    }
    Ok(())
}

async fn logout(client: &mut DevClientSession) -> TestResult {
    let result = client.session_mut().logout().await?.result;
    if result != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted) {
        return Err(format!("step=logout;observed={result:?}").into());
    }
    Ok(())
}

async fn journey(clients: &SeamClients<'_>) -> TestResult<String> {
    let mut log = String::new();
    let mut client = connect_world(clients, 0x6a).await?;
    if !client
        .selected_capabilities()
        .contains(&CAPABILITY_CYCLOPEDIA_CHARACTER_V1)
    {
        return Err("step=admission;needed:capability-199".into());
    }
    let session = client.join_snapshot().game_session_id;
    let query = vis::Request::Query(None);
    // The query refreshes the durable grants, so the truth is read after it.
    let reply = exchange(&mut client, &mut log, "query", query, true).await?;
    let before = durable(clients).await?;
    matches("query", reply, &before)?;
    let Some(&id) = before.earned.first() else {
        return Err(
            "step=badges;observed=none-earned;needed:account-meeting-a-global-badge-rule".into(),
        );
    };
    if before.hidden.contains(&id) {
        return Err(format!("step=baseline;observed=badge-{id}-already-hidden").into());
    }
    let badge = oteryn_protocol_oteryn::cyclopedia_character::Badge::from_id(id)
        .ok_or("step=baseline;observed=unknown-badge")?;

    let hide = vis::Request::Set {
        badge,
        public: false,
    };
    let reply = exchange(&mut client, &mut log, "hide", hide, true).await?;
    let hidden = durable(clients).await?;
    matches("hide", reply, &hidden)?;
    if hidden.earned != before.earned
        || !hidden.hidden.contains(&id)
        || hidden.receipts != before.receipts + 1
    {
        return Err(format!("step=hide;observed={hidden:?};before={before:?}").into());
    }

    let foreign = vis::Request::Query(Some([0xff; 16]));
    exchange(&mut client, &mut log, "foreign", foreign, false).await?;
    if durable(clients).await? != hidden {
        return Err("step=foreign;observed=durable-state-changed".into());
    }
    logout(&mut client).await?;

    let mut fresh = connect_world(clients, 0x6b).await?;
    if fresh.join_snapshot().game_session_id == session {
        return Err("step=relog;observed=reused-session".into());
    }
    let reply = exchange(&mut fresh, &mut log, "relog-query", query, true).await?;
    matches("relog-query", reply, &hidden)?;

    let show = vis::Request::Set {
        badge,
        public: true,
    };
    let reply = exchange(&mut fresh, &mut log, "restore", show, true).await?;
    let restored = durable(clients).await?;
    matches("restore", reply, &restored)?;
    if restored.hidden != before.hidden || restored.receipts != hidden.receipts + 1 {
        return Err(format!("step=restore;observed={restored:?};before={before:?}").into());
    }
    logout(&mut fresh).await?;

    log.push_str(&format!("expect badge {id}\n"));
    write_capture("p12b-exchanges.txt", &log)?;
    Ok(format!(
        "badge={id};earned={};durable=pass",
        before.earned.len()
    ))
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let result =
        verdict::indexed_timeout(Duration::from_secs(120), verdict::observe(journey(clients)))
            .await;
    let (status, detail) = match result {
        Ok(Ok(detail)) => ("PASS", detail),
        Ok(Err(error)) => ("FAIL", error.to_string()),
        Err(_) => ("FAIL", "step=journey;observed=timeout".to_owned()),
    };
    evidence(&format!(
        "e2e_all scenario=P12b.client status={status} seconds={:.3} evidence={}",
        started.elapsed().as_secs_f64(),
        detail.split_whitespace().collect::<Vec<_>>().join("-")
    ));
}
