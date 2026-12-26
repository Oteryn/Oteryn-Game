//! Depot search composition: retrieval withdraws a supply-stash balance, or moves the
//! depot and Inbox items through the item-loop batch owner.
use super::item_ref_admission::NativeItemWeights;
use super::{ComposedFreshAdmission, connection::AdmittedSession};
use crate::durability::{DurabilityError, character_stash::StashRequest};
use crate::durability::command_replay::{CommandReceipt, ReceiptKey};
use crate::durability::item_loop_move::{DepotSearchReceipt, DepotSearchRetrieval};
use crate::foundation::{CommandId, CommandRef};
use oteryn_protocol_oteryn::depot_search::{
    CAPABILITY_DEPOT_SEARCH_LOCATIONS_V1, Outcome, Reply, Request, SearchResult, TierCount,
};
use oteryn_protocol_oteryn::stash::{StashAction, StashIntent, StashOutcome};

pub(super) fn offer_locations(
    offers: &[super::capabilities::OfferedCapability],
    available: bool,
) -> Vec<super::capabilities::OfferedCapability> {
    offers
        .iter()
        .copied()
        .filter(|offer| available || offer.id != CAPABILITY_DEPOT_SEARCH_LOCATIONS_V1)
        .collect()
}

fn retrieval_amount(available: u32, all: bool) -> Option<u32> {
    (available > 0).then_some(if all { available } else { 1 })
}

macro_rules! authority_methods {
    () => {
        fn depot_search_locations_available(&self) -> bool {
            false
        }

        fn depot_search_command(
            &self,
            _actor: $crate::foundation::ExactActorRef,
            _admitted: $crate::gameplay_transport::connection::AdmittedSession,
            _command: u64,
            _request: oteryn_protocol_oteryn::depot_search::Request,
        ) -> impl std::future::Future<Output = oteryn_protocol_oteryn::depot_search::Reply> {
            async { $crate::gameplay_transport::depot_search::rejected() }
        }

        fn depot_search_on_wire(
            &self,
            actor: $crate::foundation::ExactActorRef,
            admitted: $crate::gameplay_transport::connection::AdmittedSession,
            command: u64,
            request: oteryn_protocol_oteryn::depot_search::Request,
            _wire: &[u8],
        ) -> impl std::future::Future<
            Output = Result<oteryn_protocol_oteryn::depot_search::Reply, $crate::durability::DurabilityError>,
        > {
            async move { Ok(self.depot_search_command(actor, admitted, command, request).await) }
        }
    };
}
pub(super) use authority_methods;

macro_rules! composed_methods {
    () => {
        fn depot_search_locations_available(&self) -> bool {
            self.bundle_map().is_some()
        }

        async fn depot_search_command(
            &self,
            actor: $crate::foundation::ExactActorRef,
            admitted: $crate::gameplay_transport::connection::AdmittedSession,
            command: u64,
            request: oteryn_protocol_oteryn::depot_search::Request,
        ) -> oteryn_protocol_oteryn::depot_search::Reply {
            depot_search::execute(self, actor, admitted, command, request, None)
                .await
                .unwrap_or_else(|_| depot_search::rejected())
        }

        async fn depot_search_on_wire(
            &self,
            actor: $crate::foundation::ExactActorRef,
            admitted: $crate::gameplay_transport::connection::AdmittedSession,
            command: u64,
            request: oteryn_protocol_oteryn::depot_search::Request,
            wire: &[u8],
        ) -> Result<oteryn_protocol_oteryn::depot_search::Reply, crate::durability::DurabilityError> {
            depot_search::execute(self, actor, admitted, command, request, Some(wire)).await
        }
    };
}
pub(super) use composed_methods;

pub(super) fn rejected() -> Reply {
    Reply { outcome: Outcome::Rejected, retrieved: 0, results: Vec::new() }
}

fn retrieval_reply(outcome: Outcome, retrieved: u32) -> Reply {
    Reply { outcome, retrieved, results: Vec::new() }
}

fn custody_retrieval(retrieval: DepotSearchRetrieval) -> Reply {
    match retrieval {
        DepotSearchRetrieval::Retrieved(0) => retrieval_reply(Outcome::NoRoom, 0),
        DepotSearchRetrieval::Retrieved(amount) => retrieval_reply(Outcome::Retrieved, amount),
        DepotSearchRetrieval::NotFound => retrieval_reply(Outcome::NotFound, 0),
    }
}

pub(super) async fn recover_retrieval(
    root: &crate::durability::DurabilityRoot,
    key: ReceiptKey<'_>,
    fence: crate::durability::item_transfer::CurrentCharacterItemFence,
) -> Result<Option<Vec<u8>>, DurabilityError> {
    let reply = match root.probe_stash_receipt(key, fence).await? {
        Some(CommandReceipt::DepotStash(outcome, amount)) => stash_retrieval(outcome, amount),
        None => {
            let Some(retrieval) = root.probe_depot_search_retrieval(key, fence).await? else {
                return Ok(None);
            };
            custody_retrieval(retrieval)
        }
        Some(_) => return Err(DurabilityError::InvalidStoredState),
    };
    Ok(Some(oteryn_protocol_oteryn::depot_search::encode_reply(&reply)
        .map_err(|_| DurabilityError::InvalidStoredState)?))
}

