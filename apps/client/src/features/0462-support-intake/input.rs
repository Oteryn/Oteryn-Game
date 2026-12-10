use crate::play::{
    Outbox, PlayLink,
    mailbox::{
        Mailbox, lock,
        logout::{
            ExchangeId, ExchangeKind, ExchangeOutcome, ExchangeProjection, ExchangeReduction,
            ExchangeReply, ExchangeRequest, ExchangeSlot, Release,
        },
    },
};
use crate::support_delivery::{DeliveryResult, Settlement};
use oteryn_client_runtime::raw_feature::FeatureCommand;
use std::path::{Path, PathBuf};

#[derive(Debug)]
struct SupportDelivery {
    command: FeatureCommand,
    path: PathBuf,
}

impl PlayLink {
    /// Queue the exact evidence previously approved in the native consent dialogs.
    pub fn queue_support_at(&self, directory: &Path) {
        let approved = crate::support_delivery::approved_at(directory);
        let mut mailbox = lock(&self.mailbox);
        for (command, path) in approved {
            mailbox.register_fifo_exchange(
                &self.commands,
                ExchangeRequest {
                    kind: ExchangeKind::Support,
                    command: command.clone(),
                    stamp: None,
                    recovery: None,
                    projection: Box::new(SupportDelivery { command, path }),
                },
            );
        }
    }
}

impl SupportDelivery {
    fn settle(&self, mailbox: &mut Mailbox, result: DeliveryResult) {
        mailbox.support_settlements.push(Settlement {
            path: self.path.clone(),
            command: self.command.clone(),
            result,
        });
    }
}

impl ExchangeProjection for SupportDelivery {
    fn reply_decoder(&self) -> Option<crate::play::mailbox::logout::ExchangeReplyDecoder> {
        Some(crate::play::mailbox::logout::feature_decoders::support_ack)
    }

    fn reserve(&mut self, mailbox: &mut Mailbox, _: ExchangeId) -> bool {
        mailbox.support_pending.insert(self.path.clone())
    }

    fn current(&self, mailbox: &Mailbox, _: ExchangeId) -> bool {
        mailbox.support_pending.contains(&self.path)
    }

    fn revoke_action(&mut self, _: &mut Mailbox, _: ExchangeId) {}

    fn reduce(
        &mut self,
        mailbox: &mut Mailbox,
        reply: ExchangeReply,
        _: bool,
    ) -> ExchangeReduction {
        let result = match reply {
            ExchangeReply::Feature(reply) => {
                if matches!(reply.status, oteryn_session::CommandStatus::Accepted | oteryn_session::CommandStatus::DuplicateReplay)
                    && reply.payload == [1]
                {
                    let text = if self.command.kind == oteryn_client_runtime::support_intake::CRASH {
                        "Crash report delivered."
                    } else {
                        "Survey delivered."
                    };
                    mailbox.connection.notices.confirm(ExchangeSlot::Support, text);
                }
                DeliveryResult::Reply(reply)
            }
            _ => DeliveryResult::Interrupted,
        };
        self.settle(mailbox, result);
        ExchangeReduction::Applied
    }

    fn resolved(
        &mut self,
        mailbox: &mut Mailbox,
        _: ExchangeId,
        outcome: ExchangeOutcome,
        sent: bool,
    ) {
        match outcome {
            ExchangeOutcome::Rearmed(_) | ExchangeOutcome::Transferred(_) => return,
            ExchangeOutcome::Released(Release::Unavailable) => {
                self.settle(mailbox, DeliveryResult::Unavailable);
            }
            ExchangeOutcome::Released(_) if sent => {
                self.settle(mailbox, DeliveryResult::Interrupted);
            }
            _ => {}
        }
        mailbox.support_pending.remove(&self.path);
    }

    fn carry_reservation(
        &mut self,
        source: &mut Mailbox,
        destination: &mut Mailbox,
        _: ExchangeId,
    ) {
        source.support_pending.remove(&self.path);
        destination.support_pending.insert(self.path.clone());
    }
}

impl Outbox {
    pub(in crate::play) fn flush_support_settlements(&self) {
        let settlements = std::mem::take(&mut lock(&self.0).support_settlements);
        for settlement in settlements {
            let text = crate::support_delivery::delivery_notice(
                &settlement.path,
                &settlement.command,
                settlement.result,
            );
            let mut mailbox = lock(&self.0);
            let received = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs();
            mailbox.chat.console.push_notice(
                oteryn_client_ui::chat::NoticeClass::Status,
                &text,
                received,
            );
            #[cfg(bevy_shell)]
            mailbox.window_notice(
                crate::play::feature_local_text_messages::view::NoticeKind::System,
                text,
            );
        }
    }
}
