//! Native Prey command and admission boundary. No client supplies payment or clock facts.
use crate::durability::character_progression::CharacterProgressionError as Error;
use crate::durability::prey::{PreyCatalogue, PreyCommandError, PreyMutation, PreyRefusal};
use crate::durability::{DurabilityError, character_wheel::WheelPremiumGate};
use crate::foundation::{CommandId, CommandRef, GameSessionId};
use crate::gameplay_transport::host::{
    AdmittedSession, GuildReply, OfferedCapability, ProgressionHost, ProgressionOwner,
};
use oteryn_protocol_oteryn::{prey as wire, refusal_detail::RefusalDetail as Reason};

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static PREY_HOLD_REFRESH: std::cell::Cell<bool>;
}

pub type PreyWireResult = Result<GuildReply, Reason>;

pub fn refusal_detail(reason: PreyRefusal) -> Reason {
    match reason {
        PreyRefusal::SlotLocked => Reason::SlotLocked,
        PreyRefusal::WrongSlotState => Reason::WrongSlotState,
        PreyRefusal::NotOffered => Reason::NotOffered,
        PreyRefusal::AlreadySelected => Reason::AlreadySelected,
        PreyRefusal::QuoteChanged => Reason::QuoteChanged,
        PreyRefusal::InsufficientCards => Reason::InsufficientPreyCards,
        PreyRefusal::InsufficientFunds => Reason::InsufficientFunds,
        PreyRefusal::Unavailable => Reason::Unavailable,
    }
}

#[path = "prey/kill.rs"]
mod kill;
#[path = "prey/live.rs"]
mod live;
pub use live::PreyActivity;

pub fn offered(base: &[OfferedCapability], available: bool) -> Vec<OfferedCapability> {
    let mut offers: Vec<_> = base
        .iter()
        .copied()
        .filter(|c| c.id != wire::CAPABILITY_PREY_V1)
        .collect();
    if available {
        let at = offers.partition_point(|c| c.id < wire::CAPABILITY_PREY_V1);
        offers.insert(
            at,
            OfferedCapability {
                id: wire::CAPABILITY_PREY_V1,
                requires: &[],
            },
        );
    }
    offers
}

pub fn command_occurrence(session: GameSessionId, id: u64) -> [u8; 16] {
    crate::gameplay_transport::host::derived(b"prey:command:v1", session, id)
}

struct Premium<'a>(Option<&'a crate::gameplay_transport::host::SpellPremiumCoordinator>);
impl WheelPremiumGate for Premium<'_> {
    async fn allocation_permitted(
        &self,
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        account: [u8; 16],
    ) -> Result<bool, DurabilityError> {
        match self.0 {
            Some(gate) => {
                gate.transaction_permission(tx, account, |s| s.gate().premium_current())
                    .await
            }
            None => Ok(false),
        }
    }
}
impl<H: ProgressionHost> ProgressionOwner<'_, '_, '_, '_, H> {
    /// Observe existing native slots for the actual current House admission.
    /// Initialization remains the genuine source Channel's separate owner.
    pub async fn read_house_admission_prey(
        &self,
        admitted: &AdmittedSession,
    ) -> Result<Option<(wire::Reply, [bool; 3])>, Error> {
        let Some(catalogue) = self.prey_catalogue() else {
            return Ok(None);
        };
        let fence = admitted.item_fence.ok_or(Error::AuthorityRejected)?;
        self.root
            .read_house_prey_state(
                self.character,
                self.holder,
                fence,
                admitted.channel_id,
                &catalogue,
                &Premium(self.premium_coordinator),
            )
            .await
            .map(Some)
    }

    pub fn prey_catalogue(&self) -> Option<PreyCatalogue> {
        PreyCatalogue::try_from(self.active_generation?.native_gameplay()?).ok()
    }
    #[cfg(any(test, feature = "test-support"))]
    pub async fn prey_wire(
        &self,
        admitted: AdmittedSession,
        id: u64,
        payload: &[u8],
    ) -> GuildReply {
        self.prey_wire_detailed(admitted, id, payload)
            .await
            .unwrap_or(GuildReply::Rejected)
    }

