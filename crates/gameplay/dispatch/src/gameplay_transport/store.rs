//! Registers the Store of `oteryn-gameplay-dispatch-store` and gives it the owners it needs.
use super::connection::{AdmissionRefusal, AdmittedSession};
use super::item_use::from_memory::StoredItems;
use super::server_modal::store::Completion;
use super::session_ingress::UseReceipt;
use super::{AdmissionRetryBudget, ComposedFreshAdmission, ReceiptOutcome};
use crate::domain::CharacterId;
use crate::durability::CheckoutResult;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::prey::PreyStoreDelivery;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::durability::store::{DeliveryReceipt, ExperienceRedemption};
use crate::durability::task_board::TaskBoardCatalogue;
use crate::foundation::{CommandRef, ExactActorRef, GameSessionId};
use crate::spell::Vocation;
use oteryn_gameplay_dispatch_core::gameplay_transport::hosted::{Hosted, ImbuementHost};
use oteryn_gameplay_dispatch_core::gameplay_transport::imbuement_clock::ImbuementAvailability;
use oteryn_gameplay_dispatch_core::gameplay_transport::store::claim::Recovery as ClaimRecovery;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::store::purchase_recovery::Recovery as PurchaseRecovery;
use oteryn_gameplay_dispatch_store::gameplay_transport::store::{self as feature, StoreHost};
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_store::gameplay_transport::store::{
    FAIL_INBOX_CLAIM_INLINE_RECEIPT_READ, LOSE_INBOX_CLAIM_COMMIT_ACK, RuntimeCatalogue,
    STORE_LOOKUP_PROBE, STORE_REDISPATCH_PROBE, StoreLookupProbe, StoreRedispatchProbe,
    active_catalogue_revision, delivery_status, platform_document, platform_unit,
    platform_unit_kind, receipt_outbox, service_worker,
};
pub(super) use oteryn_gameplay_dispatch_store::gameplay_transport::store::{
    REJECTED, offer_paid_awaiting_delivery, purchase_refusal, refused, uuid_bytes,
};
pub use oteryn_gameplay_dispatch_store::gameplay_transport::store::{
    ReopenedStoreServices, StorePlatform, StorePurchaseMode, StoreServiceRestoreError,
    drain_prey_store_recovery, prey_store_price_list_pair, reopened_store_services,
    restore_store_services, run_prey_store_recovery, run_retained_store_reconciliation,
    run_store_delivery_status_reconciliation, run_store_receipt_outbox, with_store_offer,
};
use oteryn_protocol_oteryn::{CommandStatus, store as wire};
use std::sync::Arc;

macro_rules! authority_methods {
    () => {
        fn store_available(&self) -> bool {
            false
        }
        fn store_command_receipt(
            &self,
            admitted: $crate::gameplay_transport::connection::AdmittedSession,
            command_id: u64,
            command_type: u32,
            payload: Vec<u8>,
        ) -> impl std::future::Future<
            Output = $crate::gameplay_transport::ReceiptOutcome<(
                oteryn_protocol_oteryn::CommandStatus,
                Vec<u8>,
            )>,
        > {
            async move {
                $crate::gameplay_transport::ReceiptOutcome::Committed(
                    self.store_command(admitted, command_id, command_type, payload)
                        .await,
                )
            }
        }

        fn store_command(
            &self,
            _admitted: $crate::gameplay_transport::connection::AdmittedSession,
            _command_id: u64,
            _command_type: u32,
            _payload: Vec<u8>,
        ) -> impl std::future::Future<Output = (oteryn_protocol_oteryn::CommandStatus, Vec<u8>)> {
            async { (oteryn_protocol_oteryn::CommandStatus::Rejected, Vec::new()) }
        }
    };
}
pub(super) use authority_methods;

