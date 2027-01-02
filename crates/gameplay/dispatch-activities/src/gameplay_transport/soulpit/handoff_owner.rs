//! The production adapter uses the same native reservation and durable group owner
//! as other activities. It cannot allocate an Instance or clone Channel authority.

use crate::durability::activity_handoff::{
    ActivityContentPin, ActivityEnterRequest, ActivityHandoffOwner, ActivityParticipant,
    ActivityRefusal, ActivityReturnReason,
};
use crate::durability::character_last_position::LastPositionCell;
use crate::durability::soulpit::{
    SOULPIT_ACTIVITY_KEY, SoulpitEntryRequest, SoulpitParticipantFact, SoulpitWriteError,
};
use crate::durability::{DurabilityError, SqlxFailureClass};
use crate::foundation::{
    CommandId, CommandRef, ExactActorRef, GameSessionId, MovementLocalPosition, NodeId,
    RuntimeScopeRefV1,
};
use crate::gameplay_transport::host::{ActivitiesHost, ActivitiesOwner};
use crate::gameplay_transport::soulpit::handoff::{SoulpitEntryIntent, SoulpitSelection};
use crate::gameplay_transport::soulpit::outcome;
use crate::gameplay_transport::soulpit::runtime::{SoulpitActivityBinding, SoulpitRuntimeError};
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{
    AdmissionRefusal, ConnectionIdentifiers, UseOutcome,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::native_activity::NativeActivityOutcome;
use oteryn_gameplay_dispatch_core::gameplay_transport::soulpit::handoff_owner::NativeSoulpitHandoff;
use oteryn_gameplay_dispatch_core::gameplay_transport::task_board::soulseals::SOULPIT_STATIONS;
use oteryn_gameplay_dispatch_core::gameplay_transport::{
    AdmissionOwners, AdmissionRetryBudget, SecureIdentifiers,
};
use oteryn_gameplay_domain::domain::soulpit::{self, EXIT_POSITION};
use oteryn_protocol_oteryn::world_object::UseDisposition;
use std::ops::Deref;

// Holder unavailability means the pass failed at checkout. Other failures,
// including lost current authority and unknown commits, retain their fail-closed path.
pub fn classify_read(error: DurabilityError) -> AdmissionRefusal {
    match error {
        error if error.is_holder_unavailable() => AdmissionRefusal::Unavailable,
        _ => AdmissionRefusal::Rejected,
    }
}

pub async fn read_with_budget<T>(
    retry: &AdmissionRetryBudget<'_>,
    mut read: impl AsyncFnMut() -> Result<T, DurabilityError>,
) -> Result<T, ActivityRefusal> {
    retry
        .retry_unavailable(async || read().await.map_err(classify_read))
        .await
        .map_err(|refusal| match refusal {
            AdmissionRefusal::Unavailable => ActivityRefusal::Busy,
            _ => ActivityRefusal::AuthorityRejected,
        })
}

pub const READ_RETRY_MICROS: u64 = 10_000;

pub fn read_retry_deadline(now: u64, prior: Option<u64>) -> Option<u64> {
    let retry = now.saturating_add(READ_RETRY_MICROS);
    Some(prior.map_or(retry, |prior| prior.min(retry)))
}

pub async fn lock_owner_cycle<'a>(
    transitions: &'a tokio::sync::Mutex<()>,
    lower_bound: u64,
    clock: impl FnOnce() -> u64,
) -> (tokio::sync::MutexGuard<'a, ()>, u64) {
    let cycle = transitions.lock().await;
    let now = lower_bound.max(clock());
    (cycle, now)
}

pub enum SoulpitWake {
    Scheduled(Option<u64>),
    DiscoveryBusy {
        room_due: Option<u64>,
        refused_at: u64,
    },
}

impl SoulpitWake {
    pub fn scheduled_due(&self) -> Option<u64> {
        match *self {
            Self::Scheduled(due) => due,
            Self::DiscoveryBusy {
                room_due,
                refused_at,
            } => read_retry_deadline(refused_at, room_due),
        }
    }
}

