use crate::combat_input::PlayCommand;
use crate::play::mailbox::{
    Mailbox,
    logout::{
        ExchangeCommand, ExchangeId, ExchangeKind, ExchangeOutcome, ExchangeProjection,
        ExchangeReduction, ExchangeReply, ExchangeRequest, ExchangeSlot, Release,
    },
};
use crate::play::{Outbox, mailbox::lock};
use oteryn_client_runtime::account_achievements::AchievementCompletion;
#[cfg(test)]
use oteryn_client_runtime::account_achievements::Response;
use oteryn_client_ui::account_achievements::{
    AchievementsPanel, Intent, apply_result, catalog_next_request, request,
};
use tokio::sync::mpsc::UnboundedSender;

#[derive(Debug)]
pub(super) enum AccountRead {
    Intent(Intent),
    Collect,
    Queued {
        page: u32,
        completion: Option<AchievementCompletion>,
    },
}

impl AccountRead {
    fn page(&self, panel: &AchievementsPanel) -> Option<u32> {
        if !panel.selected || panel.pending.is_some() {
            return None;
        }
        match self {
            Self::Intent(Intent::Refresh) => Some(0),
            Self::Intent(Intent::Completion(mode))
                if panel.completion.is_some()
                    && (panel.completion != Some(*mode) || panel.page.is_none()) =>
            {
                Some(0)
            }
            Self::Intent(Intent::Previous) => panel.page.as_ref()?.page.checked_sub(1),
            Self::Intent(Intent::Next) if panel.has_next() => {
                panel.page.as_ref()?.page.checked_add(1)
            }
            Self::Collect
                if panel.open
                    && panel.catalog.enabled
                    && panel.catalog.collecting
                    && panel.error.is_none()
                    && panel.has_next() =>
            {
                panel.page.as_ref()?.page.checked_add(1)
            }
            Self::Queued { page, .. } => Some(*page),
            _ => None,
        }
    }
}

#[derive(Debug)]
struct AccountExchange {
    read: AccountRead,
    page: u32,
    completion: Option<AchievementCompletion>,
}

pub(super) fn submit(
    mailbox: &mut Mailbox,
    commands: &UnboundedSender<PlayCommand>,
    read: AccountRead,
) {
    let panel = &mut mailbox.achievements;
    if !panel.selected {
        if matches!(read, AccountRead::Intent(_)) {
            panel.error = Some(tr!("Session ended"));
        }
        return;
    }
    if let Some(exchange) = AccountExchange::prepare(read, panel) {
        mailbox.register_exchange(commands, exchange);
    }
}

impl AccountExchange {
    fn prepare(
        read: AccountRead,
        panel: &AchievementsPanel,
    ) -> Option<ExchangeRequest<ExchangeCommand>> {
        let page = read.page(panel)?;
        let completion = match read {
            AccountRead::Intent(Intent::Completion(mode)) => Some(mode),
            AccountRead::Queued { completion, .. } => completion,
            _ => panel.completion,
        };
        Some(
            Self {
                read,
                page,
                completion,
            }
            .exchange(),
        )
    }

    fn exchange(self) -> ExchangeRequest<ExchangeCommand> {
        let kind = match self.read {
            AccountRead::Intent(_) | AccountRead::Queued { .. } => ExchangeKind::Read,
            AccountRead::Collect => ExchangeKind::ReadContinuation,
        };
        ExchangeRequest {
            kind,
            command: ExchangeCommand::AccountAchievements {
                page: self.page,
                completion: self.completion,
            },
            stamp: None,
            recovery: None,
            projection: Box::new(self),
        }
    }
}

impl ExchangeProjection for AccountExchange {
    fn slot(&self) -> Option<ExchangeSlot> {
        Some(ExchangeSlot::AccountAchievements)
    }

    fn reserve(&mut self, mailbox: &mut Mailbox, _: ExchangeId) -> bool {
        let panel = &mut mailbox.achievements;
        if self.read.page(panel) != Some(self.page) {
            return false;
        }
        (match self.read {
            AccountRead::Intent(intent) => request(panel, intent),
            AccountRead::Collect => catalog_next_request(panel),
            AccountRead::Queued { page, completion } => {
                if completion != panel.completion {
                    return false;
                }
                panel.pending = Some(page);
                panel.error = None;
                Some(page)
            }
        }) == Some(self.page)
            && panel.completion == self.completion
    }

    fn current(&self, mailbox: &Mailbox, _: ExchangeId) -> bool {
        let panel = &mailbox.achievements;
        panel.pending == Some(self.page) && panel.completion == self.completion
    }

    fn revoke_action(&mut self, _: &mut Mailbox, _: ExchangeId) {}

