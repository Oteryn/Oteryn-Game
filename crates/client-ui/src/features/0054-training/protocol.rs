use super::Panel;
use oteryn_client_runtime::raw_feature::{
    CommandStatus, FeatureCommand, GatedCommandResult, loop_training as wire, training_result,
};
pub fn request(panel: &mut Panel, kind: u32) -> bool {
    panel.begin(kind)
}

/// Applies the matching command result and reports an authoritative offline logout.
pub fn apply(panel: &mut Panel, command: &FeatureCommand, result: &GatedCommandResult) -> bool {
    if !panel.pending || panel.pending_kind != command.kind {
        return false;
    }
    panel.pending = false;
    if !matches!(
        result.status,
        CommandStatus::Accepted | CommandStatus::DuplicateReplay
    ) {
        panel.feedback = if result.status == CommandStatus::Rejected
            && command.kind != wire::COMMAND_TYPE_OFFLINE_TRAINING_SKILLS
            && training_result(&result.payload) == Some(wire::TrainingResult::REFUSED)
        {
            tr!("The server refused the training request")
        } else {
            tr!("The server refused the request")
        }
        .into();
        return false;
    }
    if command.kind == wire::COMMAND_TYPE_OFFLINE_TRAINING_SKILLS {
        panel.skills = wire::OfflineTrainingSkills::decode(&result.payload).ok();
        if panel.skills.is_none() {
            panel.feedback = tr!("Invalid training reply").into();
        }
        return false;
    }
    let Some(reply) = training_result(&result.payload) else {
        panel.feedback = tr!("Invalid training reply").into();
        return false;
    };
    if command.kind == wire::COMMAND_TYPE_OFFLINE_TRAINING_CHOOSE
        && !matches!(reply.disposition, 3 | 4)
    {
        panel.feedback = tr!("Invalid training reply").into();
        return false;
    }
    let confirmed = matches!(
        command.kind,
        wire::COMMAND_TYPE_OFFLINE_TRAINING | wire::COMMAND_TYPE_OFFLINE_TRAINING_CHOOSE
    ) && reply.disposition == 3;
    if confirmed {
        panel.offline_confirmed = true;
    }
    panel.feedback = match reply.disposition {
        1 => tr!("Exercise training is running"),
        2 => tr!("Exercise training stopped or settled"),
        3 => tr!("Offline training selected; the server is logging you out"),
        _ => tr!("The server refused the training request"),
    }
    .into();
    if reply.disposition != 4 {
        panel.charges = Some(reply.charges);
        panel.pool_seconds = Some(reply.pool_seconds);
        panel.summary = lfmt!(
            "Remaining charges: {}\r\nOffline pool: {} seconds",
            reply.charges,
            reply.pool_seconds
        );
    }
    confirmed
}