#[derive(Debug)]
pub struct SoulpitOwnerPassFailure {
    pub step: &'static str,
    pub expected_generation: u64,
    pub actual_generation: Option<u64>,
    pub actual_node: Option<NodeId>,
    // Boxed so the pass result stays small (clippy::result_large_err).
    pub error: Box<SoulpitRuntimeError>,
    pub scope: Option<RuntimeScopeRefV1>,
}

impl SoulpitOwnerPassFailure {
    pub fn new(
        step: &'static str,
        expected_generation: u64,
        actual: Option<(u64, NodeId)>,
        error: SoulpitRuntimeError,
    ) -> Self {
        let (step, error) = match error {
            SoulpitRuntimeError::At(step, error) => (step, *error),
            error => (step, error),
        };
        let (actual_generation, actual_node) = match error {
            // A canonical session read supplies a generation, but no holder node.
            SoulpitRuntimeError::OwnerMismatch { actual_generation } => {
                (Some(actual_generation), None)
            }
            _ => (
                actual.map(|(generation, _)| generation),
                actual.map(|(_, node)| node),
            ),
        };
        Self {
            step,
            expected_generation,
            actual_generation,
            actual_node,
            error: Box::new(error),
            scope: None,
        }
    }

    pub fn for_scope(mut self, scope: RuntimeScopeRefV1) -> Self {
        self.scope = Some(scope);
        self
    }

    pub async fn observe_assignment(&mut self, admission: &AdmissionOwners<'_, '_, '_>) {
        use crate::durability::runtime_scope_assignment::AssignmentState;
        let Some(scope) = self.scope else { return };
        if !matches!(self.durability_error(), Some(DurabilityError::Unavailable))
            && !matches!(
                *self.error,
                SoulpitRuntimeError::Durable(SoulpitWriteError::AuthorityRejected)
            )
        {
            return;
        }
        // These refusals also cover a guard that has not been published yet.
        // Only the committed assignment can turn the ambiguous refusal into a mismatch.
        let read = admission.root.with_background_operation(
            admission
                .root
                .with_periodic_lock_budget(admission.root.read_runtime_scope_assignment(scope)),
        );
        if let Ok(Some(actual)) = read.await {
            self.actual_generation = Some(actual.ownership_generation);
            self.actual_node = actual.holder.map(|holder| holder.node_id());
            if actual.ownership_generation != self.expected_generation
                || actual.state == AssignmentState::Revoked
                || actual
                    .holder
                    .is_some_and(|holder| holder != admission.holder.fact())
            {
                *self.error = SoulpitRuntimeError::OwnerMismatch {
                    actual_generation: actual.ownership_generation,
                };
            }
        }
    }

    pub fn durability_error(&self) -> Option<&DurabilityError> {
        match &*self.error {
            SoulpitRuntimeError::Durable(SoulpitWriteError::Unavailable(error)) => Some(error),
            _ => None,
        }
    }

    pub fn holder_busy(&self) -> bool {
        self.durability_error()
            .as_ref()
            .is_some_and(|error| error.is_holder_unavailable())
    }

    pub fn transient(&self) -> bool {
        matches!(
            *self.error,
            SoulpitRuntimeError::AdapterUnavailable
                | SoulpitRuntimeError::FenceNotVisible
                | SoulpitRuntimeError::Durable(
                    SoulpitWriteError::StaleState | SoulpitWriteError::AuthorityRejected
                )
        ) || self.holder_busy()
            || matches!(
                self.durability_error(),
                Some(
                    DurabilityError::RootPassDeadlineExceeded
                        | DurabilityError::Unavailable
                        | DurabilityError::CommitTransactionTimeout
                        | DurabilityError::CommitOutcomeUnknown
                        | DurabilityError::Database(
                            SqlxFailureClass::RetryableStatement
                                | SqlxFailureClass::Deadlock
                                | SqlxFailureClass::ServerCondition
                        )
                )
            )
    }

    pub fn error_token(&self) -> String {
        // SQL errors are already reduced to closed classes at the durability boundary.
        match &*self.error {
            SoulpitRuntimeError::Durable(SoulpitWriteError::Unavailable(error)) => {
                format!("{error:?}")
            }
            SoulpitRuntimeError::OwnerMismatch { .. } => "OwnerMismatch".into(),
            SoulpitRuntimeError::Carrier(error) => format!("{error:?}"),
            error => format!("{error:?}"),
        }
        .replace(' ', "_")
    }
}

