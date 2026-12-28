//! Core part of `gameplay_transport::item_use::drome_cube`, moved unchanged from `oteryn-gameplay-dispatch`.

pub mod gate;
pub mod ports;
#[cfg(any(test, feature = "test-support"))]
pub mod test_faults;

use crate::durability::DurabilityError;
use crate::durability::item_loop_move::ItemLoopContent;
use crate::durability::item_use::ItemUseError;
use crate::durability::item_use::ItemUseFlaskPlan;
use crate::durability::item_use::ItemUseKind;
use crate::durability::item_use::ItemUseRequest;
use crate::durability::item_use::drome_cube::DromeCubeError;
use crate::foundation::CommandId;
use crate::foundation::CommandRef;
use crate::foundation::ExactActorRef;
use crate::foundation::GameSessionId;
use crate::gameplay_transport::AdmissionOwners;
use crate::gameplay_transport::AdmissionRetryBudget;
use crate::gameplay_transport::connection::UseCommand;
use crate::gameplay_transport::connection::UseOutcome;
use crate::gameplay_transport::connection::reject_unavailable_use;
use crate::gameplay_transport::item_ref_admission::pinned_index;
pub use gate::PendingCubeUse;
use oteryn_gameplay_items::drome_cube::reward;
use oteryn_gameplay_items::drome_cube::reward_index;
use oteryn_protocol_oteryn::world_object::UseDisposition;
use sha2::Digest;
use sha2::Sha256;

impl AdmissionOwners<'_, '_, '_> {
    pub async fn recover_drome_use(
        &self,
        actor: ExactActorRef,
        fence: crate::durability::item_transfer::CurrentCharacterItemFence,
        reference: CommandRef,
        wire: &[u8],
        canonical_cube_wire: &[u8],
    ) -> Option<UseDisposition> {
        let command = UseCommand {
            game_session_id: reference.game_session_id(),
            command_id: reference.command_id().get(),
            item_fence: Some(fence),
        };
        let binding = Sha256::digest(canonical_cube_wire).into();
        if self
            .root
            .read_kooldown_aid_receipt(self.character, fence, reference, wire.to_vec())
            .await
            .ok()?
        {
            let runtime = self.runtime.lock().await;
            let mut states = self.states.spell_states.lock().await;
            if let Some(gate) = states
                .item_uses
                .gate(&runtime, actor, command.game_session_id)
            {
                gate.recover_kooldown_aid(command.command_id, wire);
            }
            return Some(UseDisposition::Committed);
        }
        let receipt = self
            .root
            .read_drome_cube_receipt(self.character, fence, reference, binding)
            .await
            .ok()?;
        let disposition = if receipt.is_some() {
            UseDisposition::Committed
        } else {
            UseDisposition::Rejected
        };
        if self.finish_cube(actor, command, disposition).await
            && let Some(receipt) = receipt
        {
            self.cube_notice(command.game_session_id, receipt.reward_index);
        }
        Some(disposition)
    }

    pub async fn finish_cube(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        disposition: UseDisposition,
    ) -> bool {
        let runtime = self.runtime.lock().await;
        let mut states = self.states.spell_states.lock().await;
        states
            .item_uses
            .gate(&runtime, actor, command.game_session_id)
            .is_some_and(|gate| gate.finish_cube(command.command_id, disposition))
    }

    pub fn cube_notice(&self, session: GameSessionId, index: u8) {
        use crate::content::ReferenceItemField::Known;
        let Some(kind) = reward(index) else { return };
        let Some(native) = self
            .active_generation
            .and_then(crate::content::ActiveGeneration::native_gameplay)
        else {
            return;
        };
        let Some(revision) = native
            .item_index()
            .and_then(|index| index.revision(kind.production_key()))
        else {
            return;
        };
        if let Some(policy) = native.item_policy(kind.production_key(), revision)
            && let Known(presentation) = &policy.record().semantics.presentation
            && let Known(name) = &presentation.name
        {
            let text = format!("You have received a {name}!");
            if text.len() <= 255 {
                self.states.tutorial_sessions.notice(
                    session,
                    oteryn_protocol_oteryn::tutorial_notices::TutorialNotice::StatusText(text),
                );
            }
        }
    }
}

pub async fn retry_cube_read<T, Fut>(
    budget: &AdmissionRetryBudget<'_>,
    stage: &'static str,
    mut read: impl FnMut() -> Fut,
) -> Result<T, ItemUseError>
where
    Fut: std::future::Future<Output = Result<T, ItemUseError>>,
{
    budget
        .retry_durability(stage, || {
            let attempt = read();
            async move {
                match attempt.await {
                    Err(ItemUseError::Unavailable(error)) => Err(error),
                    result => Ok(result),
                }
            }
        })
        .await?
}