    pub async fn prey_wire_detailed(
        &self,
        admitted: AdmittedSession,
        id: u64,
        payload: &[u8],
    ) -> PreyWireResult {
        if !admitted
            .continuity
            .selected_capabilities
            .contains(wire::CAPABILITY_PREY_V1)
        {
            return Ok(GuildReply::Rejected);
        }
        let Ok(request) = wire::decode_request(payload) else {
            return Err(Reason::InvalidRequest);
        };
        if self.host.drain_kill_rewards(admitted.game_session_id).await
            != crate::gameplay_transport::host::DrainOutcome::Drained
        {
            return Err(Reason::Busy);
        }
        // The slots are read and initialized by the load the entry could not finish. Until then
        // no answer may show them, empty or old.
        if self
            .host
            .spell_states()
            .lock()
            .await
            .prey_is_deferred(admitted.game_session_id)
        {
            let budget =
                crate::gameplay_transport::host::AdmissionRetryBudget::for_command(self.root);
            match Box::pin(self.load_deferred_prey(admitted, &budget)).await {
                Ok(()) => {}
                Err(crate::gameplay_transport::host::AdmissionRefusal::Unavailable) => {
                    return Err(Reason::Busy);
                }
                Err(_) => return Err(Reason::Unavailable),
            }
        }
        let permit = match self.host.queued_spell_lane().await {
            Ok(permit) => permit,
            Err(error) if error.is_holder_unavailable() => return Err(Reason::Busy),
            Err(_) => return Err(Reason::Unavailable),
        };
        let Some(checkpoints) = self
            .prey_request_checkpoint(admitted.game_session_id, &permit)
            .await
        else {
            return Err(Reason::Unavailable);
        };
        let occurrence = command_occurrence(admitted.game_session_id, id);
        if let (Some(fence), Ok(command)) = (admitted.item_fence, CommandId::new(id)) {
            self.host.bind_use_receipt(
                CommandRef::new(admitted.game_session_id, command),
                payload,
                crate::gameplay_transport::host::UseReceipt::Prey(fence),
            );
        }
        match self
            .prey_commit_with_checkpoint(
                admitted,
                occurrence,
                PreyMutation::Command(request),
                checkpoints.clone(),
            )
            .await
        {
            Ok((reply, _, checkpoint_committed)) => {
                #[cfg(any(test, feature = "test-support"))]
                let _held_refresh = (PREY_HOLD_REFRESH.try_with(|armed| armed.replace(false))
                    == Ok(true))
                .then(|| self.root.checkout_semantic_pass());
                let current = match self
                    .prey_commit(
                        admitted,
                        occurrence,
                        PreyMutation::Command(wire::Request::Query),
                    )
                    .await
                {
                    Ok(current) => current,
                    Err(_) => {
                        let mut states = self.host.spell_states().lock().await;
                        states.clear_prey(admitted.game_session_id);
                        states.defer_prey(admitted);
                        // The command already committed. Preserve its immutable reply while
                        // leaving unavailable live boosts disabled until the next reload.
                        return Ok(wire::encode_reply(&reply)
                            .map_or(GuildReply::Unavailable, GuildReply::Payload));
                    }
                };
                if checkpoint_committed > 0
                    && self
                        .settle_prey_checkpoint(
                            admitted.game_session_id,
                            &checkpoints[..checkpoint_committed],
                            current.0.clone(),
                            current.1,
                        )
                        .await
                {
                    return Ok(wire::encode_reply(&reply)
                        .map_or(GuildReply::Unavailable, GuildReply::Payload));
                }
                if let Some(actor) = admitted.runtime_actor {
                    let Some(catalogue) = self.prey_catalogue() else {
                        return Ok(GuildReply::Unavailable);
                    };
                    let runtime = self.runtime.lock().await;
                    self.host.spell_states().lock().await.load_prey(
                        &runtime,
                        actor,
                        admitted.game_session_id,
                        current.0,
                        current.1,
                        catalogue.rules().defense_mode,
                    );
                }
                Ok(wire::encode_reply(&reply).map_or(GuildReply::Unavailable, GuildReply::Payload))
            }
            Err(PreyCommandError::Refused(reason)) => Err(refusal_detail(reason)),
            Err(PreyCommandError::Progression(Error::Unavailable(
                DurabilityError::CommitOutcomeUnknown,
            ))) => {
                crate::gameplay_transport::host::record_unresolved();
                self.retain_prey_checkpoint(admitted.game_session_id, checkpoints)
                    .await;
                Ok(GuildReply::Unavailable)
            }
            Err(PreyCommandError::Progression(error)) => match error {
                Error::Unavailable(error) if error.is_holder_unavailable() => Err(Reason::Busy),
                Error::Unavailable(_) => Ok(GuildReply::Unavailable),
                Error::AuthorityRejected => Err(Reason::AuthorityChanged),
                Error::ConflictingOccurrence => Err(Reason::ReplayConflict),
                Error::InvalidInput => Err(Reason::InvalidRequest),
                _ => Ok(GuildReply::Rejected),
            },
        }
    }
    async fn prey_commit(
        &self,
        admitted: AdmittedSession,
        occurrence: [u8; 16],
        mutation: PreyMutation,
    ) -> Result<(wire::Reply, [bool; 3]), PreyCommandError> {
        let (reply, permanent, _) = self
            .prey_commit_with_checkpoint(admitted, occurrence, mutation, Vec::new())
            .await?;
        Ok((reply, permanent))
    }

