//! Crystal movement scripts on the committed production paced-movement path.
//!
//! Donor values are from Crystal `data/scripts/movements/swimming.lua` lines 1-3, 20-37 and
//! 46-53, `trap.lua` lines 1-8, 23-44 and 59-69, `yellow_pillow.lua` lines 3-10,
//! `bath_tub.lua` lines 3-17,25-33 and `snow.lua` lines 3-23 at `201189f8`.
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::durability::{CheckoutOutcome, CheckoutResult, HolderBusy};
use crate::foundation::{ExactActorRef, GameSessionId, GameSessionState};
use crate::gameplay_transport::host::{
    AdmissionRefusal, AdmissionRetryBudget, SnowDeparture, command_movement_policy, item_fence_of,
    movement_policy_outcome, operator_event, report_checkout_failure, spell_item_durability_error,
    without_holder_wait,
};

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static SPECIAL_MOVEMENT_POLICY_CHECKOUT: std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
}

impl<H: crate::gameplay_transport::host::MovementHost>
    crate::gameplay_transport::host::MovementOwner<'_, '_, '_, '_, H>
{
    /// Sample the fenced World policy before taking the movement runtime/state guards.
    /// STEP only observes this policy. Its transaction proves the session
    /// and mode independently of the short-lived physical lane predecessor.
    pub async fn observe_special_movement_policy(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Result<Option<bool>, HolderBusy> {
        if self.host.bundle_map().is_none() {
            return Ok(None);
        }
        let copies = &self.states.owner_copies;
        if let Some(optional) = copies.optional_pvp(session) {
            let runtime = self.runtime.lock().await;
            return Ok(runtime
                .player_control_facts(actor, session)
                .is_ok()
                .then_some(optional));
        }
        let note = copies.note_world();
        use crate::durability::{DurabilityError, spell_item_transaction as item_tx};
        // Detached preflight holds no lane: a busy holder queues on the holder FIFO.
        let budget = AdmissionRetryBudget::for_command(self.root);
        let fence = match CheckoutResult::classify(
            budget
                .retry_command_guard(async || self.current_quest_fence_durable(session).await)
                .await,
        )
        .checkout_outcome()
        {
            CheckoutOutcome::Acquired(Some(fence)) => fence.item_fence(),
            CheckoutOutcome::Busy(busy) => return Err(busy),
            CheckoutOutcome::Acquired(None) => return Ok(None),
            CheckoutOutcome::Failed(error) => {
                report_checkout_failure(&error);
                return Ok(None);
            }
        };
        {
            let runtime = self.runtime.lock().await;
            if runtime.player_control_facts(actor, session).is_err()
                || runtime.binding().runtime_scope() != fence.runtime_scope
                || runtime.binding().scope_generation() != fence.scope_ownership_generation
            {
                return Ok(None);
            }
        }
        #[cfg(any(test, feature = "test-support"))]
        if let Ok(barrier) = SPECIAL_MOVEMENT_POLICY_CHECKOUT.try_with(std::sync::Arc::clone) {
            barrier.0.notify_one();
            barrier.1.notified().await;
        }
        let pass = loop {
            match self.root.checkout_semantic_pass().checkout_outcome() {
                CheckoutOutcome::Acquired(pass) => break pass,
                CheckoutOutcome::Busy(_)
                    if budget
                        .retries_unavailable(AdmissionRefusal::Unavailable)
                        .await =>
                {
                    continue;
                }
                CheckoutOutcome::Busy(busy) => return Err(busy),
                CheckoutOutcome::Failed(error) => {
                    report_checkout_failure(&error);
                    return Ok(None);
                }
            }
        };
        let mut context = self;
        let result = pass
            .run_with_context(&mut context, move |holder, deadline, owner| {
                Box::pin(async move {
                    let mut tx = item_tx::begin_spell_owner_transaction(holder, deadline).await?;
                    let current = FreshAdmissionStore::from_root(owner.root.clone())
                        .current_session_in_transaction(&mut tx, session)
                        .await?;
                    if current.session_state() != GameSessionState::Active
                        || item_fence_of(current) != Some(fence)
                    {
                        return Err(DurabilityError::Unavailable);
                    }
                    let policy =
                    crate::durability::spell_field_policy::read_world_field_policy_in_transaction(
                        &mut tx,
                        owner.root,
                        fence.runtime_scope,
                        fence.scope_ownership_generation.get(),
                    )
                    .await?
                    .ok_or(DurabilityError::Unavailable)?;
                    let optional = policy.bind(&tx).mode()
                        == crate::durability::spell_field_policy::FieldWorldType::NoPvp;
                    tx.rollback().await?;
                    Ok(optional)
                })
            })
            .await;
        let policy = movement_policy_outcome(CheckoutResult::classify(result))?;
        if let Some(optional) = policy {
            copies.install_world(note, optional);
        }
        Ok(policy)
    }

    pub async fn special_movement_policy(
        &self,
        permit: &crate::durability::spell_owner_commit::SpellLanePermit,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Result<Option<bool>, HolderBusy> {
        if self.host.bundle_map().is_none() {
            return Ok(None);
        }
        use crate::durability::{DurabilityError, spell_item_transaction as item_tx};
        use crate::foundation::{CommandId, CommandRef};
        let pin = {
            let runtime = self.runtime.lock().await;
            if runtime.player_control_facts(actor, session).is_err() {
                return Ok(None);
            }
            runtime.content_pin().server_artifact_digest()
        };
        let fence = match CheckoutResult::classify(self.current_quest_fence_durable(session).await)
            .checkout_outcome()
        {
            CheckoutOutcome::Acquired(Some(fence)) => fence,
            CheckoutOutcome::Busy(busy) => return Err(busy),
            CheckoutOutcome::Acquired(None) => return Ok(None),
            CheckoutOutcome::Failed(error) => {
                report_checkout_failure(&error);
                return Ok(None);
            }
        };
        let Ok(command_id) = CommandId::new(self.host.owner_now().get().max(1)) else {
            return Ok(None);
        };
        let command = CommandRef::new(session, command_id);
        let pass = match self.root.checkout_semantic_pass().checkout_outcome() {
            CheckoutOutcome::Acquired(pass) => pass,
            CheckoutOutcome::Busy(busy) => return Err(busy),
            CheckoutOutcome::Failed(error) => {
                report_checkout_failure(&error);
                return Ok(None);
            }
        };
        let mut context = self;
        let result = pass
            .run_with_context(&mut context, move |holder, deadline, owner| {
                Box::pin(async move {
                    let mut tx = item_tx::begin_spell_owner_transaction(holder, deadline).await?;
                    let authority = item_tx::assert_spell_item_authority_in_transaction(
                        &mut tx,
                        permit,
                        owner.root,
                        owner.character,
                        owner.holder,
                        &fence.item_fence(),
                        command,
                        pin,
                    )
                    .await
                    .map_err(spell_item_durability_error)?;
                    let policy =
                    crate::durability::spell_field_policy::read_world_field_policy_in_transaction(
                        &mut tx,
                        owner.root,
                        authority.runtime_scope(),
                        authority.scope_generation(),
                    )
                    .await?
                    .ok_or(DurabilityError::Unavailable)?;
                    let optional = policy.bind(&tx).mode()
                        == crate::durability::spell_field_policy::FieldWorldType::NoPvp;
                    tx.rollback().await?;
                    Ok(optional)
                })
            })
            .await;
        movement_policy_outcome(CheckoutResult::classify(result))
    }

    pub async fn queued_special_movement_policy(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        refresh_locks: bool,
    ) -> Result<
        Option<(
            crate::durability::spell_owner_commit::SpellLanePermit,
            Option<bool>,
        )>,
        HolderBusy,
    > {
        let budget = AdmissionRetryBudget::for_command(self.root);
        loop {
            let permit = match self.host.try_spell_lane_permit().await.checkout_outcome() {
                CheckoutOutcome::Acquired(permit) => permit,
                CheckoutOutcome::Busy(_)
                    if budget
                        .retries_unavailable(AdmissionRefusal::Unavailable)
                        .await =>
                {
                    continue;
                }
                CheckoutOutcome::Busy(busy) => return Err(busy),
                CheckoutOutcome::Failed(error) => {
                    report_checkout_failure(&error);
                    return Ok(None);
                }
            };
            let policy = without_holder_wait(async {
                if refresh_locks {
                    let refreshed = match CheckoutResult::classify(
                        self.host
                            .refresh_pvp_locks_result(actor, session, None)
                            .await,
                    )
                    .checkout_outcome()
                    {
                        CheckoutOutcome::Acquired(()) => true,
                        CheckoutOutcome::Busy(busy) => return Err(busy),
                        CheckoutOutcome::Failed(error) => {
                            report_checkout_failure(&error);
                            false
                        }
                    };
                    if !refreshed {
                        return Ok(None);
                    }
                }
                #[cfg(any(test, feature = "test-support"))]
                if let Ok(barrier) =
                    SPECIAL_MOVEMENT_POLICY_CHECKOUT.try_with(std::sync::Arc::clone)
                {
                    barrier.0.notify_one();
                    barrier.1.notified().await;
                }
                self.special_movement_policy(&permit, actor, session)
                    .await
                    .map(Some)
            })
            .await;
            match policy {
                Ok(Some(policy)) => return Ok(Some((permit, policy))),
                Ok(None) => return Ok(None),
                Err(busy) => {
                    drop(permit);
                    if !budget
                        .retries_unavailable(AdmissionRefusal::Unavailable)
                        .await
                    {
                        return Err(busy);
                    }
                }
            }
        }
    }

    /// The policy a step uses, for a command that moves its actor: the copies of the Channel
    /// while a proof read confirms them. `None` leaves it to the read.
    async fn remembered_movement_policy(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        refresh_locks: bool,
    ) -> Option<(
        crate::durability::spell_owner_commit::SpellLanePermit,
        Option<bool>,
    )> {
        let copies = &self.states.owner_copies;
        copies.optional_pvp(session)?;
        let permit = self.host.queued_spell_lane_permit().await?;
        if refresh_locks && !self.host.refresh_pvp_locks_for_use(actor, session).await {
            return None;
        }
        // The wait for the lane may have outlived the copy.
        let optional = copies.optional_pvp(session)?;
        self.runtime
            .lock()
            .await
            .player_control_facts(actor, session)
            .is_ok()
            .then_some((permit, Some(optional)))
    }

    pub async fn command_special_movement_policy(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        refresh_locks: bool,
    ) -> Option<(
        crate::durability::spell_owner_commit::SpellLanePermit,
        Option<bool>,
    )> {
        if let Some(known) = self
            .remembered_movement_policy(actor, session, refresh_locks)
            .await
        {
            return Some(known);
        }
        command_movement_policy(
            self.queued_special_movement_policy(actor, session, refresh_locks)
                .await,
        )
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "binds the staged movement to its current authority"
    )]
    pub async fn commit_snowbunny_departure(
        &self,
        pass: crate::durability::IssuedSemanticPass,
        permit: &crate::durability::spell_owner_commit::SpellLanePermit,
        session: GameSessionId,
        actor: ExactActorRef,
        pin: [u8; 32],
        departures: &[SnowDeparture],
        publish: impl FnOnce() + Send,
    ) -> Result<(), crate::durability::DurabilityError> {
        use crate::durability::{DurabilityError, spell_item_transaction as item_tx};
        use crate::foundation::{CommandId, CommandRef};

        let (last, prior) = departures
            .split_last()
            .ok_or(DurabilityError::Unavailable)?;
        let event = last.event();
        let mut context = (self, permit, prior, None, Some(publish));
        let result = pass
            .run_with_context(&mut context, move |holder, deadline, ctx| {
                Box::pin(async move {
                    let (owner, permit, prior, attempted_fence, publish) = ctx;
                    let mut tx = item_tx::begin_spell_owner_transaction(holder, deadline).await?;
                    let current = FreshAdmissionStore::from_root(owner.root.clone())
                        .current_session_in_transaction(&mut tx, session)
                        .await?;
                    let fence = item_fence_of(current).ok_or(DurabilityError::Unavailable)?;
                    if fence.runtime_scope != actor.runtime_scope()
                        || fence.scope_ownership_generation != actor.scope_generation()
                    {
                        return Err(DurabilityError::Unavailable);
                    }
                    let command = CommandRef::new(
                        session,
                        CommandId::new(owner.host.owner_now().get().max(1))
                            .map_err(|_| DurabilityError::Unavailable)?,
                    );
                    item_tx::assert_spell_item_authority_in_transaction(
                        &mut tx,
                        permit,
                        owner.root,
                        owner.character,
                        owner.holder,
                        &fence,
                        command,
                        pin,
                    )
                    .await
                    .map_err(spell_item_durability_error)?;
                    for departure in *prior {
                        crate::durability::account_achievement::add_snowbunny_progress(
                            &mut tx,
                            fence.character_id,
                            &departure.event(),
                        )
                        .await?;
                    }
                    *attempted_fence = Some(fence);
                    crate::durability::account_achievement::commit_snowbunny_progress(
                        tx,
                        fence.character_id,
                        &event,
                        deadline,
                    )
                    .await?;
                    if let Some(publish) = publish.take() {
                        publish();
                    }
                    Ok(())
                })
            })
            .await;
        let result = if matches!(result, Err(DurabilityError::CommitOutcomeUnknown))
            && let Some(fence) = context.3
        {
            let events: Vec<_> = departures.iter().map(SnowDeparture::event).collect();
            let observed = async {
                let pass = self.root.issue_ready_semantic_pass().await?;
                pass.run_with_context(&mut context.4, move |holder, deadline, publish| {
                    Box::pin(async move {
                        let committed =
                            crate::durability::account_achievement::snowbunny_departure_committed(
                                holder, deadline, fence, &events,
                            )
                            .await?;
                        if committed && let Some(publish) = publish.take() {
                            publish();
                        }
                        Ok(committed)
                    })
                })
                .await
            }
            .await;
            match observed {
                Ok(true) => Ok(()),
                Ok(false) => Err(DurabilityError::Unavailable),
                Err(_) => Err(DurabilityError::CommitOutcomeUnknown),
            }
        } else {
            result
        };
        if let Err(error) = &result {
            operator_event(match error {
                DurabilityError::CommitOutcomeUnknown => "snowbunny_departure_commit_unknown",
                _ => "snowbunny_departure_write_refused",
            });
        }
        result
    }
}

pub mod door;
#[cfg(any(test, feature = "test-support"))]
pub use door::DIRECT_DOOR_GROUND_BARRIER;
pub use door::{DoorClose, door_step_out_destination};