/// The reply of a command 182 read under its locks. An absent receipt is the owner's
/// proof that the retrieval moved nothing.
pub(super) fn settled_reply(receipt: Option<DepotSearchReceipt>) -> Reply {
    match receipt {
        Some(DepotSearchReceipt::Stash(outcome, amount)) => stash_retrieval(outcome, amount),
        Some(DepotSearchReceipt::Custody(retrieval)) => custody_retrieval(retrieval),
        None => rejected(),
    }
}

fn stash_retrieval(outcome: StashOutcome, amount: u32) -> Reply {
    match outcome {
        StashOutcome::Committed => retrieval_reply(Outcome::Retrieved, amount),
        StashOutcome::NoRoom | StashOutcome::NoBackpack | StashOutcome::Overweight => {
            retrieval_reply(Outcome::NoRoom, 0)
        }
        _ => rejected(),
    }
}

/// An error is the failure of a read made before any write ([`failed_read`]), or a retrieval
/// whose commit has an unknown result. Every other failed retrieval is a rejection.
pub(super) async fn execute(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: crate::foundation::ExactActorRef,
    admitted: AdmittedSession,
    command: u64,
    request: Request,
    wire: Option<&[u8]>,
) -> Result<Reply, DurabilityError> {
    let Some(fence) = admitted.item_fence else {
        return Ok(rejected());
    };
    let current = match super::FreshAdmissionStore::from_root(owner.root.clone())
        .current_session_at(admitted.game_session_id)
        .await
    {
        Ok(value) => value.0,
        Err(error) => return Err(failed_read(error)),
    };
    if current.session_state() != super::GameSessionState::Active
        || super::item_fence_of(current) != Some(fence)
    {
        return Ok(rejected());
    }
    let _permit = Box::pin(owner.queued_spell_lane())
        .await
        .map_err(failed_read)?;
    let locker_access = async || {
        let mut runtime = owner.runtime.lock().await;
        let states = owner.states.spell_states.lock().await;
        runtime
            .player_control_facts(actor, admitted.game_session_id)
            .is_ok_and(|facts| facts.control_loss.is_none())
            && super::equipment_move::native_for_move(
                &runtime,
                owner.active_generation,
                states.is_dead(actor),
                states.has_pending_spell_commit(actor, admitted.game_session_id),
            )
            .is_some()
            && super::bundle_map_position(&mut runtime, owner.movement_cells(), actor)
                .as_ref()
                .and_then(super::depot::locker)
                .is_some()
    };
    if !locker_access().await {
        return Ok(rejected());
    }
    if let Request::Retrieve { client_id, all } = request {
        let Ok(command_id) = CommandId::new(command) else {
            return Ok(rejected());
        };
        let reference = CommandRef::new(admitted.game_session_id, command_id);
        // A committed withdrawal can exhaust the stash and leave only depot stock.
        // Resolve its original receipt before choosing the current custody owner.
        if let Some(payload) = wire {
            let key = ReceiptKey {
                command: reference,
                command_type: oteryn_protocol_oteryn::depot_search::COMMAND_TYPE_DEPOT_SEARCH,
                payload,
            };
            match super::AdmissionRetryBudget::for_command(owner.root)
                .retry_command_guard(async || owner.root.probe_stash_receipt(key, fence).await)
                .await
                .map_err(failed_read)?
            {
                Some(CommandReceipt::DepotStash(outcome, amount)) => {
                    return Ok(stash_retrieval(outcome, amount));
                }
                Some(_) => return Ok(rejected()),
                None => {}
            }
        }
        let Some(native) = owner.active_generation.and_then(|g| g.native_gameplay()) else {
            return Ok(rejected());
        };
        // Supply-stash value remains owned by `stash_conversion`: depot search only
        // resolves the server-issued row and selects one unit or the complete balance.
        // This is intentionally one balance/revision, so the operation keeps the
        // stash owner's immutable replay receipt and all-or-nothing capacity checks.
        let key = format!("oteryn:item.tibia.i{client_id}");
        let row = owner
            .root
            .read_stash_definition(owner.character, fence.character_id, &key)
            .await;
        if !locker_access().await {
            return Ok(rejected());
        }
        let row = match row {
            Ok(Some(row)) => row,
            // Without a stash balance, retrieval moves the depot and Inbox items, nested
            // entries included, as one batch of conserved item-loop moves.
            Ok(None) => {
                let retrieval = async { match wire {
                    Some(wire) => owner.root.commit_depot_search_wire_retrieval(
                        &_permit, owner.character, owner.holder, fence,
                        reference,
                        &NativeItemWeights(native).for_admission(owner), client_id, all, wire,
                    ).await,
                    None => owner.root.commit_depot_search_retrieval(
                        &_permit, owner.character, owner.holder, fence,
                        reference,
                        &NativeItemWeights(native).for_admission(owner), client_id, all,
                    ).await,
                } };
                #[cfg(test)]
                let retrieval = super::stash::commit_fault::observe(command, retrieval);
                return match retrieval.await {
                    Ok(Ok(retrieval)) => Ok(custody_retrieval(retrieval)),
                    Err(error @ (DurabilityError::CommitOutcomeUnknown
                        | DurabilityError::CommitTransactionTimeout)) => Err(error),
                    _ => Ok(rejected()),
                };
            }
            Err(error) => return Err(failed_read(error)),
        };
        let Some(amount) = retrieval_amount(row.quantity, all) else {
            return Ok(rejected());
        };
        let weights = NativeItemWeights(native).for_admission(owner);
        let conversion = owner
            .root
            .stash_conversion(
                &_permit,
                owner.character,
                owner.holder,
                fence,
                StashRequest {
                    command: reference,
                    intent: StashIntent {
                        action: StashAction::Withdraw {
                            row: row.handle,
                            amount,
                        },
                        page: 0,
                    },
                    wire: wire.map(|wire| (
                        oteryn_protocol_oteryn::depot_search::COMMAND_TYPE_DEPOT_SEARCH, wire.to_vec(),
                    )),
                    source: None,
                    row_open: true,
                    access_refusal: None,
                },
                native,
                &weights,
            );
        #[cfg(test)]
        let conversion = super::stash::commit_fault::observe(command, conversion);
        return match conversion.await {
            Ok(receipt) => Ok(stash_retrieval(receipt.outcome, amount)),
            Err(error @ (DurabilityError::CommitOutcomeUnknown
                        | DurabilityError::CommitTransactionTimeout)) => Err(error),
            Err(_) => Ok(rejected()),
        };
    }
    let (client_id, tier, after) = match request {
        Request::Open { after } => (None, None, after),
        Request::Search { client_id } => (Some(client_id), None, 0),
        Request::Detail { client_id, tier } => (Some(client_id), Some(tier), 0),
        Request::Retrieve { .. } => return Ok(rejected()),
    };
    let result = if let Request::Search { client_id } = request {
        owner
            .root
            .read_depot_search(owner.character, fence.character_id, client_id)
            .await
            .map(|row| row.into_iter().collect())
    } else {
        let locations_requested = tier.is_some()
            && admitted
                .continuity
                .selected_capabilities
                .contains(CAPABILITY_DEPOT_SEARCH_LOCATIONS_V1);
        owner
            .root
            .read_depot_holdings(
                owner.character,
                fence.character_id,
                client_id,
                tier,
                after,
                locations_requested,
            )
            .await
    };
    let current = match super::FreshAdmissionStore::from_root(owner.root.clone())
        .current_session_at(admitted.game_session_id)
        .await
    {
        Ok(value) => value.0,
        Err(error) => return Err(failed_read(error)),
    };
    if current.session_state() != super::GameSessionState::Active
        || super::item_fence_of(current) != Some(fence)
        || owner
            .runtime
            .lock()
            .await
            .player_control_facts(actor, admitted.game_session_id)
            .is_err()
    {
        return Ok(rejected());
    }
    Ok(match result {
        Ok(mut results) => {
            let outcome = if matches!(request, Request::Open { .. }) {
                if results.len() > oteryn_protocol_oteryn::depot_search::MAX_RESULTS {
                    results.truncate(oteryn_protocol_oteryn::depot_search::MAX_RESULTS);
                    Outcome::More
                } else {
                    Outcome::Listed
                }
            } else if let Request::Detail { client_id, tier } = request {
                if results.is_empty() {
                    results.push(SearchResult {
                        client_id,
                        depot: 0,
                        stash: 0,
                        inbox: 0,
                        locations: Vec::new(),
                        locations_truncated: false,
                        tiers: vec![TierCount { tier, count: 0 }],
                    });
                }
                Outcome::Detailed
            } else if results.is_empty() {
                Outcome::NotFound
            } else {
                Outcome::Found
            };
            Reply {
                outcome,
                retrieved: 0,
                results,
            }
        }
        Err(error) => return Err(failed_read(error)),
    })
}

/// The error of a read made before the command wrote anything. A read that ended at its own
/// COMMIT stored nothing either, so it must not look like a retrieval whose result is unknown.
fn failed_read(error: DurabilityError) -> DurabilityError {
    match error {
        DurabilityError::CommitOutcomeUnknown | DurabilityError::CommitTransactionTimeout => {
            DurabilityError::RootPassDeadlineExceeded
        }
        error => error,
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::retrieval_amount;

    #[test]
    fn retrieval_selects_one_or_the_complete_balance() {
        assert_eq!(retrieval_amount(62, false), Some(1));
        assert_eq!(retrieval_amount(62, true), Some(62));
        assert_eq!(retrieval_amount(0, true), None);
    }
}