    async fn prey_commit_with_checkpoint(
        &self,
        admitted: AdmittedSession,
        occurrence: [u8; 16],
        mutation: PreyMutation,
        checkpoints: Vec<crate::durability::prey::PreyCheckpointBatch>,
    ) -> Result<(wire::Reply, [bool; 3], usize), PreyCommandError> {
        let catalogue = self
            .prey_catalogue()
            .ok_or(PreyCommandError::Refused(PreyRefusal::Unavailable))?;
        let expected = admitted.item_fence.ok_or(Error::AuthorityRejected)?;
        let mut slot = self.revision_sequencer.acquire(expected.character_id).await;
        let fence =
            crate::gameplay_transport::host::current_once(self, admitted.game_session_id, true)
                .await
                .map_err(|error| {
                    if error.is_holder_unavailable() {
                        PreyCommandError::from(error)
                    } else {
                        PreyCommandError::Refused(PreyRefusal::Unavailable)
                    }
                })?
                .ok_or(Error::AuthorityRejected)?;
        if fence.connection_generation != expected.connection_generation
            || fence.character_lease_generation != expected.character_lease_generation
            || fence.scope_ownership_generation != expected.scope_ownership_generation
            || fence.runtime_scope != expected.runtime_scope
            || fence.character_id != expected.character_id
        {
            return Err(Error::AuthorityRejected.into());
        }
        let coins = if matches!(
            mutation,
            PreyMutation::Command(
                wire::Request::ListReroll { .. } | wire::Request::PickAgain { .. }
            )
        ) {
            let backpack = self
                .root
                .read_character_backpack(self.character, fence.character_id)
                .await
                .map_err(|error| match error {
                    crate::durability::item_transfer::ItemTransferError::Unavailable(error) => {
                        Error::Unavailable(error)
                    }
                    _ => Error::AuthorityRejected,
                })?;
            let runtime = self.runtime.lock().await;
            crate::gameplay_transport::host::fee_change(
                self,
                &runtime,
                backpack.as_ref(),
                [
                    crate::gameplay_transport::host::derived(
                        b"prey:change:gold",
                        admitted.game_session_id,
                        u64::from_be_bytes(
                            occurrence[..8]
                                .try_into()
                                .map_err(|_| Error::InvalidInput)?,
                        ),
                    ),
                    crate::gameplay_transport::host::derived(
                        b"prey:change:platinum",
                        admitted.game_session_id,
                        u64::from_be_bytes(
                            occurrence[..8]
                                .try_into()
                                .map_err(|_| Error::InvalidInput)?,
                        ),
                    ),
                ],
            )
        } else {
            None
        };
        let gate = Premium(self.premium_coordinator);
        let result = match mutation {
            PreyMutation::Command(request) => {
                self.root
                    .commit_prey_request(
                        self.character,
                        self.holder,
                        fence,
                        occurrence,
                        request,
                        &catalogue,
                        coins,
                        &gate,
                        checkpoints,
                    )
                    .await
            }
            mutation => self
                .root
                .commit_prey_command(
                    self.character,
                    self.holder,
                    fence,
                    occurrence,
                    mutation,
                    &catalogue,
                    coins,
                    &gate,
                )
                .await
                .map(|(reply, permanent)| (reply, permanent, 0)),
        };
        slot.observe_loop_training();
        #[cfg(any(test, feature = "test-support"))]
        if let Err(e) = &result {
            eprintln!("PREY command: {e:?}");
        }
        result
    }