    fn reduce(
        &mut self,
        mailbox: &mut Mailbox,
        reply: ExchangeReply,
        current: bool,
    ) -> ExchangeReduction {
        if current && let ExchangeReply::AccountAchievements { response, .. } = reply {
            let panel = &mut mailbox.achievements;
            apply_result(panel, &response);
            if let Some(child) = AccountExchange::prepare(AccountRead::Collect, panel) {
                return ExchangeReduction::Continue(child);
            }
        }
        ExchangeReduction::Applied
    }

    fn resolved(
        &mut self,
        mailbox: &mut Mailbox,
        id: ExchangeId,
        outcome: ExchangeOutcome,
        _: bool,
    ) {
        if let ExchangeOutcome::Released(reason) = outcome
            && self.current(mailbox, id)
        {
            let panel = &mut mailbox.achievements;
            panel.pending = None;
            panel.catalog.collecting = false;
            panel.error = match reason {
                Release::QueueClosed => Some(tr!("Session ended")),
                Release::Unavailable => Some(tr!("Feature unavailable in this session")),
                _ => panel.error,
            };
        }
    }
}

impl Outbox {
    #[cfg(test)]
    pub(in crate::play) fn achievements_initialize(&self) {
        self.achievements_initialize_with_completion(false);
    }

    pub(in crate::play) fn achievements_initialize_with_completion(&self, selected: bool) {
        let mut mailbox = lock(&self.0);
        mailbox.achievements.selected = true;
        mailbox.achievements.completion = selected.then_some(AchievementCompletion::Completed);
    }
    pub(in crate::play) fn register_queued_achievement(
        &self,
        page: u32,
        completion: Option<AchievementCompletion>,
    ) {
        self.register_worker_exchange(
            AccountExchange {
                read: AccountRead::Queued { page, completion },
                page,
                completion,
            }
            .exchange(),
        );
    }

    #[cfg(all(test, bevy_shell))]
    pub(in crate::play) fn achievements_result(&self, response: &Response) {
        let Response::Page(page) = response else {
            return;
        };
        let result = self
            .take_test_account_read(page.page)
            .and_then(|attempt| self.finish_test_account_read(attempt, response));
        assert!(result.is_ok(), "{result:?}");
    }
}

// Retain the Stepper compatibility methods while queued commands register a read.
macro_rules! session_trait {
    ($($methods:tt)*) => {
        /// The session calls the task needs; implemented by `Session`.
        pub trait Stepper: Send {
            $($methods)*

            fn account_achievements(
                &mut self,
                _page: u32,
            ) -> impl std::future::Future<
                Output = Result<oteryn_client_runtime::account_achievements::Response, oteryn_session::SessionError>,
            > + Send {
                async { Err(oteryn_session::SessionError::SessionUnusable) }
            }

            fn account_achievements_filtered(
                &mut self,
                _page: u32,
                _completion: oteryn_client_runtime::account_achievements::AchievementCompletion,
            ) -> impl std::future::Future<
                Output = Result<oteryn_client_runtime::account_achievements::Response, oteryn_session::SessionError>,
            > + Send {
                async {
                    Err(oteryn_session::SessionError::CapabilityNotSelected {
                        capability: oteryn_client_runtime::account_achievements::CAPABILITY_ACHIEVEMENT_COMPLETION_FILTER_V1,
                    })
                }
            }
        }
    };
}
pub(in crate::play) use session_trait;

// Route old command producers through the same registry as the panel.
macro_rules! dispatch {
    ($command:expr, $session:ident, $outbox:ident, $held:ident, $publish:ident; $($arms:tt)*) => {
        match $command {
            Ok(crate::combat_input::PlayCommand::AccountAchievements(page)) => {
                $outbox.register_queued_achievement(page, None);
                continue;
            }
            Ok(crate::combat_input::PlayCommand::AccountAchievementsFiltered(page, mode)) => {
                $outbox.register_queued_achievement(page, Some(mode));
                continue;
            }
            $($arms)*
        }
    };
}
pub(in crate::play) use dispatch;

#[cfg(test)]
pub(crate) mod test_support {
    use super::*;
    use crate::play::mailbox::logout::WireExchange;
    use crate::play::{Stepper, feature_0011_world_interaction::protocol::use_receipts};
    use oteryn_client_runtime::raw_feature::{FeatureCommand, GatedCommandResult};
    use oteryn_session::{
        CommandStatus, ExchangeProgress, LogoutGate, Session, SessionError, read_frame,
        test_support::wire, write_frame,
    };
    use std::time::Duration;
    use tokio::io::DuplexStream;

    pub(crate) type Error = Box<dyn std::error::Error + Send + Sync>;

    async fn admit(
        gate: LogoutGate,
        capabilities: &[u32],
    ) -> Result<(Session<DuplexStream>, DuplexStream), Error> {
        let (client, mut peer) = tokio::io::duplex(64 * 1024);
        let (session, admitted) = tokio::join!(
            use_receipts::admit(client, capabilities),
            use_receipts::admit_peer(&mut peer, capabilities),
        );
        admitted?;
        let mut session = session?;
        session.set_logout_gate(gate);
        Ok((session, peer))
    }

