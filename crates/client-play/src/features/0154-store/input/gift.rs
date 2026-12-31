use crate::{
    combat_input::PlayCommand,
    play::{
        PlayLink,
        mailbox::{
            Mailbox, lock,
            logout::{
                ExchangeId, ExchangeKind, ExchangeOutcome, ExchangeProjection, ExchangeRequest,
                ExchangeSlot, Release, TerminalDisposition,
            },
        },
    },
};
use oteryn_client_runtime::{
    coin_transfer as wire,
    raw_feature::{FeatureCommand, GatedCommandResult},
};
use tokio::sync::mpsc::UnboundedSender;
impl PlayLink {
    pub fn coin_gift_control(&self, action: usize, fields: [String; 2]) -> bool {
        submit(&mut lock(&self.mailbox), &self.commands, action, fields)
    }
}
pub(in crate::play) fn submit(
    mailbox: &mut Mailbox,
    commands: &UnboundedSender<PlayCommand>,
    action: usize,
    fields: [String; 2],
) -> bool {
    if action != 2
        && (mailbox.logout_pending() || mailbox.scope_pending || mailbox.scope_initialize)
    {
        return false;
    }
    let op = if action == 1 {
        let Some(id) = operation() else {
            return false;
        };
        id
    } else {
        [0; 16]
    };
    let Some((request, command)) =
        oteryn_client_ui::store::gift_control(&mut mailbox.store, action, fields, op)
    else {
        return false;
    };
    let kind = match request.action {
        1 => ExchangeKind::Read,
        2 => ExchangeKind::Mutation,
        _ => ExchangeKind::ReceiptLookup,
    };
    let (recovery, recovery_command) = if kind == ExchangeKind::Mutation {
        let lookup = wire::Request {
            action: 3,
            operation: request.operation,
            ..Default::default()
        };
        let Ok(payload) = wire::encode(&lookup) else {
            return false;
        };
        (
            Some(lookup),
            Some(FeatureCommand {
                capability: wire::CAPABILITY,
                kind: wire::COMMAND,
                payload,
            }),
        )
    } else {
        (None, None)
    };
    mailbox
        .register_fifo_exchange(
            commands,
            ExchangeRequest {
                kind,
                command,
                stamp: None,
                recovery: recovery_command,
                projection: Box::new(GiftExchange {
                    request,
                    recovery,
                    new_confirmation: action == 1,
                }),
            },
        )
        .is_some()
}

#[derive(Debug)]
struct GiftExchange {
    request: wire::Request,
    recovery: Option<wire::Request>,
    new_confirmation: bool,
}

impl ExchangeProjection for GiftExchange {
    fn slot(&self) -> Option<ExchangeSlot> {
        Some(ExchangeSlot::Gift)
    }

    fn reserve(&mut self, mailbox: &mut Mailbox, _id: ExchangeId) -> bool {
        let store = &mut mailbox.store;
        if !store.selected || store.gift.pending.is_some() {
            return false;
        }
        store.gift.pending = Some(self.request.clone());
        if self.new_confirmation {
            store.gift.confirmed = Some(self.request.clone());
        }
        store.feedback = Some("Waiting for the server; no local coin debit".into());
        true
    }

    fn current(&self, mailbox: &Mailbox, _id: ExchangeId) -> bool {
        mailbox.store.gift.pending.as_ref() == Some(&self.request)
    }

    fn revoke_action(&mut self, _mailbox: &mut Mailbox, _id: ExchangeId) {
        // Gift never registers an action continuation.
    }

    fn apply(
        &mut self,
        mailbox: &mut Mailbox,
        reply: GatedCommandResult,
        current: bool,
    ) -> Option<TerminalDisposition> {
        if current {
            let store = &mut mailbox.store;
            oteryn_client_ui::store::gift_result(store, &reply);
            if matches!(self.request.action, 2 | 3)
                && store.gift.last_operation == Some(self.request.operation)
                && store.feedback.as_ref() == Some(&store.gift.receipt)
            {
                store.balance_refresh = true;
                mailbox.connection.notices.confirm(ExchangeSlot::Gift, &store.gift.receipt);
            }
        }
        None
    }

    fn resolved(
        &mut self,
        mailbox: &mut Mailbox,
        id: ExchangeId,
        outcome: ExchangeOutcome,
        _sent: bool,
    ) {
        if !self.current(mailbox, id) {
            return;
        }
        let store = &mut mailbox.store;
        match outcome {
            ExchangeOutcome::Rearmed(_) | ExchangeOutcome::Transferred(_) => {
                if let Some(lookup) = self.recovery.take() {
                    store.gift.pending = Some(lookup.clone());
                    self.request = lookup;
                    self.new_confirmation = false;
                }
                store.feedback = Some("Waiting for the server; no local coin debit".into());
            }
            ExchangeOutcome::Released(reason) => {
                store.gift.pending = None;
                // An unsent first confirmation does not need a receipt. A retry or
                // lookup can still refer to a confirmation sent by an earlier attempt.
                if self.new_confirmation && reason != Release::Uncertain {
                    store.gift.confirmed = None;
                }
                store.feedback = Some(match reason {
                    Release::Uncertain => {
                        "Gift outcome is unknown. Check the receipt or retry the same confirmation."
                    }
                    Release::Unavailable => "Coin gifting is currently unavailable.",
                    Release::QueueClosed => "The session has ended.",
                    Release::Revoked | Release::Stale | Release::Retired => {
                        "The gift request was canceled."
                    }
                }.into());
            }
            ExchangeOutcome::Applied | ExchangeOutcome::Terminal(_) => store.gift.pending = None,
        }
    }
}

fn operation() -> Option<[u8; 16]> {
    use sha2::{Digest, Sha256};
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQUENCE: AtomicU64 = AtomicU64::new(0);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?;
    let mut hash = Sha256::new();
    hash.update(b"oteryn:coin-gift:client:v1");
    hash.update(now.as_nanos().to_be_bytes());
    hash.update(std::process::id().to_be_bytes());
    hash.update(SEQUENCE.fetch_add(1, Ordering::Relaxed).to_be_bytes());
    let mut id = [0; 16];
    id.copy_from_slice(&hash.finalize()[..16]);
    id[..6].copy_from_slice(&now.as_millis().to_be_bytes()[10..]);
    id[6] = (id[6] & 15) | 0x70;
    id[8] = (id[8] & 63) | 0x80;
    Some(id)
}

#[cfg(any(test, feature = "test-support"))]
#[path = "gift/tests.rs"]
mod tests;