    #[cfg(any(test, feature = "test-support"))]
    pub async fn deliver_prey_expansion(
        &self,
        admitted: AdmittedSession,
        delivery: crate::durability::prey::PreyStoreDelivery,
    ) -> Option<crate::durability::store::DeliveryReceipt> {
        self.deliver_prey_store(admitted, delivery, None).await
    }

    /// Store supplies an already authenticated immutable Platform delivery intent.
    /// No Prey command can enter this grant boundary.
    pub async fn deliver_prey_store(
        &self,
        admitted: AdmittedSession,
        delivery: crate::durability::prey::PreyStoreDelivery,
        slot_purchase: Option<[u8; 16]>,
    ) -> Option<crate::durability::store::DeliveryReceipt> {
        let catalogue = self.prey_catalogue()?;
        let expected = admitted.item_fence?;
        let mut slot = self.revision_sequencer.acquire(expected.character_id).await;
        let mut fence =
            crate::gameplay_transport::host::current(self, admitted.game_session_id, true).await?;
        if fence.connection_generation != expected.connection_generation
            || fence.character_lease_generation != expected.character_lease_generation
            || fence.scope_ownership_generation != expected.scope_ownership_generation
            || fence.runtime_scope != expected.runtime_scope
            || fence.character_id != expected.character_id
        {
            return None;
        }
        fence.expected_character_revision = slot.cursor(self.root, self.character).await.ok()?;
        let result = self
            .root
            .grant_prey_store_entitlement(
                self.character,
                self.holder,
                fence,
                delivery,
                &catalogue,
                &Premium(self.premium_coordinator),
                slot_purchase,
            )
            .await;
        slot.observe_loop_training();
        result.ok()
    }