/// The Soulpit owner work, which reaches the admission.
#[allow(async_fn_in_trait, clippy::result_unit_err)]
pub trait NativeSoulpitOwner {
    async fn drive_soulpit_locked<'a, 'f, 's, H>(
        &self,
        admission: &ActivitiesOwner<'_, 'a, 'f, 's, H>,
        now_micros: u64,
        global_tick: bool,
        _cycle: tokio::sync::MutexGuard<'_, ()>,
        holder_retry: &mut crate::durability::activity_handoff::soulpit::SoulpitHolderRetry,
    ) -> Result<SoulpitWake, SoulpitOwnerPassFailure>
    where
        H: ActivitiesHost<'a> + Deref<Target = AdmissionOwners<'a, 'f, 's>>;
    async fn drive_soulpit_room<'a, 'f, 's, H>(
        &self,
        admission: &ActivitiesOwner<'_, 'a, 'f, 's, H>,
        owner: &ActivityHandoffOwner,
        binding: crate::durability::activity_handoff::soulpit::SoulpitBinding,
        now_micros: u64,
        global_tick: bool,
    ) -> Result<Option<u64>, SoulpitOwnerPassFailure>
    where
        H: ActivitiesHost<'a> + Deref<Target = AdmissionOwners<'a, 'f, 's>>;
    async fn enter_soulpit<'a, 'f, 's, H>(
        &self,
        admission: &ActivitiesOwner<'_, 'a, 'f, 's, H>,
        request: SoulpitEntryIntent,
    ) -> Result<Option<UseOutcome>, ()>
    where
        H: ActivitiesHost<'a> + Deref<Target = AdmissionOwners<'a, 'f, 's>>;
    async fn return_from_soulpit<'a, 'f, 's, H>(
        &self,
        admission: &ActivitiesOwner<'_, 'a, 'f, 's, H>,
        actor: ExactActorRef,
        session: GameSessionId,
        command_id: u64,
    ) -> Result<(), ()>
    where
        H: ActivitiesHost<'a> + Deref<Target = AdmissionOwners<'a, 'f, 's>>;
}

