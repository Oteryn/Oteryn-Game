//! Registers the mail of `oteryn-gameplay-dispatch-mail` and gives it the owners it needs.
use super::ComposedFreshAdmission;
use super::actor_spell::ChannelSpellStates;
use super::connection::AdmittedSession;
use super::item_move::LoopMoveResult;
use super::item_view::ItemKey;
use super::session_ingress::{ItemMutationReceipt, UseReceipt};
use super::use_receipt_recovery::HouseCommandReceipt;
use crate::durability::DurabilityError;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::foundation::{ChannelRuntimeV1, CommandRef, ExactActorRef, GameSessionId};
use oteryn_gameplay_dispatch_core::gameplay_transport::hosted::Hosted;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::mail::receipt::Receipt;
use oteryn_gameplay_dispatch_mail::gameplay_transport::mail::{
    self as feature, MailHost, MailSpellStates,
};
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_mail::gameplay_transport::mail::{
    MAIL_TEXT_CHECKOUT_BARRIER, MAILBOX_MOVE_RESPONSE_WITHHELD,
};
use oteryn_gameplay_durability::durability::mail::MailPostTarget;
use oteryn_protocol_oteryn::mail::MailOutcome;

macro_rules! authority_methods {
    () => {
        fn mail_command(
            &self,
            _actor: $crate::foundation::ExactActorRef,
            _admitted: $crate::gameplay_transport::connection::AdmittedSession,
            _command_id: u64,
            _payload: &[u8],
            _item: Option<$crate::gameplay_transport::item_view::ItemKey>,
            _mailbox: Option<$crate::gameplay_transport::item_view::ItemKey>,
        ) -> impl std::future::Future<Output = Option<oteryn_protocol_oteryn::mail::MailOutcome>> {
            async { None }
        }
    };
}
pub(super) use authority_methods;
macro_rules! composed_methods {
    () => {
        async fn mail_command(
            &self,
            actor: $crate::foundation::ExactActorRef,
            admitted: $crate::gameplay_transport::connection::AdmittedSession,
            command_id: u64,
            payload: &[u8],
            item: Option<$crate::gameplay_transport::item_view::ItemKey>,
            mailbox: Option<$crate::gameplay_transport::item_view::ItemKey>,
        ) -> Option<oteryn_protocol_oteryn::mail::MailOutcome> {
            $crate::gameplay_transport::mail::execute(
                self, actor, admitted, command_id, payload, item, mailbox,
            )
            .await
        }
    };
}
pub(super) use composed_methods;

/// The held lock of the spell states.
struct LockedSpellStates<'a>(tokio::sync::MutexGuard<'a, ChannelSpellStates>);

impl MailSpellStates for LockedSpellStates<'_> {
    fn has_pending_spell_commit(&self, actor: ExactActorRef, session: GameSessionId) -> bool {
        self.0.has_pending_spell_commit(actor, session)
    }

    fn is_dead(&self, actor: ExactActorRef) -> bool {
        self.0.is_dead(actor)
    }

    fn spell_idle(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> bool {
        self.0.spell_idle(runtime, actor, session)
    }
}

// A method that calls one of the same name calls the inherent one.
impl MailHost for ComposedFreshAdmission<'_, '_, '_> {
    async fn lock_spell_states(&self) -> impl MailSpellStates {
        LockedSpellStates(self.states.spell_states.lock().await)
    }

    async fn spell_lane_permit(&self) -> Result<SpellLanePermit, DurabilityError> {
        ComposedFreshAdmission::spell_lane_permit(self).await
    }

    async fn resident_origin(&self, admitted: AdmittedSession) -> Option<[u8; 16]> {
        ComposedFreshAdmission::resident_origin(self, admitted).await
    }

    fn physical_service(&self, session: GameSessionId) -> bool {
        self.states.player_trades.physical_service(session)
    }

    fn set_use_receipt(&self, command: CommandRef, receipt: UseReceipt) {
        self.states
            .command_ingress
            .set_use_receipt(command, Some(receipt));
    }

    fn complete_reconciled(&self, command: CommandRef, refused: bool, reply: &[u8]) -> Option<()> {
        self.states
            .command_ingress
            .complete_reconciled(command, refused, reply)
    }

    fn mark_item_mutation(&self, command: CommandRef, receipt: ItemMutationReceipt) {
        ComposedFreshAdmission::mark_item_mutation(self, command, receipt);
    }

    fn mark_house_command(
        &self,
        command: CommandRef,
        fence: CurrentCharacterItemFence,
        receipt: HouseCommandReceipt,
    ) {
        ComposedFreshAdmission::mark_house_command(self, command, fence, receipt);
    }
}

pub(super) async fn recover(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    command: CommandRef,
    fence: CurrentCharacterItemFence,
    receipt: &Receipt,
) -> Option<()> {
    let hosted = Hosted {
        owners: owner,
        host: owner,
    };
    feature::recover(&hosted, command, fence, receipt).await
}

pub(super) async fn execute(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    admitted: AdmittedSession,
    command_id: u64,
    payload: &[u8],
    item: Option<ItemKey>,
    mailbox: Option<ItemKey>,
) -> Option<MailOutcome> {
    let hosted = Hosted {
        owners: owner,
        host: owner,
    };
    feature::execute(&hosted, actor, admitted, command_id, payload, item, mailbox).await
}

