#[path = "guide_progress.rs"]
mod guide_progress;
use crate::combat_input::PlayCommand;
use crate::play::{Outbox, Pushed, Stepper, mailbox::lock};
use oteryn_client_runtime::tutorial_notices::{self, Notice, ServerSaveCountdown, TutorialNotice};
use oteryn_session::{AppliedDelta, ServerMessage, SessionEvent};
/// Initialize transient notices before entering the shared session loop.
pub async fn run_session<T: Stepper>(
    session: T,
    commands: tokio::sync::mpsc::UnboundedReceiver<PlayCommand>,
    outbox: Outbox,
) {
    outbox.notices_initialize(session.feature_selected(31), session.feature_selected(75));
    crate::play::session_loop::run_session(session, commands, outbox).await;
}
impl Outbox {
    pub(in crate::play) fn notices_initialize(&self, tutorial: bool, save: bool) {
        let mut mailbox = lock(&self.0);
        mailbox.notices.tutorial_selected = tutorial;
        mailbox.notices.save_selected = save;
    }
}
impl crate::play::mailbox::Mailbox {
    /// The server sends its status lines and the tutorial's hints in one notice. A status line
    /// (a refusal, an idle warning) goes the way of every other one: the bottom of the game map
    /// and the Server Log. Only a hint is a step of the tutorial.
    pub(in crate::play) fn status_notices(&mut self, events: &mut Vec<SessionEvent>) {
        // A discovered subarea has its own banner in the middle of the screen.
        events.retain(|event| {
            !matches!(event, SessionEvent::TutorialNotice(delta)
                if crate::play::feature_0057_cyclopedia_map::protocol::is_discovery(&delta.value))
        });
        for event in events {
            let SessionEvent::TutorialNotice(delta) = event else {
                continue;
            };
            let TutorialNotice::StatusText(text) = &mut delta.value else {
                continue;
            };
            // The server's walk refusal (USE-AUTOWALK-1 canonical text).
            if text == "There is no way." {
                oteryn_client_ui::target_move::no_way(&mut self.target_walk);
            }
            *event = SessionEvent::ServerMessage(AppliedDelta {
                server_sequence: delta.server_sequence,
                base_revision: delta.base_revision,
                new_revision: delta.new_revision,
                value: ServerMessage::StatusText(std::mem::take(text)),
            });
        }
    }
}
pub(in crate::play) fn tutorial_notice(pushed: &mut Pushed, delta: AppliedDelta<TutorialNotice>) {
    let id = match &delta.value {
        TutorialNotice::Hint(id) => *id,
        TutorialNotice::StatusText(_) => 0,
    };
    match tutorial_notices::tutorial(delta.value) {
        Notice::Tutorial(text) => pushed.notices.hint(id, text),
        notice => pushed.notices.apply(notice),
    }
}
pub(in crate::play) fn server_save(pushed: &mut Pushed, delta: AppliedDelta<ServerSaveCountdown>) {
    oteryn_client_ui::server_save_countdown::apply(&mut pushed.notices, delta.value);
}