macro_rules! composed_methods {
    () => {
        fn store_available(&self) -> bool {
            self.store.is_some()
        }
        async fn store_command_receipt(
            &self,
            admitted: $crate::gameplay_transport::connection::AdmittedSession,
            command_id: u64,
            command_type: u32,
            payload: Vec<u8>,
        ) -> $crate::gameplay_transport::ReceiptOutcome<(
            oteryn_protocol_oteryn::CommandStatus,
            Vec<u8>,
        )> {
            if command_type == oteryn_protocol_oteryn::store::COMMAND_TYPE_STORE_INBOX_CLAIM
                && let Ok(request) =
                    oteryn_protocol_oteryn::store::decode_inbox_claim_request(&payload)
            {
                if admitted.controller.is_none() || admitted.item_fence.is_none() {
                    return $crate::gameplay_transport::ReceiptOutcome::Committed(store::refused(
                        admitted,
                        oteryn_protocol_oteryn::refusal_detail::RefusalDetail::AuthorityChanged,
                    ));
                }
                return match store::claim::execute(self, admitted, command_id, request, &payload)
                    .await
                {
                    Ok(receipt) => $crate::gameplay_transport::ReceiptOutcome::Committed(
                        oteryn_protocol_oteryn::store::encode_claim_receipt(&receipt)
                            .map(|payload| {
                                (oteryn_protocol_oteryn::CommandStatus::Accepted, payload)
                            })
                            .unwrap_or(store::REJECTED),
                    ),
                    Err($crate::gameplay_transport::WriteState::NotIssued) => {
                        $crate::gameplay_transport::ReceiptOutcome::Committed(store::refused(
                            admitted,
                            oteryn_protocol_oteryn::refusal_detail::RefusalDetail::Unavailable,
                        ))
                    }
                    Err(outcome) => outcome.map(|()| store::REJECTED),
                };
            }
            if matches!(
                command_type,
                oteryn_protocol_oteryn::store::COMMAND_TYPE_STORE_PURCHASE
                    | oteryn_protocol_oteryn::store::cosmetic_tokens::PURCHASE
            ) {
                return store::purchase_recovery::execute(
                    self,
                    admitted,
                    command_id,
                    command_type,
                    &payload,
                    None,
                )
                .await;
            }
            store::purchase_recovery::read_execute(
                self,
                admitted,
                command_id,
                command_type,
                &payload,
            )
            .await
        }

        async fn store_command(
            &self,
            admitted: $crate::gameplay_transport::connection::AdmittedSession,
            command_id: u64,
            command_type: u32,
            payload: Vec<u8>,
        ) -> (oteryn_protocol_oteryn::CommandStatus, Vec<u8>) {
            store::execute(self, admitted, command_id, command_type, &payload).await
        }
    };
}
pub(super) use composed_methods;

impl ImbuementHost for ComposedFreshAdmission<'_, '_, '_> {
    fn imbuement_availability(&self, session: Option<GameSessionId>) -> ImbuementAvailability {
        ComposedFreshAdmission::imbuement_availability(self, session)
    }
}

// A method that calls one of the same name calls the inherent one.
impl StoreHost for ComposedFreshAdmission<'_, '_, '_> {
    fn store(&self) -> Option<&StorePlatform> {
        self.store.as_ref()
    }

    fn store_purchases(&self) -> StorePurchaseMode {
        self.store_purchases
    }

    fn remember_use_wire(&self, command: CommandRef, wire: &[u8]) -> Option<()> {
        self.states.command_ingress.remember_use_wire(command, wire)
    }

    fn set_use_receipt(&self, command: CommandRef, receipt: Option<UseReceipt>) {
        self.states
            .command_ingress
            .set_use_receipt(command, receipt);
    }

    fn bind_store_purchase(
        &self,
        command: CommandRef,
        fence: CurrentCharacterItemFence,
        command_type: u32,
        wire: &[u8],
        create: impl FnOnce() -> PurchaseRecovery,
    ) -> Option<PurchaseRecovery> {
        self.states
            .command_ingress
            .bind_store_purchase(command, fence, command_type, wire, create)
    }

    fn complete_reconciled(&self, command: CommandRef, refused: bool, reply: &[u8]) -> Option<()> {
        self.states
            .command_ingress
            .complete_reconciled(command, refused, reply)
    }

    fn settle_completion(
        &self,
        completion: &Completion,
        outcome: ReceiptOutcome<(CommandStatus, Vec<u8>)>,
    ) -> ReceiptOutcome<(CommandStatus, Vec<u8>)> {
        super::server_modal::store::settle(completion, self, outcome)
    }

    fn mark_level_refresh(&self, character: CharacterId) {
        self.states.level_refresh.mark([character]);
    }

    async fn stored_items_behind(&self, fence: &CurrentCharacterItemFence) -> bool {
        self.save_before_stored_items(fence).await == StoredItems::Behind
    }

    async fn vocation(&self, actor: ExactActorRef, session: GameSessionId) -> Option<Vocation> {
        let (runtime, states) = self.runtime_with_spell_states().await;
        Some(
            states
                .get(&runtime, actor, session)?
                .character_facts()
                .vocation,
        )
    }

    async fn try_spell_lane_permit(&self) -> CheckoutResult<SpellLanePermit> {
        ComposedFreshAdmission::try_spell_lane_permit(self).await
    }

    fn experience_redemption(
        &self,
        session: GameSessionId,
    ) -> Option<Arc<dyn ExperienceRedemption>> {
        self.progression_binding(session)
            .map(|binding| -> Arc<dyn ExperienceRedemption> { Arc::new(binding.policy.clone()) })
    }

    fn task_board_catalogue(&self) -> Option<TaskBoardCatalogue> {
        ComposedFreshAdmission::task_board_catalogue(self)
    }

    fn prey_available(&self) -> bool {
        self.prey_catalogue().is_some()
    }

    async fn admit_prey_with_budget(
        &self,
        admitted: AdmittedSession,
        budget: Option<&AdmissionRetryBudget<'_>>,
    ) -> Result<(), AdmissionRefusal> {
        ComposedFreshAdmission::admit_prey_with_budget(self, admitted, budget).await
    }

    async fn deliver_prey_store(
        &self,
        admitted: AdmittedSession,
        delivery: PreyStoreDelivery,
        slot_purchase: Option<[u8; 16]>,
    ) -> Option<DeliveryReceipt> {
        ComposedFreshAdmission::deliver_prey_store(self, admitted, delivery, slot_purchase).await
    }
}