pub(super) async fn post_moved(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    fence: CurrentCharacterItemFence,
    command: CommandRef,
    item: [u8; 16],
    mailbox: MailPostTarget,
) -> Option<LoopMoveResult> {
    let hosted = Hosted {
        owners: owner,
        host: owner,
    };
    feature::post_moved(&hosted, fence, command, item, mailbox).await
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use oteryn_gameplay_dispatch_core::gameplay_transport::mail::mailbox::{
        ROYAL_MAILBOX_JSON, parse_royal_mailboxes, royal_mailboxes,
    };
    use oteryn_gameplay_dispatch_mail::gameplay_transport::mail::{
        MailCommandOwner, dispatch_mail,
    };
    use oteryn_gameplay_durability::durability::mail::{MailPostOutcome, MailPostRefusal};
    use oteryn_protocol_oteryn::mail::{MailIntent, MailOutcome, MailWireError, encode_intent};

    // SHA-256 of the ordered table at 55bc1012, encoded as compact schema 1 JSON.
    #[test]
    fn royal_mailboxes_match_original_table() -> Result<(), String> {
        use sha2::{Digest, Sha256};
        let data = royal_mailboxes().map_err(Clone::clone)?;
        assert_eq!(data.tiles.len(), 17);
        let bytes = serde_json::to_vec(data).map_err(|e| e.to_string())?;
        assert_eq!(
            Sha256::digest(bytes)
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>(),
            "b3fe9f897a4a919d4f39f96cf85a0fa0f63e0f1cfa8e8ea0e244b1027ae760fe"
        );
        Ok(())
    }

    #[test]
    fn rejects_duplicate_mailbox_positions_and_invalid_tiles() -> Result<(), serde_json::Error> {
        let original: serde_json::Value = serde_json::from_str(ROYAL_MAILBOX_JSON)?;
        let mut doc = original.clone();
        doc["tiles"][1] = original["tiles"][0].clone();
        doc["tiles"][1]["landmark"] = original["tiles"][1]["landmark"].clone();
        assert!(parse_royal_mailboxes(&doc.to_string()).is_err());
        let mut doc = original.clone();
        doc["tiles"][0]["floor"] = 1.into();
        assert!(parse_royal_mailboxes(&doc.to_string()).is_err());
        let mut doc = original;
        doc["tiles"][0]["extra"] = true.into();
        assert!(parse_royal_mailboxes(&doc.to_string()).is_err());
        Ok(())
    }

    struct Owner(Vec<String>);
    impl MailCommandOwner for Owner {
        fn post(&mut self, item: u64, mailbox: u64) -> MailPostOutcome {
            self.0.push(format!("post:{item}:{mailbox}"));
            MailPostOutcome::Posted
        }
        fn write_text(&mut self, item: u64, text: &str) -> MailOutcome {
            self.0.push(format!("write:{item}:{text}"));
            MailOutcome::TextWritten
        }
    }
    #[test]
    fn every_post_outcome_maps_through_dispatch() -> Result<(), MailWireError> {
        struct ResultOwner(MailPostOutcome);
        impl MailCommandOwner for ResultOwner {
            fn post(&mut self, _: u64, _: u64) -> MailPostOutcome {
                self.0
            }
            fn write_text(&mut self, _: u64, _: &str) -> MailOutcome {
                unreachable!()
            }
        }
        let payload = encode_intent(&MailIntent::Post {
            item_handle: 1,
            mailbox_handle: 2,
        })?;
        for (outcome, expected) in [
            (MailPostOutcome::Posted, MailOutcome::Posted),
            (MailPostOutcome::AlreadyPosted, MailOutcome::Posted),
            (
                MailPostOutcome::Refused(MailPostRefusal::UnknownRecipient),
                MailOutcome::UnknownRecipient,
            ),
            (
                MailPostOutcome::Refused(MailPostRefusal::RecipientCannotReceiveParcels),
                MailOutcome::RecipientCannotReceiveParcels,
            ),
            (
                MailPostOutcome::Refused(MailPostRefusal::NotMailable),
                MailOutcome::NotMailable,
            ),
            (
                MailPostOutcome::Refused(MailPostRefusal::RecipientInboxFull),
                MailOutcome::RecipientInboxFull,
            ),
            (
                MailPostOutcome::Refused(MailPostRefusal::Exhausted),
                MailOutcome::Exhausted,
            ),
            (
                MailPostOutcome::Refused(MailPostRefusal::ReplayConflict),
                MailOutcome::Rejected,
            ),
        ] {
            assert_eq!(dispatch_mail(&mut ResultOwner(outcome), &payload), expected);
        }
        Ok(())
    }

    #[test]
    fn composes_both_real_commands_and_refuses_malformed_input() -> Result<(), MailWireError> {
        let mut owner = Owner(Vec::new());
        let post = encode_intent(&MailIntent::Post {
            item_handle: 3,
            mailbox_handle: 4,
        })?;
        let write = encode_intent(&MailIntent::WriteText {
            item_handle: 3,
            text: "Ada".into(),
        })?;
        assert_eq!(dispatch_mail(&mut owner, &post), MailOutcome::Posted);
        assert_eq!(dispatch_mail(&mut owner, &write), MailOutcome::TextWritten);
        assert_eq!(dispatch_mail(&mut owner, &[]), MailOutcome::Rejected);
        assert_eq!(owner.0, ["post:3:4", "write:3:Ada"]);
        Ok(())
    }
}
