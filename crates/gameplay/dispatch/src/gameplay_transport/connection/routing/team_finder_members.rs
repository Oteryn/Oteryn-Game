//! Bounded Team Finder member commands on the admitted command stream.
use super::super::super as transport;
use super::super::{AdmittedSession, FreshAdmissionAuthority};
use super::Dispatch;
use oteryn_protocol_oteryn::team_finder_members::{
    COMMAND_TYPE_TEAM_FINDER_MEMBER_ACTION, COMMAND_TYPE_TEAM_FINDER_QUERY, MemberAction,
    TeamFinderQuery, decode_member_action, decode_query,
};
use oteryn_protocol_oteryn::{ClientCommandView, CommandStatus};

pub(in super::super) async fn route<A: FreshAdmissionAuthority>(
    authority: &A,
    admitted: &AdmittedSession,
    command: ClientCommandView<'_>,
    view: &mut transport::team_finder_members::SessionTeamFinderView,
) -> Option<Dispatch> {
    // The owner limits a lapsed applicant's browse to their pending request.
    let cleanup = match command.command_type {
        COMMAND_TYPE_TEAM_FINDER_QUERY => {
            matches!(decode_query(command.payload), Ok(TeamFinderQuery::Browse { .. }))
        }
        COMMAND_TYPE_TEAM_FINDER_MEMBER_ACTION => {
            matches!(decode_member_action(command.payload), Ok(MemberAction::Cancel { .. }))
        }
        _ => false,
    };
    if !authority
        .team_finder_is_premium(admitted.game_session_id)
        .await
        && !cleanup
    {
        return Some(Dispatch::Reply(CommandStatus::Rejected, Vec::new()));
    }
    let (accepted, payload) = authority
        .team_finder_members_command(
            *admitted,
            command.command_id,
            command.command_type,
            command.payload,
            view,
        )
        .await?;
    Some(Dispatch::Reply(
        if accepted {
            CommandStatus::Accepted
        } else {
            CommandStatus::Rejected
        },
        payload,
    ))
}
