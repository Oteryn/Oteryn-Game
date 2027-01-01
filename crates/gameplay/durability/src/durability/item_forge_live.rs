//! Live Forge adapter. Rules, native item/fee/dust owners and retained outcomes
//! share one session-fenced Type-2 transaction; reservation fixes every random draw.
use super::*;
use crate::domain::forge::ItemTier;
use crate::durability::character_authority::observe_recovery_fence;
use crate::durability::command_replay::{
    CommandReceipt, ReceiptKey, finish_receipt_read, receipt_read_error,
};
use crate::durability::db::{
    DB_PASS_DEADLINE, IssuedSemanticPass, begin_observation_transaction, begin_transaction,
    commit_semantic_read, holder_wait_forbidden, with_issued_receipt_deadline,
};
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::spell_owner_commit::SpellLanePermit;
use oteryn_gameplay_content::content::native_gameplay::NativeGameplayState;
use oteryn_gameplay_items::forge::{
    ForgeAttempt, ForgeItem, ForgeOperation, ForgePlan, ForgeQuote, ForgeRequest, ForgeResources,
    ForgeRuleError,
};
use oteryn_protocol_oteryn::item_forge::{Operation, RefusalReason, Request};
use serde_json::{Value, json};
use tokio::time::Instant as TokioInstant;

#[path = "item_forge_live/actions.rs"]
mod actions;
#[path = "item_forge_live/audit.rs"]
pub(crate) mod audit;
#[path = "item_forge_live/dust_limit.rs"]
mod dust_limit;
#[path = "item_forge_live/inventory.rs"]
mod inventory;
#[path = "item_forge_live/preview.rs"]
pub(super) mod preview;
#[path = "item_forge_live/storage.rs"]
mod storage;
#[cfg(test)]
#[path = "item_forge_live/tests.rs"]
mod tests;

/// A terminal Forge result keeps the legacy JSON alongside the negotiated refusal.
pub struct ForgeReply {
    pub payload: Value,
    pub refusal: Option<RefusalReason>,
}

/// Proven outcomes of recovering an issued Forge command.
pub enum ForgeRecovery {
    Reply(ForgeReply),
    Prepared,
}

enum IssuedForgeReceipt {
    Reply(ForgeReply),
    Prepared(Box<storage::Reservation>),
}

impl From<Value> for ForgeReply {
    fn from(payload: Value) -> Self {
        Self {
            payload,
            refusal: None,
        }
    }
}

fn reply(receipt: &ForgeDustLimitReceipt) -> Value {
    json!({"operation":"dust_limit",
        "succeeded":receipt.disposition==ForgeDustLimitDisposition::Raised,
        "result":receipt.entry.map(|entry| json!({"dust":entry.after.balance(),"dust_limit":entry.after.limit().get()}))})
}

async fn retained_reply(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    fence: CurrentCharacterItemFence,
    command: CommandRef,
    request: Request,
    intent: &[u8],
) -> LimitResult<Option<ForgeReply>> {
    storage::check_command(tx, fence, command, intent).await?;
    if let Some(reply) = storage::read_reply(tx, fence, request.occurrence, intent).await? {
        return Ok(Some(reply));
    }
    // Retain pre-P18 DustLimit receipts under the same occurrence namespace.
    if let Some(frozen) =
        load_dust_limit_reservation(tx, fence.character_id, request.occurrence).await?
    {
        if request.operation != Operation::DustLimit {
            return Err(ForgeDustLimitError::ConflictingOccurrence);
        }
        if load_dust_limit_receipt(tx, &frozen).await?.is_some() {
            return Err(ForgeDustLimitError::AuthorityRejected);
        }
    }
    Ok(None)
}

// Holder return can fail after COMMIT. Apply this only after issuance so
// checkout failures still produce a known Busy refusal.
fn issued_write_error(error: DurabilityError) -> DurabilityError {
    match error {
        DurabilityError::RootTaskFailed | DurabilityError::InvalidStoredState => {
            DurabilityError::CommitOutcomeUnknown
        }
        error => error,
    }
}

#[cfg(feature = "test-support")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ForgeCommitPhase {
    History,
    Reservation,
    Effects,
}

#[cfg(feature = "test-support")]
tokio::task_local! {
    static FORGE_COMMIT_FAULT: std::cell::Cell<(Option<ForgeCommitPhase>, bool)>;
    static FORGE_COMMITTED: std::cell::Cell<Option<tokio::sync::oneshot::Sender<tokio::time::Instant>>>;
    static FORGE_RESERVATION_COMMIT_LOSS: std::sync::Arc<std::sync::atomic::AtomicBool>;
}

