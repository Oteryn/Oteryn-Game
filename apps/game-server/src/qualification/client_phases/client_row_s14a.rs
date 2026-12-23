//! S14a.client: the S14a.full lifecycle (create, edit, remove, malformed refusal, advertisement
//! ending with the session) driven through the client's own panels. Every server reply is applied
//! by the production leader panel, and what the server holds is read back through the production
//! applicants view, never from the row's own request.
//!
//! The helpers here are shared with the S14b and S14c client rows.
use super::client_row_i17::{hex, write_capture};
use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_dev_client::client_runtime::server_mechanic::{
    CommandStatus, ServerMechanicCommand, ServerMechanicResponse,
};
use oteryn_dev_client::client_ui::{team_finder as finder, team_finder_leader as advert};
use oteryn_protocol_oteryn::team_finder::{LeaderListing, TeamTarget};
use sqlx::Connection;

pub(super) fn ensure(ok: bool, step: &str, observed: impl std::fmt::Debug) -> TestResult {
    if ok {
        Ok(())
    } else {
        Err(format!("step={step};observed={observed:?}").into())
    }
}

pub(super) fn hex_or_dash(bytes: &[u8]) -> String {
    if bytes.is_empty() {
        "-".to_owned()
    } else {
        hex(bytes)
    }
}

/// Send one panel command as the client would and return the server's reply.
pub(super) async fn send(
    client: &mut DevClientSession,
    command: Option<ServerMechanicCommand>,
    step: &str,
) -> TestResult<(ServerMechanicCommand, ServerMechanicResponse)> {
    let command = command.ok_or_else(|| format!("step={step};observed=panel-built-no-command"))?;
    let reply = client
        .session_mut()
        .gated_command(command.capability, command.command_type, &command.payload)
        .await?;
    Ok((command, reply))
}

/// One capture line: actor, operation, selected row, sent command, reply and the panel text
/// shown after the reply was applied.
pub(super) fn record(
    log: &mut String,
    actor: &str,
    op: &str,
    row: usize,
    command: &ServerMechanicCommand,
    reply: &ServerMechanicResponse,
    text: &str,
) {
    log.push_str(&format!(
        "{actor} {op} {row} {} {} {} {:?} {} {}\n",
        command.capability,
        command.command_type,
        hex_or_dash(&command.payload),
        reply.status,
        hex_or_dash(&reply.payload),
        hex_or_dash(text.as_bytes())
    ));
}

pub(super) fn panels(client: &DevClientSession) -> TestResult<(advert::Panel, finder::Panel)> {
    let capabilities = client.selected_capabilities();
    for capability in [200, 232] {
        ensure(
            capabilities.contains(&capability),
            "capability",
            format!("needed=capability-{capability}-selected-at-join"),
        )?;
    }
    Ok((
        advert::Panel {
            selected: true,
            ..Default::default()
        },
        finder::Panel {
            selected: true,
            ..Default::default()
        },
    ))
}

/// Publish (`Some`) or remove (`None`) the own advertisement through the leader panel and
/// require the server to confirm it.
pub(super) async fn advertise(
    client: &mut DevClientSession,
    panel: &mut advert::Panel,
    log: &mut String,
    op: &str,
    listing: Option<LeaderListing>,
) -> TestResult {
    let command = advert::protocol::request(panel, listing);
    let (command, reply) = send(client, command, op).await?;
    advert::protocol::apply_result(panel, &reply);
    let text = advert::view::panel_text(panel);
    record(log, "advert", op, 0, &command, &reply, &text);
    ensure(
        reply.status == CommandStatus::Accepted
            && panel.confirmed == listing
            && panel.feedback == "Advertisement confirmed",
        op,
        (reply.status, &panel.feedback),
    )
}

/// What the server holds for this leader, as the client's applicants view decodes it.
pub(super) async fn own_listing(
    client: &mut DevClientSession,
    panel: &mut finder::Panel,
    log: &mut String,
    actor: &str,
) -> TestResult<Option<LeaderListing>> {
    let command = finder::query(panel, true, false);
    let (command, reply) = send(client, command, "applicants").await?;
    let applied = finder::apply_result(panel, &reply);
    let text = finder::panel_text(panel);
    record(log, actor, "applicants", 0, &command, &reply, &text);
    ensure(applied, "applicants", (reply.status, &panel.feedback))?;
    match panel.result.as_ref() {
        Some(finder::TeamFinderResult::Applicants { listing, .. }) => Ok(*listing),
        other => Err(format!("step=applicants;observed={other:?}").into()),
    }
}

pub(super) async fn count(clients: &SeamClients<'_>, index: usize, sql: &str) -> TestResult<i64> {
    let mut connection = sqlx::PgConnection::connect(clients.url).await?;
    let count: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(sql.to_owned()))
        .bind(clients.characters[index].as_slice())
        .fetch_one(&mut connection)
        .await?;
    Ok(count)
}