    /// Native admission initialization is independent from physical placement.
    /// The fresh House path uses its genuine pre-handoff Channel session here;
    /// the same owner checks its current durable fence and unique slot rows.
    pub async fn prepare_admission_prey(
        &self,
        admitted: AdmittedSession,
        budget: Option<&crate::gameplay_transport::host::AdmissionRetryBudget<'_>>,
    ) -> Result<Option<(wire::Reply, [bool; 3])>, crate::gameplay_transport::host::AdmissionRefusal>
    {
        if self.prey_catalogue().is_none() {
            return Ok(None);
        }
        // Each admission may initialize newly unlocked slots. Keep the occurrence
        // across holder retries so a completed initialization is never redrawn.
        let Some(mut occurrence) =
            crate::gameplay_transport::host::SecureIdentifiers::random::<16>()
        else {
            crate::gameplay_transport::host::retain_entry_refusal("prey", "occurrence_unavailable");
            return Err(crate::gameplay_transport::host::AdmissionRefusal::Rejected);
        };
        occurrence[6] = (occurrence[6] & 15) | 0x70;
        occurrence[8] = (occurrence[8] & 63) | 0x80;
        let run = async |mutation| {
            self.prey_commit(admitted, occurrence, mutation)
                .await
                .map_err(|error| {
                    let error = error.into();
                    crate::gameplay_transport::host::retain_entry_refusal(
                        "prey",
                        format_args!("{error:?}"),
                    );
                    crate::gameplay_transport::host::post_entry_progression_refusal(error)
                })
        };
        // A receipt replay returns its original bytes; admission needs the current projection.
        let query = || PreyMutation::Command(wire::Request::Query);
        let prepared = if let Some(budget) = budget {
            budget
                .retry_unavailable(async || run(PreyMutation::Initialize).await)
                .await?;
            budget
                .retry_unavailable(async || run(query()).await)
                .await?
        } else {
            run(PreyMutation::Initialize).await?;
            run(query()).await?
        };
        Ok(Some(prepared))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub async fn admit_prey(&self, admitted: AdmittedSession) -> bool {
        self.admit_prey_with_budget(admitted, None).await.is_ok()
    }

    /// Prey of an entering player. Prey is no condition of being in the world, so a database
    /// that stays busy defers the load instead of refusing the login: the periodic pass and the
    /// player's own Prey commands finish it. Combat meanwhile uses the stored slots, read
    /// beside the write connection. Any other failure still refuses.
    pub async fn admit_prey_or_defer(
        &self,
        admitted: AdmittedSession,
    ) -> Result<(), crate::gameplay_transport::host::AdmissionRefusal> {
        // The steps before share one window and may have used all of it, so Prey takes its own.
        let budget = crate::gameplay_transport::host::AdmissionRetryBudget::for_command(self.root);
        match self.admit_prey_with_budget(admitted, Some(&budget)).await {
            Err(crate::gameplay_transport::host::AdmissionRefusal::Unavailable) => {
                self.host.spell_states().lock().await.defer_prey(admitted);
                crate::gameplay_transport::host::operator_event("event=prey_load_deferred");
                Box::pin(self.show_stored_prey(admitted)).await;
                Ok(())
            }
            outcome => outcome,
        }
    }

    /// Give combat the stored slots of a player whose load is deferred, so its selection counts
    /// in the first fight: a creature that dies meanwhile is never counted again. The load stays
    /// deferred, for only it opens new slots and answers commands. The attempt is short, and a
    /// failure leaves the player as before.
    async fn show_stored_prey(&self, admitted: AdmittedSession) {
        let (Some(catalogue), Some(actor), Some(fence)) = (
            self.prey_catalogue(),
            admitted.runtime_actor,
            admitted.item_fence,
        ) else {
            return;
        };
        let budget =
            crate::gameplay_transport::host::AdmissionRetryBudget::for_optional_read(self.root);
        let Ok(Ok((reply, permanent))) = crate::gameplay_transport::host::within_operation(
            budget.deadline,
            self.root
                .observe_prey_state(self.character, self.holder, fence, &catalogue),
        )
        .await
        else {
            return;
        };
        let runtime = self.runtime.lock().await;
        let mut states = self.host.spell_states().lock().await;
        if states.prey_is_deferred(admitted.game_session_id) {
            states.load_prey(
                &runtime,
                actor,
                admitted.game_session_id,
                reply,
                permanent,
                catalogue.rules().defense_mode,
            );
            states.defer_prey(admitted);
        }
    }

    /// Finish a deferred load. A load that another task finished first keeps that result, which
    /// may already hold a later command.
    async fn load_deferred_prey(
        &self,
        admitted: AdmittedSession,
        budget: &crate::gameplay_transport::host::AdmissionRetryBudget<'_>,
    ) -> Result<(), crate::gameplay_transport::host::AdmissionRefusal> {
        let Some((reply, permanent)) = self.prepare_admission_prey(admitted, Some(budget)).await?
        else {
            return Ok(());
        };
        let actor = admitted
            .runtime_actor
            .ok_or(crate::gameplay_transport::host::AdmissionRefusal::Rejected)?;
        let defense_mode = self
            .prey_catalogue()
            .ok_or(crate::gameplay_transport::host::AdmissionRefusal::Rejected)?
            .rules()
            .defense_mode;
        let runtime = self.runtime.lock().await;
        let mut states = self.host.spell_states().lock().await;
        if states.prey_is_deferred(admitted.game_session_id) {
            states.load_prey(
                &runtime,
                actor,
                admitted.game_session_id,
                reply,
                permanent,
                defense_mode,
            );
        }
        Ok(())
    }

    /// One background attempt for one deferred session, under its current fence: a resume
    /// since the entry has raised the connection generation.
    pub async fn run_deferred_prey_load(&self) {
        if self
            .host
            .spell_states()
            .lock()
            .await
            .prey_deferred
            .is_empty()
        {
            return;
        }
        let next = {
            let runtime = self.runtime.lock().await;
            self.host
                .spell_states()
                .lock()
                .await
                .next_deferred_prey(&runtime)
        };
        let Some(mut admitted) = next else {
            return;
        };
        let session = admitted.game_session_id;
        self.root
            .with_background_operation(async {
                // The stored slots come from a read connection, so a fight never waits for the
                // write connection to get its bonus.
                if self.host.spell_states().lock().await.prey_is_late(session) {
                    let budget =
                        crate::gameplay_transport::host::AdmissionRetryBudget::for_optional_read(
                            self.root,
                        );
                    let read = self.observed_quest_fence(session);
                    if let Ok(Ok(Some(fence))) =
                        crate::gameplay_transport::host::within_operation(budget.deadline, read)
                            .await
                    {
                        admitted.item_fence = Some(fence.item_fence());
                        self.show_stored_prey(admitted).await;
                    }
                }
                let budget =
                    crate::gameplay_transport::host::AdmissionRetryBudget::for_optional_read(
                        self.root,
                    );
                let Ok(Some(fence)) =
                    crate::gameplay_transport::host::current_once(self, session, true).await
                else {
                    return;
                };
                admitted.item_fence = Some(fence.item_fence());
                // A failure keeps the entry deferred for a later tick.
                let _ = self.load_deferred_prey(admitted, &budget).await;
            })
            .await;
    }

    pub async fn admit_prey_with_budget(
        &self,
        admitted: AdmittedSession,
        budget: Option<&crate::gameplay_transport::host::AdmissionRetryBudget<'_>>,
    ) -> Result<(), crate::gameplay_transport::host::AdmissionRefusal> {
        let prepared = self.prepare_admission_prey(admitted, budget).await?;
        let Some((reply, permanent)) = prepared else {
            return Ok(());
        };
        if let Some(actor) = admitted.runtime_actor {
            let Some(catalogue) = self.prey_catalogue() else {
                crate::gameplay_transport::host::retain_entry_refusal("prey", "catalogue_missing");
                return Err(crate::gameplay_transport::host::AdmissionRefusal::Rejected);
            };
            let runtime = self.runtime.lock().await;
            self.host.spell_states().lock().await.load_prey(
                &runtime,
                actor,
                admitted.game_session_id,
                reply,
                permanent,
                catalogue.rules().defense_mode,
            );
        }
        Ok(())
    }
}

#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::prey::damage;

#[cfg(test)]
mod tests {
    #[test]
    fn prey_damage_boost_preserves_integer_rounding() {
        assert_eq!(super::damage(100, 25), 125);
        assert_eq!(super::damage(5, 25), 7);
        assert_eq!(super::damage(3, 25), 4);
        assert_eq!(super::damage(100, 0), 100);
    }
}