pub(super) async fn recover_at_login(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) {
    let hosted = Hosted {
        owners: owner,
        host: owner,
    };
    feature::recover_at_login(&hosted, admitted).await;
}

pub(super) async fn execute(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    command_id: u64,
    command_type: u32,
    payload: &[u8],
) -> (CommandStatus, Vec<u8>) {
    let hosted = Hosted {
        owners: owner,
        host: owner,
    };
    feature::execute(&hosted, admitted, command_id, command_type, payload).await
}

#[cfg(test)]
pub(super) async fn execute_with_catalogue<'a>(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    command_id: u64,
    payload: &[u8],
    find: impl FnOnce(&str) -> Option<&'a RuntimeCatalogue>,
) -> (CommandStatus, Vec<u8>) {
    let hosted = Hosted {
        owners: owner,
        host: owner,
    };
    feature::execute_with_catalogue(&hosted, admitted, command_id, payload, find).await
}

pub(super) async fn recover_claim(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    command: CommandRef,
    fence: CurrentCharacterItemFence,
    recovery: &ClaimRecovery,
    wire: &[u8],
) -> Option<()> {
    let hosted = Hosted {
        owners: owner,
        host: owner,
    };
    feature::claim::recover(&hosted, command, fence, recovery, wire).await
}

pub(super) async fn recover_purchase(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    command: CommandRef,
    recovery: &PurchaseRecovery,
) -> Option<()> {
    let hosted = Hosted {
        owners: owner,
        host: owner,
    };
    feature::purchase_recovery::recover(&hosted, command, recovery).await
}

pub(super) use purchase_recovery::execute as execute_purchase;

pub(super) mod claim {
    use super::{AdmittedSession, ComposedFreshAdmission, Hosted, feature, wire};
    use crate::gameplay_transport::WriteState;
    #[cfg(test)]
    pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_store::gameplay_transport::store::claim::*;

    pub(in crate::gameplay_transport) async fn execute(
        owner: &ComposedFreshAdmission<'_, '_, '_>,
        admitted: AdmittedSession,
        command_id: u64,
        request: wire::StoreInboxClaimRequest,
        payload: &[u8],
    ) -> Result<wire::StoreClaimReceipt, WriteState> {
        let hosted = Hosted {
            owners: owner,
            host: owner,
        };
        feature::claim::execute(&hosted, admitted, command_id, request, payload).await
    }
}

pub(super) mod purchase_recovery {
    use super::{
        AdmittedSession, CommandStatus, Completion, ComposedFreshAdmission, Hosted, ReceiptOutcome,
        feature,
    };
    #[cfg(test)]
    pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_store::gameplay_transport::store::purchase_recovery::*;

    pub(in crate::gameplay_transport) async fn execute(
        owner: &ComposedFreshAdmission<'_, '_, '_>,
        admitted: AdmittedSession,
        command_id: u64,
        command_type: u32,
        payload: &[u8],
        modal: Option<Completion>,
    ) -> ReceiptOutcome<(CommandStatus, Vec<u8>)> {
        let hosted = Hosted {
            owners: owner,
            host: owner,
        };
        feature::purchase_recovery::execute(
            &hosted,
            admitted,
            command_id,
            command_type,
            payload,
            modal,
        )
        .await
    }

    pub(in crate::gameplay_transport) async fn read_execute(
        owner: &ComposedFreshAdmission<'_, '_, '_>,
        admitted: AdmittedSession,
        command_id: u64,
        command_type: u32,
        payload: &[u8],
    ) -> ReceiptOutcome<(CommandStatus, Vec<u8>)> {
        let hosted = Hosted {
            owners: owner,
            host: owner,
        };
        feature::purchase_recovery::read_execute(
            &hosted,
            admitted,
            command_id,
            command_type,
            payload,
        )
        .await
    }
}