#[cfg(feature = "test-support")]
async fn after_forge_commit(phase: ForgeCommitPhase) -> NativeResult<()> {
    if FORGE_COMMIT_FAULT.try_with(|state| {
        let (armed, fail_read) = state.get();
        if armed == Some(phase) {
            state.set((None, fail_read));
            true
        } else {
            false
        }
    }) == Ok(true)
    {
        if let Ok(Some(committed)) = FORGE_COMMITTED.try_with(std::cell::Cell::take) {
            // A live command waits its turn for the holder and carries no holder deadline.
            // One second is its whole window, so the acknowledgement is late in either route.
            let cutoff = crate::durability::db::holder_deadline()
                .unwrap_or_else(|| tokio::time::Instant::now() + std::time::Duration::from_secs(1));
            let _ = committed.send(cutoff);
            tokio::time::sleep_until(cutoff).await;
        }
        return Err(DurabilityError::CommitOutcomeUnknown);
    }
    Ok(())
}

#[cfg(feature = "test-support")]
fn before_forge_receipt_read() -> NativeResult<()> {
    if FORGE_COMMIT_FAULT.try_with(|state| {
        let (armed, fail_read) = state.get();
        if armed.is_none() && fail_read {
            state.set((None, false));
            true
        } else {
            false
        }
    }) == Ok(true)
    {
        return Err(DurabilityError::RootNotReady);
    }
    Ok(())
}

impl DurabilityRoot {
    /// Deliver a lost acknowledgement after a holder-woken route's cutoff.
    #[cfg(feature = "test-support")]
    pub async fn with_late_forge_ack<F: std::future::Future>(
        action: F,
        phase: ForgeCommitPhase,
        committed: tokio::sync::oneshot::Sender<tokio::time::Instant>,
    ) -> (F::Output, bool) {
        let (result, lost, _) = FORGE_COMMITTED
            .scope(
                std::cell::Cell::new(Some(committed)),
                Self::with_forge_receipt_faults(action, phase, false),
            )
            .await;
        (result, lost)
    }

    /// Lose the acknowledgement after a real Forge effects COMMIT.
    #[cfg(feature = "test-support")]
    pub async fn with_lost_forge_commit_ack<F: std::future::Future>(
        action: F,
    ) -> (F::Output, bool) {
        let (result, committed, _) =
            Self::with_forge_receipt_faults(action, ForgeCommitPhase::Effects, false).await;
        (result, committed)
    }

    /// Drop the Forge preparation transaction at its COMMIT boundary.
    #[cfg(feature = "test-support")]
    pub async fn with_forge_reservation_commit_loss<F: std::future::Future>(
        action: F,
    ) -> (F::Output, bool) {
        use std::sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        };

