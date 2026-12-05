//! Save a durable House ACL editor without invoking its opening Aleta spell again.
use super::{
    AdmissionRefusal, AdmissionRetryBudget, CheckoutOutcome, ComposedFreshAdmission,
    connection::AdmittedSession,
};
use crate::durability::spell_item_transaction::{self as items, SpellItemError};
use crate::foundation::{CommandId, CommandRef};
use oteryn_protocol_oteryn::house::HouseAclEditorSave;

macro_rules! authority_methods {
    () => {
        fn save_house_acl_editor(
            &self,
            _admitted: $crate::gameplay_transport::connection::AdmittedSession,
            _command: u64,
            _save: oteryn_protocol_oteryn::house::HouseAclEditorSave,
        ) -> impl std::future::Future<Output = Option<Result<u64, ()>>> {
            async { Some(Err(())) }
        }
    };
}
pub(super) use authority_methods;

macro_rules! composed_methods {
    () => {
        async fn save_house_acl_editor(
            &self,
            admitted: $crate::gameplay_transport::connection::AdmittedSession,
            command: u64,
            save: oteryn_protocol_oteryn::house::HouseAclEditorSave,
        ) -> Option<Result<u64, ()>> {
            house_acl_editor_save::execute(self, admitted, command, save).await
        }
    };
}
pub(super) use composed_methods;

pub(super) async fn execute(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    command_id: u64,
    save: HouseAclEditorSave,
) -> Option<Result<u64, ()>> {
    let fence = admitted.item_fence?;
    let content = owner.active_generation?.native_gameplay()?;
    let command = CommandRef::new(
        admitted.game_session_id,
        CommandId::new(command_id).ok()?,
    );
    let budget = AdmissionRetryBudget::for_command(owner.root);
    let (permit, pass) = loop {
        let busy = match owner.try_spell_lane_permit().await.checkout_outcome() {
            CheckoutOutcome::Acquired(permit) => {
                match owner.root.checkout_semantic_pass().checkout_outcome() {
                    CheckoutOutcome::Acquired(pass) => break (permit, pass),
                    CheckoutOutcome::Busy(busy) => busy,
                    CheckoutOutcome::Failed(error) => {
                        super::report_checkout_failure(&error);
                        return Some(Err(()));
                    }
                }
            }
            CheckoutOutcome::Busy(busy) => busy,
            CheckoutOutcome::Failed(error) => {
                super::report_checkout_failure(&error);
                return Some(Err(()));
            }
        };
        if !budget.retries_unavailable(AdmissionRefusal::Unavailable).await {
            super::park_command(busy);
            return None;
        }
    };
    let mut context = owner;
    let result = pass
        .run_with_context(&mut context, move |holder, deadline, owner| {
            Box::pin(async move {
                let mut tx = items::begin_spell_owner_transaction(holder, deadline).await?;
                let authority = items::assert_spell_item_authority_in_transaction(
                    &mut tx,
                    &permit,
                    owner.root,
                    owner.character,
                    owner.holder,
                    &fence,
                    command,
                    content.source_digest(),
                )
                .await
                .map_err(super::spell_item_durability_error)?;
                match crate::durability::house_spell_acl::save_editor_in_transaction(
                    &mut tx,
                    &authority,
                    save.editor_id,
                    &save.text,
                )
                .await
                {
                    Ok((_, _, revision)) => {
                        tx.commit().await?;
                        Ok(Ok(revision))
                    }
                    Err(SpellItemError::Rejected(_)) => {
                        tx.rollback().await?;
                        Ok(Err(()))
                    }
                    Err(error) => Err(super::spell_item_durability_error(error)),
                }
            })
        })
        .await;
    match crate::durability::CheckoutResult::classify(result).checkout_outcome() {
        CheckoutOutcome::Acquired(reply) => Some(reply),
        CheckoutOutcome::Busy(busy) => {
            super::park_command(busy);
            None
        }
        CheckoutOutcome::Failed(error) => {
            super::report_checkout_failure(&error);
            Some(Err(()))
        }
    }
}
