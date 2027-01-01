use crate::play::feature_0152_item_forge::protocol::world_open::{self, UseOutcome};
use crate::play::feature_local_spell_action_bar::view::drink;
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
        let command = &drink(&lock(&self.0), command.clone());
        if !matches!(
            command.action,
            oteryn_client_runtime::world_interaction::Action::Look
        ) {
            self.target_walk_replaced();
        }
        if let UseOutcome::Handled = world_open::try_open(self, session, command).await? {
            return Ok(());
        }
        // Selections stay native (map tiles); only creature checks and the position target
        // are taken to the wire frame, inside the runtime send.
        let raw_wire = {
            let mailbox = lock(&self.0);
            if mailbox.logout_pending() {
                return Err(oteryn_session::SessionError::LogoutInterrupted { sent: false });
            }
            mailbox.wire_frame() == crate::play::wire_frame::WireFrame::Raw
        };
        let result = session.world_context_response(command, raw_wire).await;
        if let Err(error @ oteryn_session::SessionError::LogoutInterrupted { .. }) = result {
            return Err(error);
        }
        let mut mailbox = lock(&self.0);
        mailbox.world_context.pending = false;
        // The ordinary use owns the result; refresh advisory multiaction data afterwards.
        mailbox.bar_actions.item_cooldowns.clear();
        match result {
            Ok(Response::FishingRefusal(reason)) => {
                mailbox.world_context.set_feedback(
                    oteryn_client_ui::localization::tr(reason.reference_message()).into(),
                    std::time::Instant::now(),
                );
                Ok(())
            }
            Ok(Response::Feedback(text)) => {
                #[cfg(bevy_shell)]
                crate::play::feature_local_text_messages::view::record_answer(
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
                use crate::play::feature_0023_presentation::state::ui_sound::{UiSound, hear};
                hear(&mut mailbox, UiSound::Potion);
                oteryn_client_ui::potion_utterance::apply_utterance(
                    &mut mailbox.world_context,
                    utterance,
                    std::time::Instant::now(),
                );
                #[cfg(bevy_shell)]
                if mailbox.wire.own_native().is_some() {
                    // Leave the line for map speech and hide it from ordinary use feedback.
                    mailbox.world_context.feedback_at = None;
                } else {
                    publish_use_feedback(&mut mailbox);
                }
                Ok(())
            }
            Ok(Response::MultiOfflineTraining) => {
                #[cfg(any(bevy_shell, test, feature = "test-support"))]
                if !mailbox.world_input_blocked() {
                    mailbox.multi_training_offered = true;
                }
                Ok(())
            }
            Ok(Response::RewardGranted(_)) => {
                mailbox
                    .world_context
                    .set_feedback(tr!("You found a reward.").into(), std::time::Instant::now());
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
        }
    }
}