impl NativeSoulpitOwner for NativeSoulpitHandoff {
    async fn drive_soulpit_locked<'a, 'f, 's, H>(
        &self,
        admission: &ActivitiesOwner<'_, 'a, 'f, 's, H>,
        now_micros: u64,
        global_tick: bool,
        _cycle: tokio::sync::MutexGuard<'_, ()>,
        holder_retry: &mut crate::durability::activity_handoff::soulpit::SoulpitHolderRetry,
    ) -> Result<SoulpitWake, SoulpitOwnerPassFailure>
    where
        H: ActivitiesHost<'a> + Deref<Target = AdmissionOwners<'a, 'f, 's>>,
    {
        let (channel, fence) = {
            let runtime = admission.runtime.lock().await;
            (runtime.binding(), runtime.owner_fence().map(|_| ()))
        };
        let world = channel.runtime_scope().world_id();
        let generation = channel.scope_generation().get();
        let local = |step, error| {
            SoulpitOwnerPassFailure::new(
                step,
                generation,
                Some((generation, channel.node_id())),
                error,
            )
        };
        let node = admission.holder.fact();
        if channel.node_id() != node.node_id()
            || channel.node_registration_revision() != node.registration_revision()
        {
            return Err(local(
                "channel_owner_fence",
                SoulpitRuntimeError::InvalidScope,
            ));
        }
        fence.map_err(|error| local("channel_owner_fence", error.into()))?;
        let owner = ActivityHandoffOwner::new(admission.root.clone());
        let cursor = &admission.activity_runtimes.soulpit_after;
        let lock_cursor = || {
            cursor
                .lock()
                .map_err(|_| local("soulpit_after", SoulpitRuntimeError::RegistryPoisoned))
        };
        let mut after = *lock_cursor()?;
        // A retried traversal resumes at the failed room. Revisit completed rooms
        // promptly to recover deadlines accumulated before the interruption.
        let mut next = after.and(read_retry_deadline(now_micros, None));
        loop {
            // Discovery shares the first room's grant, so the page read cannot
            // consume every fairness window before any room is driven.
            let (bindings, first_due) = admission
                .root
                .with_background_operation(async {
                    // Discovery must yield the holder on SQL contention even when there are no rooms.
                    let bindings = admission
                        .root
                        .with_periodic_lock_budget(owner.active_soulpits_with_retry(
                            admission.character,
                            admission.holder,
                            world,
                            after,
                            holder_retry,
                        ))
                        .await
                        .map_err(|error| {
                            SoulpitOwnerPassFailure::new(
                                "active_soulpits",
                                generation,
                                None,
                                SoulpitWriteError::from(error).into(),
                            )
                            .for_scope(channel.runtime_scope())
                        })?;
                    let due = if let Some(binding) = bindings.first() {
                        self.drive_soulpit_room(
                            admission,
                            &owner,
                            *binding,
                            now_micros,
                            global_tick,
                        )
                        .await?
                    } else {
                        None
                    };
                    Ok::<_, SoulpitOwnerPassFailure>((bindings, due))
                })
                .await?;
            if let Some(first) = bindings.first() {
                *lock_cursor()? = Some(first.handoff_id);
            }
            if let Some(due) = first_due {
                next = Some(next.map_or(due, |old: u64| old.min(due)));
            }
            for binding in bindings.iter().skip(1) {
                let due = admission
                    .root
                    .with_background_operation(self.drive_soulpit_room(
                        admission,
                        &owner,
                        *binding,
                        now_micros,
                        global_tick,
                    ))
                    .await?;
                *lock_cursor()? = Some(binding.handoff_id);
                if let Some(due) = due {
                    next = Some(next.map_or(due, |old: u64| old.min(due)));
                }
            }
            if bindings.len() < 15 {
                // A completed traversal must revisit its rooms at their next
                // deadline, rather than spend that turn on an empty tail page.
                *lock_cursor()? = None;
                break;
            }
            after = bindings.last().map(|binding| binding.handoff_id);
        }
        for registered in admission
            .activity_runtimes
            .activity_owners()
            .map_err(|_| local("activity_owners", SoulpitRuntimeError::RegistryPoisoned))?
        {
            if registered.template.as_ref().is_none_or(|template| {
                template.key != crate::content::soulpit_activity::SOULPIT_TEMPLATE_KEY
                    || template.revision
                        != crate::content::soulpit_activity::SOULPIT_TEMPLATE_REVISION
            }) {
                continue;
            }
            let binding = registered.runtime.lock().await.binding();
            let actual = Some((binding.scope_generation().get(), binding.node_id()));
            let cleaned = admission
                .root
                .with_background_operation(
                    crate::gameplay_transport::soulpit::owner_runtime::cleanup_terminal(
                        admission,
                        &registered,
                    ),
                )
                .await;
            if let Err(error) = cleaned {
                // The empty Instance may be retired and unregistered between the list
                // above and this cleanup. Then nothing is left to clean here.
                if error.lost_owner() && admission.activity_runtimes.was_retired(&registered) {
                    continue;
                }
                return Err(SoulpitOwnerPassFailure::new(
                    "cleanup_terminal",
                    registered.generation,
                    actual,
                    error,
                )
                .for_scope(registered.scope));
            }
        }
        Ok(SoulpitWake::Scheduled(next))
    }

    async fn drive_soulpit_room<'a, 'f, 's, H>(
        &self,
        admission: &ActivitiesOwner<'_, 'a, 'f, 's, H>,
        owner: &ActivityHandoffOwner,
        binding: crate::durability::activity_handoff::soulpit::SoulpitBinding,
        now_micros: u64,
        global_tick: bool,
    ) -> Result<Option<u64>, SoulpitOwnerPassFailure>
    where
        H: ActivitiesHost<'a> + Deref<Target = AdmissionOwners<'a, 'f, 's>>,
    {
        let generation = binding.generation.get();
        // Discovery selected rows fenced to this holder and generation.
        let node = admission.holder.fact();
        let observed = Some((generation, node.node_id()));
        let fail = |step, error| {
            SoulpitOwnerPassFailure::new(step, generation, observed, error).for_scope(binding.scope)
        };
        let registered = match admission.activity_runtimes.get(binding.scope, generation) {
            Some(registered) => registered,
            None => admission
                .activity_runtimes
                .activity_owners()
                .map_err(|_| fail("activity_owners", SoulpitRuntimeError::RegistryPoisoned))?
                .into_iter()
                .find(|registered| registered.scope == binding.scope)
                .ok_or_else(|| {
                    fail("activity_runtime_get", SoulpitRuntimeError::FenceNotVisible)
                })?,
        };
        // A room retired after the discovery read is gone, not broken: the next pass
        // reads the bindings again.
        let retired = |error: SoulpitRuntimeError| {
            if error.lost_owner() && admission.activity_runtimes.was_retired(&registered) {
                SoulpitRuntimeError::FenceNotVisible
            } else {
                error
            }
        };
        {
            let runtime = registered.runtime.lock().await;
            let actual = runtime.binding();
            let fail = |error| {
                SoulpitOwnerPassFailure::new(
                    "instance_owner_fence",
                    generation,
                    Some((actual.scope_generation().get(), actual.node_id())),
                    error,
                )
            };
            if actual.runtime_scope() != binding.scope
                || actual.scope_generation() != binding.generation
                || actual.node_id() != node.node_id()
                || actual.node_registration_revision() != node.registration_revision()
            {
                return Err(fail(SoulpitRuntimeError::InvalidScope));
            }
            runtime
                .owner_fence()
                .map_err(|error| fail(retired(error.into())))?;
        }
        let members = owner
            .soulpit_members(admission.character, admission.holder, binding)
            .await
            .map_err(|error| fail("soulpit_members", SoulpitWriteError::from(error).into()))?;
        crate::gameplay_transport::soulpit::owner_runtime::drive_registered(
            admission,
            &registered,
            SoulpitActivityBinding {
                handoff_id: binding.handoff_id,
                scope: binding.scope,
                generation: binding.generation,
            },
            &members,
            now_micros,
            global_tick,
        )
        .await
        .map_err(|error| fail("drive_registered", retired(error)))
    }

    async fn enter_soulpit<'a, 'f, 's, H>(
        &self,
        admission: &ActivitiesOwner<'_, 'a, 'f, 's, H>,
        request: SoulpitEntryIntent,
    ) -> Result<Option<UseOutcome>, ()>
    where
        H: ActivitiesHost<'a> + Deref<Target = AdmissionOwners<'a, 'f, 's>>,
    {
        admission.enter_shared_soulpit(request).await
    }

    async fn return_from_soulpit<'a, 'f, 's, H>(
        &self,
        admission: &ActivitiesOwner<'_, 'a, 'f, 's, H>,
        actor: ExactActorRef,
        session: GameSessionId,
        command_id: u64,
    ) -> Result<(), ()>
    where
        H: ActivitiesHost<'a> + Deref<Target = AdmissionOwners<'a, 'f, 's>>,
    {
        return_shared_soulpit(admission, actor, session, command_id).await
    }
}

