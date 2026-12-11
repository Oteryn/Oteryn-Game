//! Receipt-only settlement for legacy House routes with opaque live failures.
use super::*;
use crate::durability::{
    house_hireling::{HirelingLampInput, HirelingReturnInput},
    house_sale::HouseSaleError,
    item_text::{FrozenItemTextWriteBinding, ItemTextWriteError},
    item_transfer::CurrentCharacterItemFence,
    npc_trade::NpcTradeError,
};
use oteryn_protocol_oteryn::{
    hireling::{self, management},
    house_sale::HouseSaleRequest,
    mail::MailOutcome,
    npc_service::{NpcIntentDisposition, NpcTradeIntent, encode_npc_intent_result},
    npc_shop::{NpcShopResult, encode_npc_shop_result},
    stash::{StashReply, encode_stash_reply},
};

pub(in crate::gameplay_transport) enum HouseCommandReceipt {
    Sale(HouseSaleRequest),
    Management(management::Request),
    Hireling(hireling::Request),
    Mail(FrozenItemTextWriteBinding),
    HirelingFood([u8; 32]),
    HirelingPackage([u8; 32]),
    HirelingReturnLamp([u8; 16]),
    Bank,
    NpcTrade(NpcTradeIntent, super::super::npc_trade_command::Mode),
    Stash(oteryn_protocol_oteryn::stash::StashIntent, Vec<u8>),
    StashRow(Vec<u8>),
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) fn mark_house_command(
        &self,
        command: CommandRef,
        fence: CurrentCharacterItemFence,
        receipt: HouseCommandReceipt,
    ) {
        if matches!(
            fence.runtime_scope,
            crate::foundation::RuntimeScopeRefV1::Instance { .. }
        ) && self.states.command_ingress.pending(command)
        {
            self.states.command_ingress.set_use_receipt(
                command,
                Some(UseReceipt::HouseCommand(
                    fence,
                    std::sync::Arc::new(receipt),
                )),
            );
        }
    }

    pub(super) async fn read_house_command_receipt(
        &self,
        reference: CommandRef,
        fence: CurrentCharacterItemFence,
        receipt: &HouseCommandReceipt,
        loss_epoch: Option<crate::foundation::ControlLossEpochRefV1>,
    ) -> Option<(bool, Vec<u8>)> {
        use HouseCommandReceipt as Kind;
        let command = reference.command_id().get();
        match receipt {
            Kind::Sale(request) => match self
                .root
                .read_house_sale_receipt(
                    self.character,
                    self.holder,
                    fence,
                    reference,
                    request.clone(),
                    loss_epoch,
                )
                .await
            {
                Ok(Some(snapshot)) => {
                    Some((false, super::super::house_sale::encode_snapshot(snapshot)?))
                }
                Ok(None) => Some((true, Vec::new())),
                Err(HouseSaleError::Unavailable(error) | HouseSaleError::ReadFailed(error)) => {
                    failed(&error)
                }
                Err(HouseSaleError::Conflict | HouseSaleError::Rejected) => None,
            },
            Kind::Management(request) => {
                let result = if let management::Request::ReturnToLamp { hireling } = request {
                    self.root
                        .read_hireling_bound_receipt(
                            self.character,
                            fence,
                            command,
                            HirelingReturnInput::Management.binding(*hireling),
                        )
                        .await
                } else {
                    self.root
                        .read_hireling_command_receipt(self.character, fence, command, *request)
                        .await
                };
                match result {
                    Ok(Some(reply)) => Some((
                        false,
                        super::super::hireling_management::encode_reply(reply)?,
                    )),
                    Ok(None) => Some((true, Vec::new())),
                    Err(error) => failed(&error),
                }
            }
            Kind::Hireling(request) => {
                let binding = match *request {
                    hireling::Request::Query => {
                        crate::durability::house_hireling::legacy_query_binding()
                    }
                    hireling::Request::Summon { x, y, floor } => HirelingLampInput::LegacySummon {
                        x,
                        y,
                        floor: -floor,
                    }
                    .binding(),
                    hireling::Request::Dismiss => {
                        HirelingReturnInput::LegacyDismiss.binding([0; 16])
                    }
                };
                match self
                    .root
                    .read_hireling_bound_receipt(self.character, fence, command, binding)
                    .await
                {
                    Ok(Some(reply)) => {
                        let active = match request {
                            hireling::Request::Query => {
                                matches!(reply, management::Reply::State(entries) if !entries.is_empty())
                            }
                            hireling::Request::Summon { .. } => {
                                reply == management::Reply::Committed
                            }
                            hireling::Request::Dismiss => !matches!(
                                reply,
                                management::Reply::Committed
                                    | management::Reply::Refused(management::Refusal::NotActive)
                            ),
                        };
                        Some((false, hireling::encode_reply(active)))
                    }
                    Ok(None) => Some((true, Vec::new())),
                    Err(error) => failed(&error),
                }
            }
            Kind::Mail(binding) => match self
                .root
                .reconcile_item_text_rewrite(self.character, binding)
                .await
            {
                Ok(Some(_)) => Some((false, vec![MailOutcome::TextWritten as u8])),
                Ok(None) => Some((false, vec![MailOutcome::Rejected as u8])),
                Err(ItemTextWriteError::Unavailable(error)) => failed(&error),
                Err(error) => {
                    super::super::operator_event(&format!(
                        "event=house_mail_receipt_failed error={error:?}"
                    ));
                    None
                }
            },
            Kind::HirelingFood(binding) => {
                use crate::durability::house_hireling::HirelingFoodError;
                match self
                    .root
                    .read_hireling_food_receipt(
                        self.character,
                        fence.character_id,
                        reference,
                        *binding,
                    )
                    .await
                {
                    Ok(committed) => Some(npc_purchase_reply(committed)),
                    Err(HirelingFoodError::Unavailable(error)) => failed(&error),
                    Err(error) => {
                        super::super::operator_event(&format!(
                            "event=hireling_food_receipt_failed error={error:?}"
                        ));
                        None
                    }
                }
            }
            Kind::HirelingPackage(binding) => {
                match self
                    .root
                    .read_hireling_package_receipt(
                        self.character,
                        fence.character_id,
                        reference,
                        *binding,
                    )
                    .await
                {
                    Ok(committed) => Some(npc_purchase_reply(committed)),
                    Err(NpcTradeError::Unavailable(error)) => failed(&error),
                    Err(error) => {
                        super::super::operator_event(&format!(
                            "event=hireling_package_receipt_failed error={error:?}"
                        ));
                        None
                    }
                }
            }
            Kind::HirelingReturnLamp(hireling) => {
                use crate::durability::house_hireling::HirelingReturnInput;
                match self
                    .root
                    .read_hireling_bound_receipt(
                        self.character,
                        fence,
                        command,
                        HirelingReturnInput::Management.binding(*hireling),
                    )
                    .await
                {
                    Ok(reply) => Some(npc_purchase_reply(matches!(
                        reply,
                        Some(management::Reply::Committed)
                    ))),
                    Err(error) => failed(&error),
                }
            }
            Kind::Bank => {
                use crate::durability::bank::BankError;
                let epoch = loss_epoch?;
                match super::super::with_fresh_command_window(self.root.resume_house_npc_bank(
                    self.character,
                    self.holder,
                    fence,
                    reference,
                    epoch,
                ))
                .await
                {
                    Ok(Some(completion)) => {
                        let line = super::super::npc_command::bank_completion_reply(
                            &completion.request,
                            &completion.outcome,
                            completion.recipient_name,
                        );
                        self.states
                            .npc_conversations
                            .retain_recovered_bank_lines(reference, vec![line])?;
                        Some(npc_purchase_reply(true))
                    }
                    Err(BankError::SuspendedConfirmation { npc_key, .. }) => {
                        self.states.npc_conversations.retain_recovered_bank_lines(
                            reference,
                            vec![super::super::npc_command::bank_suspension_line(&npc_key)],
                        )?;
                        Some(npc_purchase_reply(true))
                    }
                    Ok(None) => Some(npc_purchase_reply(false)),
                    Err(BankError::Unavailable(error)) => failed(&error),
                    Err(_) => None,
                }
            }
            Kind::NpcTrade(intent, mode) => {
                use super::super::npc_trade_command::{Mode, answers, occurrence};
                let occurrence = occurrence(reference.game_session_id(), command, intent.npc_actor);
                let receipt = match self
                    .root
                    .read_npc_trade(self.character, fence.character_id, reference, occurrence)
                    .await
                {
                    Ok(Some(receipt)) if answers(&receipt, intent, *mode) => Some(receipt),
                    Ok(None) => None,
                    Err(NpcTradeError::Unavailable(error)) => return failed(&error),
                    Err(error) => {
                        super::super::operator_event(&format!(
                            "event=house_npc_trade_receipt_failed error={error:?}"
                        ));
                        return None;
                    }
                    Ok(Some(_)) => return None,
                };
                let disposition = if receipt.is_some() {
                    NpcIntentDisposition::Ok
                } else {
                    NpcIntentDisposition::Rejected
                };
                let payload = match mode {
                    Mode::Direct | Mode::Packed => encode_npc_intent_result(disposition),
                    Mode::SellAll { .. } => {
                        let reply = match &receipt {
                            Some(receipt) => NpcShopResult {
                                disposition,
                                look_text: String::new(),
                                sold_units: receipt.quantity,
                                total_gold_units: u64::from(receipt.quantity)
                                    .checked_mul(receipt.unit_price)?,
                            },
                            None => NpcShopResult::refused(disposition),
                        };
                        encode_npc_shop_result(&reply).ok()?
                    }
                };
                Some((receipt.is_none(), payload))
            }
            Kind::Stash(intent, wire) => {
                let receipt = match self
                    .root
                    .read_stash_conversion_receipt(self.character, fence, reference, wire)
                    .await
                {
                    Ok(Some(receipt)) => receipt,
                    Ok(None) => {
                        let reply = super::super::stash::rejected_reply(intent.page);
                        return Some((true, encode_stash_reply(&reply).ok()?));
                    }
                    Err(error) => return failed(&error),
                };
                // Replay the mutation receipt. Opening a new stash page is separately
                // authorized against the replacement socket's current reach and view.
                let reply = StashReply {
                    outcome: receipt.outcome,
                    stowed_quantity: receipt.stowed_quantity,
                    transaction: Some(receipt.transaction),
                    page: intent.page,
                    has_more: false,
                    rows: Vec::new(),
                };
                Some((false, encode_stash_reply(&reply).ok()?))
            }
            Kind::StashRow(wire) => match self
                .root
                .read_stash_row_receipt(self.character, fence, reference, wire)
                .await
            {
                Ok(Some(payload)) => Some((false, payload)),
                Ok(None) => Some((true, Vec::new())),
                Err(error) => failed(&error),
            },
        }
    }
}

fn npc_purchase_reply(committed: bool) -> (bool, Vec<u8>) {
    let disposition = if committed {
        NpcIntentDisposition::Ok
    } else {
        NpcIntentDisposition::Rejected
    };
    (!committed, encode_npc_intent_result(disposition))
}

fn failed<T>(error: &crate::durability::DurabilityError) -> Option<T> {
    super::super::report_checkout_failure(error);
    None
}
