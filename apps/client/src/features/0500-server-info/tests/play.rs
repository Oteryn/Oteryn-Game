use crate::play::{mailbox::lock, play_channel};
use oteryn_session::{CommandStatus, GatedCommandResult, server_info::Query};

#[test]
fn server_info_refused_quest_title_refresh_budget_resets_with_activity_scope() {
    let (_link, _commands, outbox) = play_channel();
    lock(&outbox.0).quest.state.revision = Some(1);
    let observation = || outbox.server_info_quest_observation_command();
    assert!(observation().is_none(), "server info must be negotiated");
    outbox.server_info_initialize(true);

    for command_id in [1, 2] {
        assert!(observation().is_some());
        outbox.server_info_result(
            &Query::Quests,
            &GatedCommandResult {
                command_id,
                server_sequence: command_id,
                status: CommandStatus::Rejected,
                payload: Vec::new(),
            },
        );
    }
    assert!(observation().is_none(), "the automatic retry was exhausted");
    lock(&outbox.0).cancel_activity_requests();
    assert!(
        observation().is_some(),
        "the new activity scope can reuse the same quest revision"
    );
}