async fn return_shared_soulpit<'a, 'f, 's, H>(
    admission: &ActivitiesOwner<'_, 'a, 'f, 's, H>,
    actor: ExactActorRef,
    session: GameSessionId,
    command_id: u64,
) -> Result<(), ()>
where
    H: ActivitiesHost<'a> + Deref<Target = AdmissionOwners<'a, 'f, 's>>,
{
    let _cycle = admission.activity_runtimes.soulpit_transitions.lock().await;
    let admitted = admission.activity_runtimes.connection(session).ok_or(())?;
    if admitted.runtime_actor != Some(actor) {
        return Err(());
    }
    let fence = admitted.item_fence.ok_or(())?;
    let owner = ActivityHandoffOwner::new(admission.root.clone());
    let retry = AdmissionRetryBudget::for_command(admission.root);
    let mut after = None;
    let mut holder_retry =
        crate::durability::activity_handoff::soulpit::SoulpitHolderRetry::new("return_command");
    let binding = loop {
        let bindings = read_with_budget(&retry, async || {
            owner
                .active_soulpits_with_retry(
                    admission.character,
                    admission.holder,
                    admitted.world_id,
                    after,
                    &mut holder_retry,
                )
                .await
        })
        .await
        .map_err(|_| ())?;
        if let Some(binding) = bindings.iter().find(|binding| {
            binding.scope == fence.runtime_scope
                && binding.generation == fence.scope_ownership_generation
        }) {
            break *binding;
        }
        if bindings.len() < 15 {
            return Err(());
        }
        after = bindings.last().map(|binding| binding.handoff_id);
    };
    let members = read_with_budget(&retry, async || {
        owner
            .soulpit_members(admission.character, admission.holder, binding)
            .await
    })
    .await
    .map_err(|_| ())?;
    let member = members
        .iter()
        .find(|member| member.session == session && member.character == fence.character_id)
        .ok_or(())?;
    let registered = admission
        .activity_runtimes
        .get(binding.scope, binding.generation.get())
        .ok_or(())?;
    let view_host = admission.host.runtime_view(&registered);
    admission
        .view_of(&view_host)
        .leave_soulpit(
            SoulpitActivityBinding {
                handoff_id: binding.handoff_id,
                scope: binding.scope,
                generation: binding.generation,
            },
            &members,
            *member,
            admission.owner_now().get(),
        )
        .await
        .map_err(|_| ())?;
    match admission
        .return_native_activity(admitted, command_id, ActivityReturnReason::Exit)
        .await?
    {
        NativeActivityOutcome::Committed(commit) => admission.publish_activity_commit(&commit),
        NativeActivityOutcome::Refused(_) => Err(()),
    }
}

