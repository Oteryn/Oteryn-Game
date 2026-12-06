use super::Panel;
use oteryn_client_runtime::{
    player_report as wire,
    raw_feature::{CommandStatus, FeatureCommand, GatedCommandResult},
};
pub fn request(panel: &mut Panel, kind: u32) -> bool {
    panel.begin(kind)
}

pub fn apply_result(panel: &mut Panel, command: &FeatureCommand, result: &GatedCommandResult) {
    if !panel.pending || panel.pending_kind != command.kind {
        return;
    }
    panel.pending = false;
    if command.kind == wire::COMMAND_TYPE_RULE_VIOLATION_CONVERSATION
        && result.status == CommandStatus::Rejected
        && result.payload == wire::CONVERSATION_UNAVAILABLE.as_bytes()
    {
        panel.feedback = wire::CONVERSATION_UNAVAILABLE.into();
        return;
    }
    if !matches!(
        result.status,
        CommandStatus::Accepted | CommandStatus::DuplicateReplay
    ) {
        panel.feedback = tr!("The server refused the report").into();
        return;
    }
    if command.kind == wire::COMMAND_TYPE_RULE_VIOLATION_CONVERSATION {
        panel.feedback = tr!("Invalid report reply").into();
        return;
    }
    let Ok(reply) = wire::decode_player_report_reply(&result.payload) else {
        panel.feedback = tr!("Invalid report reply").into();
        return;
    };
    panel.feedback = match reply.code {
        wire::PlayerReportCode::Accepted => {
            panel.summary = lfmt!("Report #{} queued", reply.report);
            tr!("Report accepted").into()
        }
        wire::PlayerReportCode::Invalid => {
            tr!("The server refused the report: invalid fields").into()
        }
        wire::PlayerReportCode::SelfReport => {
            tr!("The server refused a report about yourself").into()
        }
        wire::PlayerReportCode::AlreadyPending => {
            tr!("A report about this player is already pending").into()
        }
        wire::PlayerReportCode::RateLimited => {
            lfmt!("Wait {} seconds before reporting again", reply.wait_seconds)
        }
    };
}
