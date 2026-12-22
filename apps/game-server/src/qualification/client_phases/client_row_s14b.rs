//! S14b.client: the member browses the leader's advertisement, requests to join and cancels, with
//! each state read from the client's own panels on both sides.
use super::client_row_i17::write_capture;
use super::client_row_s14a::{advertise, ensure, logout, panels, record, report, send};
use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_dev_client::client_runtime::server_mechanic::CommandStatus;
use oteryn_dev_client::client_ui::team_finder as finder;
use oteryn_protocol_oteryn::team_finder::{LeaderListing, TeamTarget};

pub(super) fn team_listing() -> LeaderListing {
    LeaderListing {
        min_level: 3,
        max_level: 4_321,
        vocation_mask: 0x3f,
        slots: 7,
        free_slots: 7,
        party_members_join: false,
        timestamp: 1,
        target: TeamTarget::Boss(1),
    }
}

/// Read the first browse page and select the row showing `want`; its membership status, or
/// `None` when the page does not list it.
pub(super) async fn browse(
    client: &mut DevClientSession,
    panel: &mut finder::Panel,
    log: &mut String,
    want: &LeaderListing,
) -> TestResult<Option<finder::MemberStatus>> {
    let command = finder::query(panel, false, false);
    let (command, reply) = send(client, command, "browse").await?;
    let applied = finder::apply_result(panel, &reply);
    let text = finder::panel_text(panel);
    record(log, "member", "browse", 0, &command, &reply, &text);
    ensure(applied, "browse", (reply.status, &panel.feedback))?;
    let found = match panel.result.as_ref() {
        Some(finder::TeamFinderResult::Browse { listings, .. }) => panel
            .visible_indices()
            .iter()
            .enumerate()
            .find(|(_, index)| listings[**index].listing == *want)
            .map(|(row, index)| (row, listings[*index].status)),
        other => return Err(format!("step=browse;observed={other:?}").into()),
    };
    Ok(found.map(|(row, status)| {
        panel.selected_row = row;
        status
    }))
}

/// Request or cancel on the selected browse row and require the server to confirm it.
pub(super) async fn member_action(
    client: &mut DevClientSession,
    panel: &mut finder::Panel,
    log: &mut String,
    cancel: bool,
) -> TestResult {
    let op = if cancel { "cancel" } else { "request" };
    let row = panel.selected_row;
    let command = finder::member(panel, cancel);
    let (command, reply) = send(client, command, op).await?;
    finder::apply_result(panel, &reply);
    let text = finder::panel_text(panel);
    record(log, "member", op, row, &command, &reply, &text);
    ensure(
        reply.status == CommandStatus::Accepted
            && panel.feedback == "Decision confirmed; refresh to see current membership",
        op,
        (reply.status, &panel.feedback),
    )
}

/// The leader's applicants view; returns the row and status of the only applicant, if any.
pub(super) async fn applicant(
    client: &mut DevClientSession,
    panel: &mut finder::Panel,
    log: &mut String,
) -> TestResult<Option<(usize, finder::MemberStatus)>> {
    let command = finder::query(panel, true, false);
    let (command, reply) = send(client, command, "applicants").await?;
    let applied = finder::apply_result(panel, &reply);
    let text = finder::panel_text(panel);
    record(log, "lead", "applicants", 0, &command, &reply, &text);
    ensure(applied, "applicants", (reply.status, &panel.feedback))?;
    let Some(finder::TeamFinderResult::Applicants { members, .. }) = panel.result.as_ref() else {
        return Err("step=applicants;observed=no-applicants-page".into());
    };
    ensure(members.len() <= 2, "applicants", members.len())?;
    let found = members.get(1).map(|member| member.status);
    Ok(found.map(|status| {
        panel.selected_row = 1;
        (1, status)
    }))
}

async fn journey(clients: &SeamClients<'_>) -> TestResult<String> {
    let want = team_listing();
    let mut log = String::new();
    let mut lead = connect_character(clients, 0x10, 0).await?;
    let mut member = connect_world(clients, 0x11).await?;
    let (mut ad, mut lead_panel) = panels(&lead)?;
    let (_, mut member_panel) = panels(&member)?;
    advertise(&mut lead, &mut ad, &mut log, "remove", None).await?;
    advertise(&mut lead, &mut ad, &mut log, "upsert", Some(want)).await?;
    let state = browse(&mut member, &mut member_panel, &mut log, &want).await?;
    ensure(
        state == Some(finder::MemberStatus::None),
        "browse-initial",
        state,
    )?;

    member_action(&mut member, &mut member_panel, &mut log, false).await?;
    let state = browse(&mut member, &mut member_panel, &mut log, &want).await?;
    ensure(
        state == Some(finder::MemberStatus::Pending),
        "request-status",
        state,
    )?;
    let waiting = applicant(&mut lead, &mut lead_panel, &mut log).await?;
    ensure(
        waiting.map(|(_, status)| status) == Some(finder::MemberStatus::Pending),
        "leader-sees-pending",
        waiting,
    )?;

    member_action(&mut member, &mut member_panel, &mut log, true).await?;
    let state = browse(&mut member, &mut member_panel, &mut log, &want).await?;
    ensure(
        state == Some(finder::MemberStatus::None),
        "cancel-status",
        state,
    )?;
    let waiting = applicant(&mut lead, &mut lead_panel, &mut log).await?;
    ensure(waiting.is_none(), "leader-sees-cancel", waiting)?;

    advertise(&mut lead, &mut ad, &mut log, "remove", None).await?;
    let state = browse(&mut member, &mut member_panel, &mut log, &want).await?;
    ensure(state.is_none(), "removed-not-browsable", state)?;
    logout(&mut member).await?;
    logout(&mut lead).await?;
    write_capture("s14b-exchanges.txt", &log)?;
    Ok("client-panels-show-browse-request-cancel-and-removal".to_owned())
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    report("S14b.client", 180, journey(clients)).await;
}