impl<'a, 'f, 's, H> ActivitiesOwner<'_, 'a, 'f, 's, H>
where
    H: ActivitiesHost<'a> + Deref<Target = AdmissionOwners<'a, 'f, 's>>,
{
    #[allow(clippy::result_unit_err)]
    pub fn soulpit_result(&self, result: NativeActivityOutcome) -> Result<Option<UseOutcome>, ()> {
        match result {
            NativeActivityOutcome::Committed(commit) => {
                self.publish_activity_commit(&commit)?;
                Ok(Some(outcome(UseDisposition::Committed)))
            }
            NativeActivityOutcome::Refused(_) => Ok(Some(outcome(UseDisposition::Rejected))),
        }
    }

    #[allow(clippy::result_unit_err)]
    pub async fn enter_shared_soulpit(
        &self,
        request: SoulpitEntryIntent,
    ) -> Result<Option<UseOutcome>, ()> {
        let _cycle = self.activity_runtimes.soulpit_transitions.lock().await;
        let Some(admitted) = self
            .activity_runtimes
            .connection(request.command.game_session_id)
        else {
            return Ok(request.selected.map(|_| outcome(UseDisposition::Rejected)));
        };
        if admitted.runtime_actor != Some(request.actor)
            || admitted.item_fence != request.command.item_fence
        {
            return Ok(Some(outcome(UseDisposition::Rejected)));
        }
        if let Some(replay) = self
            .retry_native_soulpit(
                admitted,
                request.command.command_id,
                &request.encoded_intent,
            )
            .await?
        {
            return self.soulpit_result(replay);
        }
        let Some(selected) = request.selected else {
            return Ok(None);
        };
        let native = self
            .active_generation
            .and_then(crate::content::ActiveGeneration::native_gameplay)
            .ok_or(())?;
        let solo = matches!(&selected, SoulpitSelection::Soulseals { .. });
        let funding = match selected {
            SoulpitSelection::Core(core) => crate::durability::soulpit::SoulpitFunding::Core {
                source: core.item_instance_id,
                definition: core.definition,
            },
            SoulpitSelection::Soulseals { species } => {
                crate::durability::soulpit::SoulpitFunding::Soulseals { species }
            }
        };
        let species = match &funding {
            crate::durability::soulpit::SoulpitFunding::Core { definition, .. } => {
                let Some(species) =
                    crate::durability::item_craft::soulpit::entry_species(native, definition)
                else {
                    return Ok(Some(outcome(UseDisposition::Rejected)));
                };
                species
            }
            crate::durability::soulpit::SoulpitFunding::Soulseals { species } => species.as_str(),
        };
        let Some(record) = native
            .creature_profiles()
            .records
            .iter()
            .find(|record| record.profile.target.key == species)
        else {
            return Ok(Some(outcome(UseDisposition::Rejected)));
        };
        {
            let runtime = self.runtime.lock().await;
            if crate::ai_think::CreatureAiTable::qualify_soulpit_creature(
                &runtime,
                native,
                &record.profile.target,
            )
            .is_err()
            {
                return Ok(Some(outcome(UseDisposition::Rejected)));
            }
        }
        let Some(fence) = admitted.item_fence else {
            return Ok(Some(outcome(UseDisposition::Rejected)));
        };
        if !admitted
            .continuity
            .selected_capabilities
            .contains(oteryn_protocol_oteryn::boss_encounter::CAPABILITY_BOSS_ENCOUNTER_V1)
        {
            return Ok(Some(outcome(UseDisposition::Rejected)));
        }
        let retry = AdmissionRetryBudget::for_command(self.root);
        if let Err(refusal) = self.ensure_soulpit_template_runtime(&retry).await {
            let disposition = match refusal {
                ActivityRefusal::Busy => UseDisposition::NotPossible,
                _ => UseDisposition::Rejected,
            };
            return Ok(Some(outcome(disposition)));
        }
        let template = self.activity_runtimes.soulpit_template().ok_or(())?;
        let mut after = None;
        let owner = ActivityHandoffOwner::new(self.root.clone());
        let destination = loop {
            let candidates = match read_with_budget(&retry, async || {
                owner
                    .ready_allocations(self.character, self.holder, admitted.world_id, after)
                    .await
            })
            .await
            {
                Ok(candidates) => candidates,
                Err(ActivityRefusal::Busy) => {
                    return Ok(Some(outcome(UseDisposition::NotPossible)));
                }
                Err(_) => return Err(()),
            };
            let mut found = None;
            for allocation in &candidates {
                if let Some(registered) = self
                    .activity_runtimes
                    .get(allocation.scope, allocation.generation.get())
                    && registered.assignment_source_revision == allocation.source_revision
                    && registered.template.as_ref().is_some_and(|key| {
                        key.key == template.template_key()
                            && key.revision == template.template_revision()
                    })
                {
                    found = Some((registered, allocation.clone()));
                    break;
                }
            }
            if let Some(found) = found {
                break found;
            }
            if candidates.len() < 15 {
                return Ok(Some(outcome(UseDisposition::Rejected)));
            }
            let Some(crate::foundation::RuntimeScopeRefV1::Instance { instance_id, .. }) =
                candidates.last().map(|a| a.scope)
            else {
                return Err(());
            };
            after = Some(instance_id);
        };
        let (registered, allocation) = destination;
        let mut participants = Vec::new();
        let mut facts = Vec::new();
        {
            let runtime = self.runtime.lock().await;
            runtime.owner_fence().map_err(|_| ())?;
            let census = runtime.positioned_actor_census().map_err(|_| ())?;
            // Crystal 201189f data-global/scripts/quests/soulpit/soulpit_fight.lua:37-77:
            // every occupied staging tile participates; reject before burning a core.
            for slot in 0..if solo { 1 } else { soulpit::MAX_PARTICIPANTS } {
                let (x, first_y, floor) = SOULPIT_STATIONS.leader;
                let y = first_y + i32::try_from(slot).map_err(|_| ())?;
                let mut occupants = census.iter().filter(|(_, at, session)| {
                    let p = at.position();
                    session.is_some() && (p.x, p.y, p.floor) == (x, y, floor)
                });
                let Some((actor, position, Some(session))) = occupants.next() else {
                    continue;
                };
                if occupants.next().is_some() {
                    return Ok(Some(outcome(UseDisposition::Rejected)));
                }
                let member = self.activity_runtimes.connection(*session).ok_or(())?;
                let member_fence = member.item_fence.ok_or(())?;
                if member.runtime_actor != Some(*actor)
                    || member_fence.runtime_scope != fence.runtime_scope
                    || member_fence.scope_ownership_generation != fence.scope_ownership_generation
                    || !member.continuity.selected_capabilities.contains(
                        oteryn_protocol_oteryn::boss_encounter::CAPABILITY_BOSS_ENCOUNTER_V1,
                    )
                {
                    return Ok(Some(outcome(UseDisposition::Rejected)));
                }
                let source = self.placed_record(&runtime, position.position());
                let exit = self.placed_record(
                    &runtime,
                    MovementLocalPosition {
                        x: i32::from(EXIT_POSITION.x),
                        y: i32::from(EXIT_POSITION.y),
                        floor: 8,
                    },
                );
                let cell = soulpit::entry_destination(slot as u8).map_err(|_| ())?;
                participants.push(ActivityParticipant {
                    source: member_fence,
                    destination_game_session_id: SecureIdentifiers.game_session_id().ok_or(())?,
                    destination_transport: Some(SecureIdentifiers.transport_ref().ok_or(())?),
                    selected_capabilities: member.continuity.selected_capabilities.to_vec(),
                    source_position: source.record,
                    source_position_write_sequence: source.write_sequence,
                    destination_cell: LastPositionCell {
                        x: i32::from(cell.x),
                        y: i32::from(cell.y),
                        floor: 8,
                    },
                    exit_position: exit.record,
                });
                facts.push(SoulpitParticipantFact {
                    character: member_fence.character_id,
                    game_master: false,
                });
            }
        }
        if !participants
            .iter()
            .any(|p| p.source == fence && p.source_position.cell.y == SOULPIT_STATIONS.leader.1)
        {
            return Ok(Some(outcome(UseDisposition::Rejected)));
        }
        let destination_content = {
            let runtime = registered.runtime.lock().await;
            runtime.owner_fence().map_err(|_| ())?;
            ActivityContentPin {
                coordinate_frame_digest: runtime.content_pin().frame_binding_digest(),
                map_revision_digest: runtime.map_revision_digest(),
                server_artifact_digest: runtime.content_pin().server_artifact_digest(),
            }
        };
        let handoff_id = *SecureIdentifiers.game_session_id().ok_or(())?.as_bytes();
        #[cfg(any(test, feature = "test-support"))]
        let handoff_id = crate::gameplay_transport::soulpit::SOULPIT_TEST_HANDOFF_ID
            .try_with(|id| *id)
            .unwrap_or(handoff_id);
        let entry = SoulpitEntryRequest {
            handoff_id,
            command: CommandRef::new(
                request.command.game_session_id,
                CommandId::new(request.command.command_id).map_err(|_| ())?,
            ),
            funding,
            intent: request.encoded_intent,
            started_at_micros: self.owner_now().get(),
            participants: facts,
        };
        let group = ActivityEnterRequest {
            handoff_id,
            command_id: request.command.command_id,
            initiating_character_id: crate::foundation::CharacterId::decode(
                fence.character_id.as_bytes(),
            )
            .map_err(|_| ())?,
            source_activation_sequence: None,
            activity_key: SOULPIT_ACTIVITY_KEY.into(),
            template_revision: template.template_revision().into(),
            content_revision: template.content_revision().into(),
            destination_scope: allocation.scope,
            destination_generation: allocation.generation,
            destination_assignment_source_revision: allocation.source_revision,
            destination_content,
            time_limit_ms: soulpit::TIME_LIMIT_MICROS / 1000,
            participants,
        };
        self.soulpit_result(self.enter_native_soulpit(group, entry).await?)
    }
}

#[test]
fn soulpit_progress_commit_failures_schedule_a_fresh_owner_pass() {
    for error in [
        DurabilityError::CommitOutcomeUnknown,
        DurabilityError::Database(SqlxFailureClass::Deadlock),
        DurabilityError::Database(SqlxFailureClass::ServerCondition),
    ] {
        let pass = SoulpitOwnerPassFailure::new(
            "commit_soulpit_progress",
            1,
            None,
            SoulpitWriteError::from(error).into(),
        );
        assert!(pass.transient(), "{pass:?}");
    }
}