#[cfg(bevy_shell)]
impl crate::play::PlayLink {
    pub fn take_potion_utterance(&self) -> Option<(oteryn_session::ActorPosition, String)> {
        let mut mailbox = lock(&self.mailbox);
        if mailbox.world_context.feedback_at.is_some() {
            return None;
        }
        let text = mailbox.world_context.feedback.take()?;
        if mailbox.world_input_blocked() {
            return None;
        }
        let position = mailbox.wire.own_native()?;
        Some((position, text))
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

#[cfg(any(test, feature = "test-support"))]
mod audit_recovery_tests {
    #[tokio::test]
    async fn coin_converter_recovery_keeps_each_committed_variant_and_authoritative_charges()
    -> Result<(), Box<dyn std::error::Error>> {
        // audit row L05-013
        use crate::combat_input::{CombatCommand, CombatReport};
        use crate::play::{Stepper, play_channel};
        use oteryn_client_runtime::world_interaction::{Action, Command, Response, Target};
        use oteryn_session::{ItemEntry, LogoutResult, SessionError, SessionEvent, StepDirection, StepOutcome};
        use std::{num::{NonZeroU32, NonZeroU64}, time::Duration};
        struct Peer(&'static str);
        impl Stepper for Peer {
            async fn world_context_response(&mut self, _: &Command, _: bool) -> Result<Response, SessionError> { Ok(Response::Feedback(format!("Use: {} completed", self.0))) }
            async fn step(&mut self, _: StepDirection) -> Result<StepOutcome, SessionError> { Err(SessionError::SessionUnusable) }
            async fn serve(&mut self, _: Duration) -> Result<(), SessionError> { Ok(()) }
            fn drain(&mut self) -> Vec<SessionEvent> { vec![] }
            async fn combat(&mut self, _: CombatCommand) -> Result<CombatReport, SessionError> { Err(SessionError::SessionUnusable) }
            async fn logout(&mut self) -> Result<Option<LogoutResult>, SessionError> { Ok(None) }
        }
        for (index, variant) in ["charged-small", "charged-large", "timed-small", "timed-large"].into_iter().enumerate() {
            let (link, _, outbox) = play_channel();
            outbox.world_context_initialize(true, false);
            let handle = NonZeroU64::new(u64::try_from(index + 1)?) .ok_or("handle")?;
            let mut peer = Peer(variant);
            outbox.world_context_run(&mut peer, &Command { target: Target::Item(handle), action: Action::Use, selection: None }).await?;
            let remaining = ItemEntry { handle, item_definition_ref: NonZeroU32::new(100 + u32::try_from(index)?).ok_or("definition")?, appearance_id: 1, count: NonZeroU32::new(9).ok_or("charge")?, sub_type: u32::try_from(index)? };
            outbox.inventory_initialize(Some(oteryn_session::CharacterInventory { entries: vec![remaining], ..Default::default() }), true);
            let panel = link.inventory_panel();
            assert_eq!(panel.inventory.ok_or("snapshot")?.entries, vec![remaining]);
            assert!(link.world_context_feedback().as_deref().is_some_and(|text| text.contains(variant)));
        }
        Ok(())
    }
}

#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
impl Outbox {
    pub fn bevy_world_look_selected(&self) {
        self.world_context_initialize(true, false);
    }

    /// The session admits using an item with a target.
    pub fn bevy_use_with_selected(&self) {
        self.targeting_initialize(true);
    }
}

#[cfg(any(test, feature = "test-support"))]
#[path = "tests/shrine_handoff_tests.rs"]
mod shrine_handoff_tests;

#[cfg(any(test, feature = "test-support"))]
#[path = "../0148-wheel-allocation/tests/client_gap_receipts.rs"]
pub mod use_receipts;

#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
impl Outbox {
    pub async fn bevy_potion_receipt(
        &self,
        position: oteryn_session::ActorPosition,
    ) -> Result<(), oteryn_session::SessionError> {
        use oteryn_client_runtime::world_interaction::{
            Action, Target, world_object::PotionUtterance,
        };

        lock(&self.0).wire.observe_wire(position);
        self.bevy_world_context_answer(
            &Command {
                action: Action::Use,
                target: Target::Item(std::num::NonZeroU64::MIN),
                selection: None,
            },
            Response::PotionUtterance(PotionUtterance::Restore),
        )
        .await
    }

    /// Runs the sent command against a server that gives this answer.
    pub async fn bevy_world_context_answer(
        &self,
        command: &Command,
        answer: Response,
    ) -> Result<(), oteryn_session::SessionError> {
        use crate::combat_input::{CombatCommand, CombatReport};
        use oteryn_session::{
            LogoutResult, SessionError, SessionEvent, StepDirection, StepOutcome,
        };

        struct AnswerPeer(Option<Response>);

        impl Stepper for AnswerPeer {
            async fn world_context_response(
                &mut self,
                _: &Command,
                _: bool,
            ) -> Result<Response, SessionError> {
                self.0.take().ok_or(SessionError::SessionUnusable)
            }

            async fn step(&mut self, _: StepDirection) -> Result<StepOutcome, SessionError> {
                Err(SessionError::SessionUnusable)
            }

            async fn serve(&mut self, _: std::time::Duration) -> Result<(), SessionError> {
                Ok(())
            }

            fn drain(&mut self) -> Vec<SessionEvent> {
                vec![]
            }

            async fn combat(&mut self, _: CombatCommand) -> Result<CombatReport, SessionError> {
                Err(SessionError::SessionUnusable)
            }

            async fn logout(&mut self) -> Result<Option<LogoutResult>, SessionError> {
                Ok(None)
            }
        }

        self.world_context_run(&mut AnswerPeer(Some(answer)), command)
            .await
    }
}

#[cfg(any(test, feature = "test-support"))]
#[path = "tests/fishing_refusals.rs"]
mod fishing_refusals;

#[cfg(any(test, feature = "test-support"))]
#[path = "tests/world_use_outcomes.rs"]
mod world_use_outcomes;
