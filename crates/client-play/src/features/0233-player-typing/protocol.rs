use crate::play::{Outbox, mailbox::lock};
pub use oteryn_client_runtime::player_typing::{PlayerTypingCommand, PlayerTypingResponse};
impl Outbox {
    pub(in crate::play) fn player_typing_initialize(&self, selected: bool) {
        lock(&self.0).player_typing.initialize(selected);
    }
    pub(in crate::play) fn player_typing_result(
        &self,
        command: PlayerTypingCommand,
        response: PlayerTypingResponse,
    ) {
        let mut mailbox = lock(&self.0);
        oteryn_client_ui::player_typing::apply_result(&mut mailbox.player_typing, command, response);
        #[cfg(bevy_shell)]
        if command.origin == oteryn_client_runtime::player_typing::PlayerTypingOrigin::Composer
            && matches!(
                response.status,
                oteryn_session::CommandStatus::Rejected
                    | oteryn_session::CommandStatus::DuplicateOutcomeExpired
            )
            && let Some(feedback) = mailbox.player_typing.composer_feedback
        {
            mailbox.window_notice(
                crate::play::feature_local_text_messages::view::NoticeKind::System,
                feedback.into(),
            );
        }
    }
}

#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
pub fn bevy_typing_fixture(outbox: &Outbox) {
    outbox.player_typing_initialize(true);
}

#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
pub fn bevy_typing_result(
    outbox: &Outbox,
    command: PlayerTypingCommand,
    status: oteryn_session::CommandStatus,
) {
    outbox.player_typing_result(command, PlayerTypingResponse { status });
}
