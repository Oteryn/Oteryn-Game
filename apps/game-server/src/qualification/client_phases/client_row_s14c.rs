//! S14c.client: deny, invite and accept driven through the leader's applicants panel, each state
//! read from the client panels on both sides. The accept's party effect is shown by the client's
//! party panel: the invitation, the joined member and the leader's two-member roster.
use super::client_row_i17::{hex, write_capture};
use super::client_row_s14a::{
    advertise, ensure, hex_or_dash, logout, panels, record, report, send,
};
use super::client_row_s14b::{applicant, browse, member_action, team_listing};
use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_dev_client::client_runtime::party as wire;
use oteryn_dev_client::client_runtime::server_mechanic::CommandStatus;
use oteryn_dev_client::client_ui::party as party_ui;
use oteryn_dev_client::client_ui::team_finder as finder;

/// Invite (2), accept (3) or deny (4) the selected applicant.
async fn decide(
    client: &mut DevClientSession,
    panel: &mut finder::Panel,
    log: &mut String,
    op: &str,
    action: u8,
) -> TestResult<(CommandStatus, String)> {
    let row = panel.selected_row;
    let command = finder::leader(panel, action);
    let (command, reply) = send(client, command, op).await?;
    finder::apply_result(panel, &reply);
    let text = finder::panel_text(panel);
    record(log, "lead", op, row, &command, &reply, &text);
    Ok((reply.status, panel.feedback.clone()))
}

/// Send one party panel intent and apply the reply to that panel.
async fn party(
    client: &mut DevClientSession,
    panel: &mut party_ui::PartyPanel,
    log: &mut String,
    actor: &str,
    op: &str,
    intent: party_ui::Intent,
) -> TestResult<bool> {
    let command = party_ui::request(panel, intent)
        .ok_or_else(|| format!("step={op};observed={:?}", panel.feedback))?;
    let reply = wire::send(client.session_mut(), &command).await?;
    let confirmed = party_ui::apply_result(panel, &reply);
    log.push_str(&format!(
        "{actor} {op} 0 {} {} {} {:?} {} {} {}\n",
        wire::party::CAPABILITY_PARTY_V1,
        command.kind,
        hex_or_dash(&command.payload),
        reply.status,
        hex_or_dash(&reply.operation),
        reply.view.as_deref().map_or_else(|| "-".to_owned(), hex),
        hex_or_dash(party_ui::panel_text_at(panel, 0).as_bytes())
    ));
    Ok(confirmed)
}

/// The accept's party effect through both party panels. Returns the observation when the party
/// did not form.
async fn prove_party(
    lead: &mut DevClientSession,
    member: &mut DevClientSession,
    log: &mut String,
) -> TestResult<String> {
    let mut lead_party = party_ui::PartyPanel {
        selected: true,
        ..Default::default()
    };
    let mut member_party = party_ui::PartyPanel {
        selected: true,
        ..Default::default()
    };
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    loop {
        // Only the refresh that shows the invitation is kept in the capture.
        let mut attempt = String::new();
        party(
            member,
            &mut member_party,
            &mut attempt,
            "member",
            "party-refresh",
            party_ui::Intent::Refresh,
        )
        .await?;
        let invitation = member_party
            .state
            .as_ref()
            .and_then(|state| state.invitations.first())
            .map(|invitation| invitation.handle);
        if let Some(handle) = invitation {
            log.push_str(&attempt);
            member_party.selected_invitation = Some(handle);
            break;
        }
        if tokio::time::Instant::now() >= deadline {
            return Ok("member-has-no-party-invitation".to_owned());
        }
        member.service_liveness(Duration::from_millis(100)).await?;
    }
    if !party(
        member,
        &mut member_party,
        log,
        "member",
        "party-join",
        party_ui::Intent::Join,
    )
    .await?
    {
        return Ok(format!("invitation-accept:{:?}", member_party.feedback));
    }
    party(
        lead,
        &mut lead_party,
        log,
        "lead",
        "party-refresh",
        party_ui::Intent::Refresh,
    )
    .await?;
    let members = lead_party
        .state
        .as_ref()
        .map_or(0, |state| state.members.len());
    Ok(if members == 2 {
        String::new()
    } else {
        format!("leader-party-members:{members}")
    })
}