        let armed = Arc::new(AtomicBool::new(true));
        let result = FORGE_RESERVATION_COMMIT_LOSS
            .scope(armed.clone(), action)
            .await;
        (result, !armed.load(Ordering::Acquire))
    }

    /// Report which post-COMMIT acknowledgement and receipt faults were reached.
    #[cfg(feature = "test-support")]
    pub async fn with_forge_receipt_faults<F: std::future::Future>(
        action: F,
        phase: ForgeCommitPhase,
        fail_first_receipt_read: bool,
    ) -> (F::Output, bool, bool) {
        FORGE_COMMIT_FAULT
            .scope(
                std::cell::Cell::new((Some(phase), fail_first_receipt_read)),
                async {
                    let result = action.await;
                    let (armed, read_fault_pending) = FORGE_COMMIT_FAULT.with(std::cell::Cell::get);
                    (
                        result,
                        armed.is_none(),
                        fail_first_receipt_read && !read_fault_pending,
                    )
                },
            )
            .await
    }

    /// Current dust is read from its balance owner, independently of historical receipts.
    pub async fn read_current_forge_dust(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        command: CommandRef,
    ) -> LimitResult<Value> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| ForgeDustLimitError::AuthorityRejected)?;
        let node = node.clone();
        self.run_look_in_turn(recovery, move |tx| {
            Box::pin(async move {
                if !observe_dust_limit_current(tx, &node, &fence, command).await? {
                    return Ok(Err(ForgeDustLimitError::AuthorityRejected));
                }
                let balance = read_forge_dust(tx, fence.character_id).await?;
                Ok(Ok(json!({
                    "current_dust": balance.balance(),
                    "dust_limit": balance.limit().get(),
                })))
            })
        })
        .await?
    }

    /// The Character's Forge history, newest first. It spends no cooldown or other durable value.
    pub async fn read_forge_history(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        command: CommandRef,
        limit: u8,
    ) -> LimitResult<Value> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| ForgeDustLimitError::AuthorityRejected)?;
        let node = node.clone();
        let mut history_read = None;
        let read = self
            .run_pooled_read_in_turn(
                &mut history_read,
                move |connection, deadline, history_read| {
                    Box::pin(async move {
                        let mut tx = begin_observation_transaction(connection, deadline).await?;
                        observe_recovery_fence(&mut tx, &recovery).await?;
                        if !observe_dust_limit_current(&mut tx, &node, &fence, command).await? {
                            return Ok(Err(ForgeDustLimitError::AuthorityRejected));
                        }
                        *history_read =
                            Some(storage::history(&mut tx, fence.character_id, limit).await?);
                        commit_semantic_read(tx, deadline).await?;
                        #[cfg(feature = "test-support")]
                        after_forge_commit(ForgeCommitPhase::History).await?;
                        Ok(Ok(()))
                    })
                },
            )
            .await;
        if let Some(history) = history_read {
            // The read was authenticated and completed. Losing its read-only
            // transaction acknowledgement cannot change the answer.
            return Ok(history);
        }
        read??;
        Err(DurabilityError::InvalidStoredState.into())
    }

    /// Read the immutable result for the original fence, by command then by occurrence.
    /// The live owner, lease, and recovered database writer may have changed.
    pub(in crate::durability) async fn replay_forge_command(
        &self,
        key: ReceiptKey<'_>,
        fence: CurrentCharacterItemFence,
    ) -> NativeResult<Option<CommandReceipt>> {
        #[cfg(feature = "test-support")]
        before_forge_receipt_read()?;
        let command = key.command;
        let wire = key.payload.to_vec();
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    let receipt = storage::read_command(&mut tx, fence, command, &wire).await?;
                    finish_receipt_read(tx, deadline).await?;
                    Ok(receipt)
                })
            })
            .await
            .map_err(|error| match error {
                DurabilityError::RootNotReady | DurabilityError::RootPassDeadlineExceeded => error,
                _ => receipt_read_error(error),
            })
    }

    async fn read_issued_forge(
        &self,
        key: ReceiptKey<'_>,
        fence: CurrentCharacterItemFence,
    ) -> NativeResult<Option<IssuedForgeReceipt>> {
        #[cfg(feature = "test-support")]
        before_forge_receipt_read()?;
        let request = Request::decode(key.payload).ok_or(DurabilityError::InvalidStoredState)?;
        if request.operation == Operation::QueryHistory
            || key.command_type != oteryn_protocol_oteryn::item_forge::COMMAND_TYPE_ITEM_FORGE
            || key.command.game_session_id() != fence.game_session_id
        {
            return Err(DurabilityError::InvalidStoredState);
        }
        let command = key.command;
        let wire = key.payload.to_vec();
        let deadline = TokioInstant::now() + DB_PASS_DEADLINE;
        let pass = with_issued_receipt_deadline(deadline, self.checkout_forge_receipt_by(deadline))
            .await?;
        pass.run(move |holder, deadline| {
            Box::pin(async move {
                let mut tx = begin_transaction(
                    holder,
                    deadline,
                    Some("BEGIN ISOLATION LEVEL READ COMMITTED"),
                )
                .await?;
                // Serialize with both mutation phases, including a COMMIT still on the wire.
                storage::lock(&mut tx, fence.character_id, request.occurrence).await?;
                let evidence = match storage::read_command(&mut tx, fence, command, &wire).await? {
                    Some(CommandReceipt::Forge(Ok(reply))) => {
                        Some(IssuedForgeReceipt::Reply(reply))
                    }
                    None => match storage::prepared_command_matches(&mut tx, fence, command, &wire)
                        .await?
                    {
                        Some(true) => {
                            let reservation =
                                storage::load(&mut tx, fence.character_id, request.occurrence)
                                    .await?
                                    .ok_or(DurabilityError::InvalidStoredState)?;
                            Some(IssuedForgeReceipt::Prepared(Box::new(reservation)))
                        }
                        Some(false) => return Err(DurabilityError::InvalidStoredState),
                        None => None,
                    },
                    Some(_) => return Err(DurabilityError::InvalidStoredState),
                };
                finish_receipt_read(tx, deadline).await?;
                Ok(evidence)
            })
        })
        .await
    }

    async fn checkout_forge_receipt_by(
        &self,
        deadline: TokioInstant,
    ) -> NativeResult<IssuedSemanticPass> {
        let mut waiter = None;
        loop {
            match self.try_issue_semantic_pass_by(deadline) {
                Err(error) if error.is_holder_unavailable() && !holder_wait_forbidden() => {
                    if waiter.is_none() {
                        waiter = self.holder_waiter_by(deadline);
                        if waiter.is_none() && !self.has_holder_waiter() {
                            return Err(error);
                        }
                    }
                    let now = TokioInstant::now();
                    // The live ticket may have expired. Bound the backoff even
                    // when the holder returns before this wait sees contention.
                    let retry = (now + std::time::Duration::from_millis(50)).min(deadline);
                    if !self.wait_holder_turn(now, retry).await {
                        self.await_ready().await?;
                    }
                }
                result => return result,
            }
        }
    }

    /// Read original command evidence while serializing with its effect COMMIT.
    /// Prepared means the work allowance committed and no effects receipt exists.
    pub async fn recover_issued_item_forge(
        &self,
        key: ReceiptKey<'_>,
        fence: CurrentCharacterItemFence,
    ) -> NativeResult<Option<ForgeRecovery>> {
        Ok(self
            .read_issued_forge(key, fence)
            .await?
            .map(|evidence| match evidence {
                IssuedForgeReceipt::Reply(reply) => ForgeRecovery::Reply(reply),
                IssuedForgeReceipt::Prepared(_) => ForgeRecovery::Prepared,
            }))
    }

    /// The mutation authority is explicit: the caller holds the live spell lane,
    /// while the transaction independently checks session, lease and scope ownership.
    #[allow(clippy::too_many_arguments, clippy::too_many_lines)]
    pub async fn execute_item_forge(
        &self,
        permit: &SpellLanePermit,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        command: CommandRef,
        request: Request,
        resolved_items: Option<ForgeResolvedItems>,
        native: &NativeGameplayState,
        content: &dyn crate::durability::item_loop_move::ItemLoopContent,
    ) -> LimitResult<ForgeReply> {
        let intent = request
            .encode()
            .ok_or(ForgeDustLimitError::InvalidInput)?
            .to_vec();
        if request.operation == Operation::QueryHistory {
            // A look has its own reader and never reserves.
            return Err(ForgeDustLimitError::InvalidInput);
        }
        check_uuid_v7(&request.occurrence).map_err(|_| ForgeDustLimitError::InvalidInput)?;
        let resolved_items = resolved_items.filter(|items| items.first != items.second);
        if let Some(items) = resolved_items {
            if !request.operation.requires_pair() {
                return Err(ForgeDustLimitError::InvalidInput);
            }
            check_uuid_v7(&items.first).map_err(|_| ForgeDustLimitError::InvalidInput)?;
            check_uuid_v7(&items.second).map_err(|_| ForgeDustLimitError::InvalidInput)?;
        }
        permit.check_scope(fence.runtime_scope)?;
        if content.generation_digest() != native.source_digest() {
            return Err(ForgeDustLimitError::MissingActiveContent);
        }
        let recovery = authority
            .record_for(self)
            .map_err(|_| ForgeDustLimitError::AuthorityRejected)?;
        let reserve_node = node.clone();
        let digest = native.source_digest();
        let reserve_intent = intent.clone();
        let reserve_recovery = authority
            .record_for(self)
            .map_err(|_| ForgeDustLimitError::AuthorityRejected)?;
        let prepared = self
            .issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &reserve_recovery).await?;
                    lock_admission_relations(&mut tx).await?;
                    storage::lock(&mut tx, fence.character_id, request.occurrence).await?;
                    lock_dust_limit_cause(&mut tx, fence.character_id, request.occurrence).await?;
                    let Ok((world, channel)) = scope_of(&fence) else {
                        return Ok(Err(ForgeDustLimitError::AuthorityRejected));
                    };
                    if !lock_dust_limit_current(
                        &mut tx,
                        &reserve_node,
                        &fence,
                        command,
                        *world.as_bytes(),
                        *channel.as_bytes(),
                    )
                    .await?
                    {
                        return Ok(Err(ForgeDustLimitError::AuthorityRejected));
                    }
                    match retained_reply(&mut tx, fence, command, request, &reserve_intent).await {
                        Ok(Some(reply)) => {
                            commit_semantic_transaction(tx, deadline).await?;
                            return Ok(Ok(Err(reply)));
                        }
                        Err(error) => return Ok(Err(error)),
                        Ok(None) => {}
                    }
                    let reserved =
                        storage::load(&mut tx, fence.character_id, request.occurrence).await?;
                    if reserved
                        .as_ref()
                        .is_some_and(|row| row.intent != reserve_intent)
                    {
                        return Ok(Err(ForgeDustLimitError::ConflictingOccurrence));
                    }
                    if storage::preparation_blocks_session(
                        &mut tx,
                        fence,
                        request.occurrence,
                        reserved.is_some(),
                    )
                    .await?
                    {
                        return Ok(Err(ForgeDustLimitError::AuthorityRejected));
                    }
                    let reserved = if let Some(reserved) = reserved {
                        reserved
                    } else {
                        let Some(content) = current_dust_limit_content(
                            &mut tx,
                            *world.as_bytes(),
                            *channel.as_bytes(),
                        )
                        .await?
                        else {
                            return Ok(Err(ForgeDustLimitError::MissingActiveContent));
                        };
                        if content != digest {
                            return Ok(Err(ForgeDustLimitError::MissingActiveContent));
                        }
                        storage::insert(
                            &mut tx,
                            fence,
                            request,
                            reserve_intent,
                            resolved_items,
                            content,
                        )
                        .await?
                    };
                    if reserved.world != *world.as_bytes()
                        || reserved.channel != *channel.as_bytes()
                    {
                        return Ok(Err(ForgeDustLimitError::AuthorityRejected));
                    }
                    match storage::prepared_command_matches(
                        &mut tx,
                        fence,
                        command,
                        &reserved.intent,
                    )
                    .await?
                    {
                        Some(false) => return Ok(Err(ForgeDustLimitError::ConflictingOccurrence)),
                        Some(true) => {}
                        None => {
                            if !storage::charge_attempt(&mut tx, &reserved).await? {
                                return Ok(Err(ForgeDustLimitError::CapacityExceeded));
                            }
                            storage::record_prepared_command(
                                &mut tx,
                                fence,
                                command,
                                request.occurrence,
                            )
                            .await?;
                        }
                    }
                    let commit = commit_semantic_transaction(tx, deadline);
                    #[cfg(feature = "test-support")]
                    let commit = async {
                        if let Ok(armed) = FORGE_RESERVATION_COMMIT_LOSS.try_with(Clone::clone) {
                            super::super::db::with_commit_transport_loss(armed, commit).await
                        } else {
                            commit.await
                        }
                    };
                    commit.await?;
                    #[cfg(feature = "test-support")]
                    after_forge_commit(ForgeCommitPhase::Reservation).await?;
                    Ok(Ok(Ok(reserved)))
                })
            })
            .await
            .map_err(issued_write_error);
        let reserved = match prepared {
            Ok(Ok(Ok(reserved))) => reserved,
            Ok(Ok(Err(reply))) => return Ok(reply),
            Ok(Err(refusal)) => return Err(refusal),
            Err(DurabilityError::CommitOutcomeUnknown) => {
                // The unknown COMMIT retired its pass, and a spell-lane caller may
                // not wait for the root to restore the holder. That caller reads the
                // receipt after it releases the lane.
                if holder_wait_forbidden() {
                    return Err(DurabilityError::CommitOutcomeUnknown.into());
                }
                let key = ReceiptKey {
                    command,
                    command_type: oteryn_protocol_oteryn::item_forge::COMMAND_TYPE_ITEM_FORGE,
                    payload: &intent,
                };
                match self.read_issued_forge(key, fence).await {
                    Ok(Some(IssuedForgeReceipt::Prepared(reservation))) => *reservation,
                    Ok(Some(IssuedForgeReceipt::Reply(reply))) => return Ok(reply),
                    _ => return Err(DurabilityError::CommitOutcomeUnknown.into()),
                }
            }
            Err(error) => return Err(error.into()),
        };
        let node = node.clone();
        let mut context = (native, content);
        self.issue_semantic_pass_in_turn()
            .await?
            .run_with_context(&mut context, move |holder, deadline, context| {
                Box::pin(async move {
                    let (native, content) = *context;
                    let mut tx = begin_type2_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    lock_admission_relations(&mut tx).await?;
                    storage::lock(&mut tx, fence.character_id, request.occurrence).await?;
                    lock_dust_limit_cause(&mut tx, fence.character_id, request.occurrence).await?;
                    let Ok((world, channel)) = scope_of(&fence) else {
                        return Ok(Err(ForgeDustLimitError::AuthorityRejected));
                    };
                    if !lock_dust_limit_current(
                        &mut tx,
                        &node,
                        &fence,
                        command,
                        *world.as_bytes(),
                        *channel.as_bytes(),
                    )
                    .await?
                    {
                        return Ok(Err(ForgeDustLimitError::AuthorityRejected));
                    }
                    match retained_reply(&mut tx, fence, command, request, &intent).await {
                        Ok(Some(reply)) => {
                            tx.commit(deadline).await?;
                            return Ok(Ok(reply));
                        }
                        Err(error) => return Ok(Err(error)),
                        Ok(None) => {}
                    }
                    if reserved.world != *world.as_bytes()
                        || reserved.channel != *channel.as_bytes()
                    {
                        return Ok(Err(ForgeDustLimitError::AuthorityRejected));
                    }
                    let active =
                        current_dust_limit_content(&mut tx, *world.as_bytes(), *channel.as_bytes())
                            .await?;
                    let reason = if active != Some(reserved.content)
                        || native.source_digest() != reserved.content
                        || reserved.ruleset != storage::ruleset(request.operation)
                        || reserved.simulation_revision
                            != oteryn_simulation_determinism::active_profile()
                                .revision()
                                .get()
                    {
                        Some((RefusalReason::SessionStale, "REVISION_CHANGED"))
                    } else if reserved.exhausted {
                        Some((RefusalReason::Busy, "COOLDOWN"))
                    } else if request.operation.requires_pair() && reserved.resolved_items.is_none()
                    {
                        let refusal = if request.first_item == request.second_item {
                            RefusalReason::ItemsNotMatching
                        } else {
                            RefusalReason::InvalidItemHandle
                        };
                        Some((refusal, "INVALID_ITEM_HANDLE"))
                    } else {
                        None
                    };
                    let result = if let Some((reason, legacy)) = reason {
                        let reply = actions::refused(request, (reason, legacy));
                        actions::record(&mut tx, fence, command, request, &reserved, &reply, None)
                            .await?;
                        reply
                    } else if request.operation == Operation::DustLimit {
                        dust_limit::apply(&mut tx, fence, command, request, &reserved).await?
                    } else {
                        let planned = match inventory::read(&mut tx, fence, native, true).await? {
                            Some(inventory) => {
                                match actions::plan(
                                    &mut tx, fence, request, &reserved, native, &inventory, content,
                                )
                                .await?
                                {
                                    Ok(effects) => {
                                        sqlx::query("SAVEPOINT forge_effects")
                                            .execute(&mut **tx)
                                            .await?;
                                        actions::record(
                                            &mut tx,
                                            fence,
                                            command,
                                            request,
                                            &reserved,
                                            &effects.reply,
                                            Some(&effects),
                                        )
                                        .await?;
                                        match actions::apply(
                                            &mut tx, fence, command, request, &reserved, native,
                                            &inventory, content, &effects,
                                        )
                                        .await?
                                        {
                                            Ok(()) => {
                                                sqlx::query("RELEASE SAVEPOINT forge_effects")
                                                    .execute(&mut **tx)
                                                    .await?;
                                                Ok(effects.reply)
                                            }
                                            Err(reason) => {
                                                sqlx::query("ROLLBACK TO SAVEPOINT forge_effects")
                                                    .execute(&mut **tx)
                                                    .await?;
                                                sqlx::query("RELEASE SAVEPOINT forge_effects")
                                                    .execute(&mut **tx)
                                                    .await?;
                                                Err(reason)
                                            }
                                        }
                                    }
                                    Err(reason) => Err(reason),
                                }
                            }
                            None => Err((RefusalReason::InvalidItemHandle, "WRONG_ITEMS")),
                        };
                        match planned {
                            Ok(reply) => reply,
                            Err((reason, legacy)) => {
                                let reply = actions::refused(request, (reason, legacy));
                                actions::record(
                                    &mut tx, fence, command, request, &reserved, &reply, None,
                                )
                                .await?;
                                reply
                            }
                        }
                    };
                    tx.commit(deadline).await?;
                    #[cfg(feature = "test-support")]
                    after_forge_commit(ForgeCommitPhase::Effects).await?;
                    Ok(Ok(result))
                })
            })
            .await
            .map_err(issued_write_error)?
    }
}
