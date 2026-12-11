use super::VocationPanel;
// The server-owned Newhaven offer and its five submission buttons.
use oteryn_client_runtime::{
    raw_feature::{CommandStatus, FeatureCommand, GatedCommandResult},
    tutorial_vocation as wire,
};
pub fn request(panel: &mut VocationPanel, choice: Option<u8>) -> Option<FeatureCommand> {
    if !panel.selected || panel.pending {
        return None;
    }
    if choice
        .is_some_and(|id| !(1..=5).contains(&id) || !panel.observation.is_some_and(|o| o.offered))
    {
        return None;
    }
    panel.pending = true;
    panel.submitting = choice.is_some();
    if !panel.submitting && panel.background_poll_refused {
        panel.background_poll_retried = true;
    }
    if panel.submitting {
        panel.feedback = None;
    }
    Some(FeatureCommand {
        capability: wire::CAPABILITY_TUTORIAL_VOCATION_V1,
        kind: wire::COMMAND_TYPE_TUTORIAL_VOCATION,
        payload: choice.into_iter().collect(),
    })
}
pub fn apply_result(panel: &mut VocationPanel, result: &GatedCommandResult) {
    if !panel.pending {
        return;
    }
    panel.pending = false;
    let submitting = std::mem::take(&mut panel.submitting);
    if matches!(
        result.status,
        CommandStatus::Accepted | CommandStatus::DuplicateReplay
    ) && let Some(observation) = wire::Observation::decode(&result.payload)
    {
        panel.observation = Some(observation);
        panel.feedback = None;
        panel.background_poll_refused = false;
        panel.background_poll_retried = false;
    } else {
        panel.observation = None;
        panel.background_poll_refused = !submitting;
        panel.feedback = Some(match (submitting, result.status) {
            (true, CommandStatus::Rejected) => {
                "The server refused the vocation choice. Refreshing the offer."
            }
            (true, CommandStatus::DuplicateOutcomeExpired) => {
                "The vocation choice reply has expired. Refreshing the offer."
            }
            (true, CommandStatus::Accepted | CommandStatus::DuplicateReplay) => {
                "The server sent an invalid vocation choice reply. Refreshing the offer."
            }
            (false, CommandStatus::Rejected) => "The server refused the vocation offer request.",
            (false, CommandStatus::DuplicateOutcomeExpired) => {
                "The vocation offer reply has expired."
            }
            (false, CommandStatus::Accepted | CommandStatus::DuplicateReplay) => {
                "The server sent an invalid vocation offer reply."
            }
        });
    }
}