pub(super) async fn logout(client: &mut DevClientSession) -> TestResult {
    let reply = client.session_mut().logout().await?;
    ensure(
        reply.result == Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted),
        "logout",
        reply.result,
    )
}

/// Run one client journey under the row's deadline and emit its single verdict line.
pub(super) async fn report(
    scenario: &str,
    seconds: u64,
    journey: impl std::future::Future<Output = TestResult<String>>,
) {
    let started = std::time::Instant::now();
    let result =
        verdict::indexed_timeout(Duration::from_secs(seconds), verdict::observe(journey)).await;
    let (status, detail) = match result {
        Ok(Ok(detail)) => ("PASS", detail),
        Ok(Err(error)) => ("FAIL", error.to_string()),
        Err(_) => ("FAIL", "step=journey;observed=timeout".to_owned()),
    };
    evidence(&format!(
        "e2e_all scenario={scenario} status={status} seconds={:.3} evidence={}",
        started.elapsed().as_secs_f64(),
        detail.split_whitespace().collect::<Vec<_>>().join("-")
    ));
}

const TEMPLATE_ANY: &str = "SELECT count(*) FROM game_team_finder_leader_listings WHERE leader_character_id=encode($1,'hex')::uuid";

fn listing(min_level: u16, max_level: u16, slots: u16, free_slots: u16) -> LeaderListing {
    LeaderListing {
        min_level,
        max_level,
        vocation_mask: 0x3f,
        slots,
        free_slots,
        party_members_join: false,
        timestamp: 1,
        target: TeamTarget::Boss(1),
    }
}

async fn journey(clients: &SeamClients<'_>) -> TestResult<String> {
    let first = listing(11, 1_234, 5, 4);
    let edited = LeaderListing {
        vocation_mask: 0x0f,
        party_members_join: true,
        timestamp: 2,
        target: TeamTarget::Quest(7),
        ..listing(22, 1_500, 4, 2)
    };
    let mut log = String::new();
    let mut client = connect_world(clients, 0x0e).await?;
    let (mut ad, mut own) = panels(&client)?;
    advertise(&mut client, &mut ad, &mut log, "remove", None).await?;
    ensure(
        own_listing(&mut client, &mut own, &mut log, "own")
            .await?
            .is_none(),
        "baseline",
        "advertisement-present",
    )?;

    let command = advert::protocol::request(&mut ad, Some(first)).map(|mut command| {
        command.payload = vec![0xff];
        command
    });
    let (command, reply) = send(&mut client, command, "upsert-malformed").await?;
    advert::protocol::apply_result(&mut ad, &reply);
    let text = advert::view::panel_text(&ad);
    record(
        &mut log,
        "advert",
        "upsert-malformed",
        0,
        &command,
        &reply,
        &text,
    );
    ensure(
        reply.status == CommandStatus::Rejected
            && ad.confirmed.is_none()
            && ad.feedback == "The server refused the request",
        "upsert-malformed",
        (reply.status, &ad.feedback),
    )?;
    ensure(
        own_listing(&mut client, &mut own, &mut log, "own")
            .await?
            .is_none(),
        "upsert-malformed",
        "advertisement-written",
    )?;

    for (op, sent) in [("upsert-first", first), ("upsert-edited", edited)] {
        advertise(&mut client, &mut ad, &mut log, op, Some(sent)).await?;
        let held = own_listing(&mut client, &mut own, &mut log, "own").await?;
        ensure(held == Some(sent), op, held)?;
    }

    advertise(&mut client, &mut ad, &mut log, "remove", None).await?;
    let held = own_listing(&mut client, &mut own, &mut log, "own").await?;
    ensure(held.is_none(), "remove", held)?;
    ensure(
        count(clients, 1, TEMPLATE_ANY).await? == 0,
        "remove-durable",
        "template-remains",
    )?;

    advertise(&mut client, &mut ad, &mut log, "upsert-first", Some(first)).await?;
    logout(&mut client).await?;

    let mut fresh = connect_world(clients, 0x0f).await?;
    let (mut ad, mut own) = panels(&fresh)?;
    log.push_str("relog\n");
    let held = own_listing(&mut fresh, &mut own, &mut log, "own").await?;
    ensure(held.is_none(), "relog-advertisement-ended", held)?;
    ensure(
        count(clients, 1, TEMPLATE_ANY).await? == 1,
        "template-after-relog",
        "template-lost",
    )?;
    advertise(&mut fresh, &mut ad, &mut log, "remove", None).await?;
    ensure(
        count(clients, 1, TEMPLATE_ANY).await? == 0,
        "remove-after-relog",
        "template-remains",
    )?;
    logout(&mut fresh).await?;
    write_capture("s14a-exchanges.txt", &log)?;
    Ok("client-panels-show-create-edit-remove-malformed-and-relog".to_owned())
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    report("S14a.client", 120, journey(clients)).await;
}