    pub(crate) async fn account_exchange(
        gate: LogoutGate,
        page: u32,
        completion: Option<AchievementCompletion>,
        progress: &ExchangeProgress,
        response: &Response,
    ) -> Result<(u64, Response), Error> {
        let mut caps = vec![4, 6, 21];
        if completion.is_some() {
            caps.push(wire::account_achievements::CAPABILITY_ACHIEVEMENT_COMPLETION_FILTER_V1);
        }
        let (mut session, mut peer) = admit(gate, &caps).await?;
        let (status, payload) = match response {
            Response::Page(page) => (
                CommandStatus::Accepted,
                wire::account_achievements::encode_account_achievements_result(page)
                    .map_err(|_| "encode account page")?,
            ),
            Response::Refused => (CommandStatus::Rejected, Vec::new()),
            _ => return Err("unsupported account fixture response".into()),
        };
        let (received, command) = tokio::join!(
            session.account_achievements_exchange(page, completion, progress),
            async {
                let frame =
                    tokio::time::timeout(Duration::from_secs(5), read_frame(&mut peer)).await??;
                let command = wire::decode_wire_envelope(&frame)?.client_command(1)?;
                if let Some(completion) = completion {
                    assert_eq!(command.command_type, 6387);
                    assert_eq!(
                        command.payload,
                        wire::account_achievements::encode_account_achievements_filter(
                            page, completion
                        )
                    );
                } else {
                    assert_eq!(command.command_type, 10);
                    assert_eq!(
                        command.payload,
                        wire::account_achievements::encode_account_achievements_query(
                            wire::account_achievements::AccountAchievementsQuery { page }
                        )
                    );
                }
                let frame =
                    wire::encode_command_result(1, 41, command.command_id, status, &payload)?;
                write_frame(&mut peer, &frame).await?;
                Ok::<_, Error>(())
            }
        );
        command?;
        Ok(received?)
    }

    pub(crate) async fn character_exchange(
        gate: LogoutGate,
        command: &FeatureCommand,
        progress: &ExchangeProgress,
        reply: impl std::future::Future<Output = Result<GatedCommandResult, SessionError>> + Send,
    ) -> Result<GatedCommandResult, SessionError> {
        let caps = if command.capability == 738 {
            &[4, 6, 21, 199, 738][..]
        } else {
            &[4, 6, 21, 199][..]
        };
        let (mut session, mut peer) = admit(gate, caps)
            .await
            .map_err(|_| SessionError::SessionUnusable)?;
        // The transport supplies first-write progress. Keep the synthetic Stepper's
        // reply so its replay cases reach the reducer with their original status and payload.
        let command_id = tokio::select! {
            result = session.feature_exchange(command, None, progress) => return result,
            frame = tokio::time::timeout(Duration::from_secs(5), read_frame(&mut peer)) => {
                let frame = frame
                    .map_err(|_| SessionError::SessionUnusable)?
                    .map_err(|_| SessionError::SessionUnusable)?;
                let sent = wire::decode_wire_envelope(&frame)?.client_command(1)?;
                assert_eq!(sent.command_type, command.kind);
                assert_eq!(sent.payload, command.payload);
                assert_eq!(progress.command_id(), Some(sent.command_id));
                sent.command_id
            }
        };
        let mut reply = reply.await?;
        reply.command_id = command_id;
        Ok(reply)
    }

    pub(crate) struct TestAccountRead(WireExchange<ExchangeCommand>);

    impl Outbox {
        pub(crate) fn test_account_read_pending(&self) -> bool {
            self.owns_exchange_slot(ExchangeSlot::AccountAchievements)
        }

        pub(crate) fn take_test_account_read(&self, page: u32) -> Result<TestAccountRead, Error> {
            let attempt = self
                .next_registered_exchange()
                .ok_or("registered account query")?;
            assert!(
                matches!(attempt.command, ExchangeCommand::AccountAchievements { page: actual, completion: None } if actual == page)
            );
            Ok(TestAccountRead(attempt))
        }

        pub(crate) fn finish_test_account_read(
            &self,
            TestAccountRead(attempt): TestAccountRead,
            response: &Response,
        ) -> Result<(), Error> {
            let ExchangeCommand::AccountAchievements { page, completion } = attempt.command else {
                return Err("account command required".into());
            };
            let gate = lock(&self.0).logout_gate();
            let (command_id, response) = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(account_exchange(
                    gate,
                    page,
                    completion,
                    &attempt.progress,
                    response,
                ))?;
            self.hold_registered_reply(
                attempt.id,
                Ok(ExchangeReply::AccountAchievements {
                    command_id,
                    response,
                }),
            )?;
            self.publish_exchange_reply(attempt.id);
            Ok(())
        }
    }
}
