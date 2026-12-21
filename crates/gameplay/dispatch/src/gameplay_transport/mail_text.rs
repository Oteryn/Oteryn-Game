//! Production MAIL text ingress using the fenced WRITE-0 owner; no client dialog here.
use crate::durability::item_text::{ItemTextWriteError, ItemTextWriteRequest};
use crate::durability::item_use::ItemUseError;
use crate::durability::mail_text_policy::NativeGameplayMailTextPolicyExt;
use crate::foundation::{CommandId, CommandRef, ExactActorRef};
use crate::gameplay_transport::{
    AdmissionRetryBudget, ComposedFreshAdmission, command_write, connection::AdmittedSession,
    flag_checkout, item_view::ItemKey,
};
use oteryn_protocol_oteryn::mail::MailOutcome;

#[cfg(test)]
tokio::task_local! {
    pub(in super::super) static MAIL_TEXT_CHECKOUT_BARRIER: (bool, std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>);
}

#[cfg(test)]
async fn wait_for_checkout(carried: bool) {
    if let Ok((phase, barrier)) = MAIL_TEXT_CHECKOUT_BARRIER.try_with(Clone::clone)
        && phase == carried
    {
        barrier.0.notify_one();
        barrier.1.notified().await;
    }
}

pub(super) async fn execute(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    admitted: AdmittedSession,
    command: u64,
    item: Option<ItemKey>,
    text: String,
) -> Option<MailOutcome> {
    let (Some(fence), Some(ItemKey::Instance(item)), Ok(command)) =
        (admitted.item_fence, item, CommandId::new(command))
    else {
        return Some(MailOutcome::Rejected);
    };
    let command = CommandRef::new(admitted.game_session_id, command);
    #[cfg(test)]
    wait_for_checkout(false).await;
    let retry = AdmissionRetryBudget::for_command(owner.root);
    match retry
        .retry_command_guard(async || {
            match owner
                .root
                .read_write_once_source(owner.character, command, fence.character_id, item)
                .await
            {
                Err(ItemTextWriteError::Unavailable(error)) => Err(error),
                result => Ok(result),
            }
        })
        .await
        .unwrap_or_else(|error| Err(ItemTextWriteError::Unavailable(error)))
    {
        Ok(Some(definition)) => {
            let request = ItemTextWriteRequest {
                command,
                item_instance_id: item,
                definition,
                text,
            };
            let binding = request.freeze_receipt_binding(fence.character_id);
            if matches!(
                fence.runtime_scope,
                crate::foundation::RuntimeScopeRefV1::Channel { .. }
            ) {
                super::retain_receipt(owner, fence, command, super::Receipt::Text(binding.clone()));
            } else {
                owner.mark_house_command(
                    command,
                    fence,
                    crate::gameplay_transport::use_receipt_recovery::HouseCommandReceipt::Mail(
                        binding.clone(),
                    ),
                );
            }
            return match retry
                .retry_command_guard(async || {
                    match owner
                        .root
                        .reconcile_item_text_rewrite(owner.character, &binding)
                        .await
                    {
                        Err(ItemTextWriteError::Unavailable(error)) => Err(error),
                        result => Ok(result),
                    }
                })
                .await
                .unwrap_or_else(|error| Err(ItemTextWriteError::Unavailable(error)))
            {
                Ok(Some(_)) => Some(MailOutcome::TextWritten),
                Ok(None) => Some(MailOutcome::Rejected),
                Err(ItemTextWriteError::Unavailable(error))
                    if matches!(
                        fence.runtime_scope,
                        crate::foundation::RuntimeScopeRefV1::Channel { .. }
                    ) =>
                {
                    flag_checkout(error);
                    command_write::record_unresolved();
                    None
                }
                Err(error) => refusal(error),
            };
        }
        Ok(None) => {}
        Err(ItemTextWriteError::Unavailable(error)) => {
            command_write::record_prewrite_read_error(&error);
            return Some(MailOutcome::Rejected);
        }
        Err(error) => return refusal(error),
    }
    let permit = match owner.spell_lane_permit().await {
        Ok(permit) => permit,
        Err(error) => {
            command_write::record_prewrite_read_error(&error);
            return Some(MailOutcome::Rejected);
        }
    };
    if !owner
        .states
        .player_trades
        .physical_service(admitted.game_session_id)
    {
        return Some(MailOutcome::Rejected);
    }
    let house_origin = owner.resident_origin(admitted).await;
    let native = {
        let runtime = owner.runtime.lock().await;
        let control = if house_origin.is_some() {
            if runtime
                .house_player_writes_fenced(actor, admitted.game_session_id)
                .ok()?
            {
                return Some(MailOutcome::Rejected);
            }
            runtime.house_player_control_facts(actor, admitted.game_session_id)
        } else {
            runtime.player_control_facts(actor, admitted.game_session_id)
        };
        if !control.is_ok_and(|facts| facts.control_loss.is_none()) {
            return Some(MailOutcome::Rejected);
        }
        let states = owner.states.spell_states.lock().await;
        let busy = if house_origin.is_some() {
            states.has_pending_spell_commit(actor, admitted.game_session_id)
        } else {
            !states.spell_idle(&runtime, actor, admitted.game_session_id)
        };
        let Some(native) = crate::gameplay_transport::equipment_move::native_for_move(
            &runtime,
            owner.active_generation,
            states.is_dead(actor),
            busy,
        ) else {
            return Some(MailOutcome::Rejected);
        };
        native
    };
    #[cfg(test)]
    wait_for_checkout(true).await;
    let definition = match owner
        .root
        .read_carried_item_text(owner.character, owner.holder, fence, house_origin, item)
        .await
    {
        Ok(Some((definition, _))) => definition,
        Err(ItemUseError::Unavailable(error)) => {
            command_write::record_prewrite_read_error(&error);
            return Some(MailOutcome::Rejected);
        }
        Ok(None) | Err(_) => return Some(MailOutcome::Rejected),
    };
    let policy = match native.mail_text_policy(&definition) {
        Ok(policy) => policy,
        Err(error) => return refusal(error),
    };
    let request = ItemTextWriteRequest {
        command,
        item_instance_id: item,
        definition,
        text,
    };
    let result = if house_origin.is_some() {
        owner.mark_house_command(
            command,
            fence,
            crate::gameplay_transport::use_receipt_recovery::HouseCommandReceipt::Mail(
                request.freeze_receipt_binding(fence.character_id),
            ),
        );
        owner
            .root
            .commit_house_item_text_rewrite(
                &permit,
                owner.character,
                owner.holder,
                fence,
                policy,
                request,
                admitted.channel_id,
            )
            .await
    } else {
        super::retain_receipt(
            owner,
            fence,
            command,
            super::Receipt::Text(request.freeze_receipt_binding(fence.character_id)),
        );
        let write = owner.root.commit_item_text_rewrite(
            &permit,
            owner.character,
            owner.holder,
            fence,
            policy,
            request,
            None,
            None,
        );
        #[cfg(test)]
        let write = crate::gameplay_transport::command_write::test_use_writer(write);
        write.await
    };
    match result {
        Ok(_) => Some(MailOutcome::TextWritten),
        Err(ItemTextWriteError::Unavailable(error)) if house_origin.is_none() => {
            super::failed_write(error)
        }
        Err(error) => refusal(error),
    }
}

fn refusal(error: ItemTextWriteError) -> Option<MailOutcome> {
    Some(match error {
        ItemTextWriteError::Unavailable(_) => return None,
        ItemTextWriteError::NotWritable => MailOutcome::NotWritable,
        ItemTextWriteError::TooLong => MailOutcome::TooLong,
        ItemTextWriteError::Exhausted => MailOutcome::Exhausted,
        _ => MailOutcome::Rejected,
    })
}