impl AdmissionOwners<'_, '_, '_> {
    // A failed preflight can settle a fresh USE. A retained attempt for this
    // command still needs its receipt before the ingress ledger can settle it.
    pub async fn drome_preflight_unavailable(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
    ) -> Result<Option<UseOutcome>, ()> {
        let runtime = self.runtime.lock().await;
        let mut states = self.states.spell_states.lock().await;
        if command.item_fence.is_some_and(|fence| {
            !states.current_cooldown_transport(
                actor,
                command.game_session_id,
                fence.connection_generation.get(),
            )
        }) {
            return Err(());
        }
        let gate = states
            .item_uses
            .gate(&runtime, actor, command.game_session_id)
            .ok_or(())?;
        if let Some(pending) = &gate.cube_pending
            && pending.request.command_id == command.command_id
        {
            return Err(());
        }
        if gate.last.is_some_and(|(id, _)| id >= command.command_id) {
            return Err(());
        }
        Ok(Some(reject_unavailable_use()))
    }

    /// The same retained request still needs its live settlement after the
    /// shared probe has proven the durable Kooldown Aid activation.
    pub async fn pending_kooldown_aid(&self, actor: ExactActorRef, reference: CommandRef) -> bool {
        let runtime = self.runtime.lock().await;
        let mut states = self.states.spell_states.lock().await;
        states
            .item_uses
            .gate(&runtime, actor, reference.game_session_id())
            .and_then(|gate| gate.cube_pending.as_ref())
            .is_some_and(|pending| {
                pending.request.command_id == reference.command_id().get()
                    && pending.concoction_wire.is_some()
            })
    }

    pub async fn cube_actor_live(&self, actor: ExactActorRef, session: GameSessionId) -> bool {
        let runtime = self.runtime.lock().await;
        let states = self.states.spell_states.lock().await;
        runtime.owner_fence().is_ok()
            && runtime
                .player_control_facts(actor, session)
                .is_ok_and(|facts| facts.control_loss.is_none())
            && !states.is_dead(actor)
            && states.spell_idle(&runtime, actor, session)
            && pinned_index(&runtime, self.active_generation).is_some()
    }

    pub async fn mark_cube_unknown(&self, actor: ExactActorRef, command: UseCommand) {
        let runtime = self.runtime.lock().await;
        let mut states = self.states.spell_states.lock().await;
        if let Some(gate) = states
            .item_uses
            .gate(&runtime, actor, command.game_session_id)
        {
            gate.mark_cube_unknown(command.command_id);
        }
    }
}

pub fn refusal(error: &DromeCubeError) -> UseDisposition {
    match error {
        DromeCubeError::Capacity => UseDisposition::Full,
        DromeCubeError::ItemUse(ItemUseError::StaleState) => UseDisposition::StaleState,
        _ => UseDisposition::Rejected,
    }
}

pub fn item_use_commit_unknown(error: &ItemUseError) -> bool {
    // The holder return can fail after the transaction has acknowledged COMMIT.
    matches!(
        error,
        ItemUseError::Unavailable(
            DurabilityError::CommitOutcomeUnknown
                | DurabilityError::RootPassDeadlineExceeded
                | DurabilityError::RootTaskFailed
                | DurabilityError::InvalidStoredState
        )
    )
}

impl AdmissionOwners<'_, '_, '_> {
    /// Called only while holding the existing spell/item lane. A retained request is
    /// revalidated by the current fenced writer, even after a connection replacement.
    pub async fn commit_cube_attempt(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        request: &ItemUseRequest,
        content: &dyn ItemLoopContent,
        budget: &AdmissionRetryBudget<'_>,
    ) -> Result<UseDisposition, ()> {
        let fence = command.item_fence.ok_or(())?;
        let ItemUseKind::DromeCube { wire_binding } = request.kind else {
            return Err(());
        };
        let index = reward_index(
            request.source_item_instance_id,
            request.source_quantity_before,
        )
        .ok_or(())?;
        let command_ref = CommandRef::new(
            command.game_session_id,
            CommandId::new(command.command_id).map_err(|_| ())?,
        );
        let written = budget
            .retry_durability("drome_cube_commit", || async {
                match self
                    .root
                    .commit_drome_cube(self.character, self.holder, fence, request.clone(), content)
                    .await
                {
                    Err(DromeCubeError::ItemUse(ItemUseError::Unavailable(error))) => Err(error),
                    result => Ok(result),
                }
            })
            .await
            .unwrap_or_else(|error| Err(error.into()));
        #[cfg(any(test, feature = "test-support"))]
        if matches!(
            &written,
            Ok(crate::durability::item_use::ItemUseOutcome::Written { .. })
        ) && test_faults::take_lost_ack()
        {
            // The storage acknowledgement is lost: keep the PREPARE and both reservations.
            self.mark_cube_unknown(actor, command).await;
            return Err(());
        }
        let disposition = match written {
            Ok(_) => UseDisposition::Committed,
            Err(error) => {
                match retry_cube_read(budget, "drome_cube_reconcile", || async {
                    self.root
                        .read_drome_cube_receipt(self.character, fence, command_ref, wire_binding)
                        .await
                })
                .await
                {
                    Ok(Some(_)) => UseDisposition::Committed,
                    _ if matches!(error, DromeCubeError::ItemUse(ref error) if item_use_commit_unknown(error)) =>
                    {
                        // No visible row after an unknown COMMIT does not prove rollback.
                        self.mark_cube_unknown(actor, command).await;
                        return Err(());
                    }
                    _ => refusal(&error),
                }
            }
        };
        if self.finish_cube(actor, command, disposition).await
            && disposition == UseDisposition::Committed
        {
            self.cube_notice(command.game_session_id, index);
        }
        Ok(disposition)
    }
}