async fn journey(clients: &SeamClients<'_>) -> TestResult<String> {
    let want = team_listing();
    let mut log = String::new();
    let mut lead = connect_character(clients, 0x12, 0).await?;
    let mut member = connect_world(clients, 0x13).await?;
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
    for (op, action, expected) in [
        ("deny", 4, finder::MemberStatus::Denied),
        ("invite", 2, finder::MemberStatus::Invited),
    ] {
        let waiting = applicant(&mut lead, &mut lead_panel, &mut log).await?;
        ensure(
            waiting.map(|(_, status)| status) == Some(finder::MemberStatus::Pending),
            op,
            waiting,
        )?;
        let (status, feedback) = decide(&mut lead, &mut lead_panel, &mut log, op, action).await?;
        ensure(status == CommandStatus::Accepted, op, (status, feedback))?;
        let waiting = applicant(&mut lead, &mut lead_panel, &mut log).await?;
        ensure(
            waiting.map(|(_, status)| status) == Some(expected),
            op,
            waiting,
        )?;
        let state = browse(&mut member, &mut member_panel, &mut log, &want).await?;
        ensure(state == Some(expected), op, state)?;
        if action == 4 {
            member_action(&mut member, &mut member_panel, &mut log, true).await?;
            let state = browse(&mut member, &mut member_panel, &mut log, &want).await?;
            ensure(
                state == Some(finder::MemberStatus::None),
                "cancel-after-deny",
                state,
            )?;
            member_action(&mut member, &mut member_panel, &mut log, false).await?;
        }
    }

    let waiting = applicant(&mut lead, &mut lead_panel, &mut log).await?;
    ensure(waiting.is_some(), "accept", "no-applicant")?;
    let (accepted, feedback) = decide(&mut lead, &mut lead_panel, &mut log, "accept", 3).await?;
    let waiting = applicant(&mut lead, &mut lead_panel, &mut log).await?;
    let reached = waiting.map(|(_, status)| status) == Some(finder::MemberStatus::Accepted);
    let gap = if accepted == CommandStatus::Accepted && reached {
        prove_party(&mut lead, &mut member, &mut log).await?
    } else {
        "accept-not-reached".to_owned()
    };

    // Cleanup runs whatever Accept answered.
    for client in [&mut member, &mut lead] {
        if let Ok(leave) = wire::PartyCommand::intent(wire::party::PartyIntent::Leave) {
            wire::send(client.session_mut(), &leave).await.ok();
        }
    }
    let state = browse(&mut member, &mut member_panel, &mut log, &want).await?;
    if state.is_some() {
        // The answer to a cancel after accept is recorded, not judged, as in S14c.full.
        let row = member_panel.selected_row;
        let command = finder::member(&mut member_panel, true);
        let (command, reply) = send(&mut member, command, "cancel-cleanup").await?;
        finder::apply_result(&mut member_panel, &reply);
        let text = finder::panel_text(&member_panel);
        record(
            &mut log,
            "member",
            "cancel-cleanup",
            row,
            &command,
            &reply,
            &text,
        );
    }
    advertise(&mut lead, &mut ad, &mut log, "remove", None).await?;
    logout(&mut member).await?;
    logout(&mut lead).await?;
    ensure(
        accepted == CommandStatus::Accepted && reached && gap.is_empty(),
        "accept",
        format!(
            "reply:{accepted:?},feedback:{feedback},applicant-accepted:{reached},party:{gap};needed=party-invitation-target-visible-with-free-slots"
        ),
    )?;
    write_capture("s14c-exchanges.txt", &log)?;
    Ok("client-panels-show-deny-invite-accept-and-party".to_owned())
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    report("S14c.client", 240, journey(clients)).await;
}
