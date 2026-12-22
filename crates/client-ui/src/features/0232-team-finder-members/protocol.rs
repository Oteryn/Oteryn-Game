use super::*;
use oteryn_client_runtime::server_mechanic::{
    CommandStatus, ServerMechanicCommand, ServerMechanicResponse,
};
fn request(
    panel: &mut Panel,
    command_type: u32,
    payload: Vec<u8>,
) -> Option<ServerMechanicCommand> {
    if !panel.selected || panel.pending.is_some() {
        return None;
    }
    panel.pending = Some(command_type);
    panel.feedback = tr!("Waiting for the server").into();
    Some(ServerMechanicCommand {
        capability: 232,
        command_type,
        payload,
    })
}
pub fn query(panel: &mut Panel, applicants: bool, next: bool) -> Option<ServerMechanicCommand> {
    let after = if next {
        if panel.applicants != applicants {
            return None;
        }
        Some(panel.next()?)
    } else {
        None
    };
    let payload = encode_query(if applicants {
        TeamFinderQuery::Applicants { after }
    } else {
        TeamFinderQuery::Browse { after }
    })
    .ok()?;
    let command = request(panel, 444, payload)?;
    panel.applicants = applicants;
    panel.first_applicants_page = applicants && after.is_none();
    panel.later_page = next;
    panel.refresh_due &= next;
    panel.selected_row = 0;
    panel.result = None;
    Some(command)
}
/// Reads the open first page again once the server announced a change. The shown page and its
/// selection stay until the reply; the pending request blocks actions on them. A later page stays
/// as it is, see [`Panel::outdated`].
pub fn refresh(panel: &mut Panel) -> Option<ServerMechanicCommand> {
    if !panel.refresh_due || !panel.open || panel.outdated() {
        return None;
    }
    let (shown, row) = (panel.result.clone(), panel.selected_row);
    let command = query(panel, panel.applicants, false)?;
    (panel.result, panel.selected_row) = (shown, row);
    Some(command)
}
pub fn member(panel: &mut Panel, cancel: bool) -> Option<ServerMechanicCommand> {
    if panel.applicants {
        return None;
    }
    let leader = panel.handle()?;
    request(
        panel,
        445,
        encode_member_action(if cancel {
            MemberAction::Cancel { leader }
        } else {
            MemberAction::Request { leader }
        })
        .ok()?,
    )
}
pub fn leader(panel: &mut Panel, action: u8) -> Option<ServerMechanicCommand> {
    let member = panel.decision_handle()?;
    let action = match action {
        2 => LeaderAction::Invite { member },
        3 => LeaderAction::Accept { member },
        4 => LeaderAction::Deny { member },
        _ => return None,
    };
    request(panel, 446, encode_leader_action(action).ok()?)
}
/// Applies a Team Finder reply; `true` when it stored a fresh page from the server. A list read
/// that failed leaves no rows, so nobody acts on a page the server no longer vouches for.
pub fn apply_result(panel: &mut Panel, response: &ServerMechanicResponse) -> bool {
    let Some(kind) = panel.pending.take() else {
        return false;
    };
    let selected = panel.handle();
    if kind == 444 {
        panel.result = None;
    }
    panel.feedback = match response.status {
        CommandStatus::Rejected if kind == 444 => {
            if panel.applicants {
                tr!("The server refused to show team applicants")
            } else {
                tr!("The server refused to show team listings")
            }
        }
        CommandStatus::Rejected => tr!("The server refused the request"),
        CommandStatus::DuplicateOutcomeExpired => {
            "The Team Finder outcome expired. Refresh to continue."
        }
        CommandStatus::Accepted | CommandStatus::DuplicateReplay if kind == 444 => {
            match decode_result(&response.payload) {
                Err(_) => "Invalid Team Finder page. Refresh to try again.",
                Ok(result)
                    if matches!(result, TeamFinderResult::Applicants { .. })
                        != panel.applicants =>
                {
                    "The server returned the wrong Team Finder list. Refresh to try again."
                }
                Ok(result) => {
                    panel.result = Some(result);
                    panel.select_handle(selected);
                    panel.feedback = tr!("Page received").into();
                    return true;
                }
            }
        }
        CommandStatus::Accepted | CommandStatus::DuplicateReplay if response.payload.is_empty() => {
            panel.result = None;
            tr!("Decision confirmed; refresh to see current membership")
        }
        CommandStatus::Accepted | CommandStatus::DuplicateReplay => {
            "Invalid Team Finder decision reply. Refresh to see current membership."
        }
    }
    .into();
    false
}
