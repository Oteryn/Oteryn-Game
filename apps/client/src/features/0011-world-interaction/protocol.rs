use crate::play::feature_0152_item_forge::protocol::world_open::{self, UseOutcome};
use crate::play::{Outbox, Stepper, mailbox::lock};
use oteryn_client_runtime::world_interaction::{Command, Response};
impl Outbox {
    pub(in crate::play) fn targeting_initialize(&self, enabled: bool) {
        lock(&self.0).world_context.use_with = enabled;
    }

    pub(in crate::play) fn world_context_initialize(&self, look: bool, bed: bool) {
        let mut mailbox = lock(&self.0);
        mailbox.world_context.look = look;
        mailbox.world_context.bed = bed;
    }
    pub(in crate::play) async fn world_context_run(
        &self,
        session: &mut impl Stepper,
        command: &Command,
    ) -> Result<(), oteryn_session::SessionError> {
        lock(&self.0).use_with_pending = matches!(
            command.action,
            oteryn_client_runtime::world_interaction::Action::UseOn(_)
        );
        if !matches!(
            command.action,
            oteryn_client_runtime::world_interaction::Action::Look
        ) {
            self.target_walk_replaced();
        }
        let forge_feedback = match world_open::try_open(self, session, command).await? {
            UseOutcome::Ordinary => None,
            UseOutcome::NotAForge(message) => Some(message),
            UseOutcome::Handled => return Ok(()),
        };
        // Selections stay native (map tiles); only creature checks and the position target
        // are taken to the wire frame, inside the runtime send.
        let raw_wire = lock(&self.0).wire_frame() == crate::play::wire_frame::WireFrame::Raw;
        let result = session.world_context_response(command, raw_wire).await;
        let mut mailbox = lock(&self.0);
        mailbox.world_context.pending = false;
        mailbox.use_with_pending = false;
        // The ordinary use owns the result; refresh advisory multiaction data afterwards.
        mailbox.bar_actions.item_cooldowns.clear();
        let result = match result {
            Ok(Response::Feedback(text)) => {
                #[cfg(bevy_shell)]
                crate::play::feature_local_text_messages::view::record_look(
                    &mut mailbox,
                    command.action,
                    &text,
                );
                mailbox
                    .world_context
                    .set_feedback(text, std::time::Instant::now());
                Ok(())
            }
            Ok(Response::PotionUtterance(utterance)) => {
                oteryn_client_ui::potion_utterance::apply_utterance(
                    &mut mailbox.world_context,
                    utterance,
                    std::time::Instant::now(),
                );
                #[cfg(bevy_shell)]
                publish_use_feedback(&mut mailbox);
                Ok(())
            }
            Ok(Response::RewardGranted(_)) => {
                mailbox
                    .world_context
                    .set_feedback("You found a reward.".into(), std::time::Instant::now());
                #[cfg(bevy_shell)]
                publish_use_feedback(&mut mailbox);
                Ok(())
            }
            Ok(Response::Imbuement(response)) => {
                if mailbox.imbue.selected
                    && !mailbox.imbue_shutdown
                    && !mailbox.world_input_blocked()
                {
                    let panel = &mut mailbox.imbue;
                    let pending = panel.pending;
                    panel.item = None;
                    panel.refresh_required = false;
                    panel.open = true;
                    oteryn_client_ui::imbue::apply_result(panel, &response);
                    // A separately queued item command still owns its pending flag.
                    panel.pending = pending;
                    mailbox.world_context.feedback = None;
                    mailbox.world_context.feedback_at = None;
                }
                Ok(())
            }
            Err(error) => {
                mailbox
                    .world_context
                    .set_feedback(tr!("Session unavailable").into(), std::time::Instant::now());
                Err(error)
            }
        };
        if let Some(message) = forge_feedback {
            let now = std::time::Instant::now();
            let text = mailbox.world_context.feedback(now).map_or_else(
                || message.into(),
                |feedback| format!("{message} {feedback}"),
            );
            mailbox.world_context.set_feedback(text, now);
        }
        result
    }
}

#[cfg(bevy_shell)]
fn publish_use_feedback(mailbox: &mut crate::play::mailbox::Mailbox) {
    use crate::play::feature_local_text_messages::view::NoticeKind;
    mailbox.world_context.feedback_at = None;
    if let Some(text) = mailbox.world_context.feedback.take() {
        mailbox.window_notice(NoticeKind::System, text);
    }
}

macro_rules! session_trait {
    ($($methods:tt)*) => {
        super::feature_0037_depot::protocol::session_trait! {
            $($methods)*
            fn targeting_source_current(&self, source: oteryn_session::ItemHandle) -> bool {
                self.inventory().is_some_and(|inventory| {
                    inventory.main_backpack.iter().chain(&inventory.entries)
                        .any(|item| item.handle == source)
                })
            }
            fn world_context(
                &mut self,
                _command: &oteryn_client_runtime::world_interaction::Command,
                _raw_wire: bool,
            ) -> impl std::future::Future<
                Output = Result<String, oteryn_session::SessionError>,
            > + Send {
                async {
                    Err(oteryn_session::SessionError::CapabilityNotSelected { capability: 28 })
                }
            }
            fn world_context_response(
                &mut self,
                command: &oteryn_client_runtime::world_interaction::Command,
                raw_wire: bool,
            ) -> impl std::future::Future<
                Output = Result<oteryn_client_runtime::world_interaction::Response, oteryn_session::SessionError>,
            > + Send {
                let result = self.world_context(command, raw_wire);
                async { result.await.map(oteryn_client_runtime::world_interaction::Response::Feedback) }
            }
        }
    };
}
pub(in crate::play) use session_trait;

macro_rules! dispatch {
    ($command:expr, $session:ident, $outbox:ident, $held:ident, $publish:ident; $($arms:tt)*) => {
        super::feature_0051_staff::protocol::dispatch! {
            $command, $session, $outbox, $held, $publish;
            Ok(crate::combat_input::PlayCommand::WorldContext(command)) => {
                match $outbox.world_context_run(&mut $session, &command).await {
                    Ok(()) => {
                        $publish(&mut $session, &$outbox, &mut $held);
                        continue;
                    }
                    Err(error) => error,
                }
            }
            $($arms)*
        }
    };
}
pub(in crate::play) use dispatch;

#[cfg(all(test, bevy_shell))]
impl Outbox {
    pub(crate) fn bevy_world_look_selected(&self) {
        self.world_context_initialize(true, false);
    }
}

#[cfg(test)]
#[path = "tests/shrine_handoff_tests.rs"]
mod shrine_handoff_tests;

#[cfg(test)]
#[path = "../0148-wheel-allocation/tests/client_gap_receipts.rs"]
pub(crate) mod use_receipts;
