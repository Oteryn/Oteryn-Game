//! The production adapter uses the same native reservation and durable group owner
//! as other activities. It cannot allocate an Instance or clone Channel authority.
use super::super::connection::AdmissionRefusal;
use super::super::connection::{ConnectionIdentifiers, UseOutcome};
use super::super::native_activity::NativeActivityOutcome;
use super::super::{AdmissionRetryBudget, ComposedFreshAdmission, SecureIdentifiers};
use super::{SoulpitEntryIntent, outcome, runtime::SoulpitRuntimeError};
use crate::durability::activity_handoff::{
    ActivityContentPin, ActivityEnterRequest, ActivityHandoffOwner, ActivityParticipant,
    ActivityRefusal, ActivityReturnReason,
};
use crate::durability::character_last_position::LastPositionCell;
use crate::durability::soulpit::{
    SOULPIT_ACTIVITY_KEY, SoulpitEntryRequest, SoulpitParticipantFact,
};
use crate::durability::{DurabilityError, SqlxFailureClass, soulpit::SoulpitWriteError};
use crate::foundation::{
    CommandId, CommandRef, ExactActorRef, GameSessionId, MovementLocalPosition, NodeId,
    RuntimeScopeRefV1,
};
use oteryn_gameplay_domain::domain::soulpit::{self, EXIT_POSITION};
use oteryn_protocol_oteryn::world_object::UseDisposition;

pub use oteryn_gameplay_dispatch_core::gameplay_transport::soulpit::handoff_owner::NativeSoulpitHandoff;

// Holder unavailability means the pass failed at checkout. Other failures,
// including lost current authority and unknown commits, retain their fail-closed path.
fn classify_read(error: DurabilityError) -> AdmissionRefusal {
    match error {
        error if error.is_holder_unavailable() => AdmissionRefusal::Unavailable,
        _ => AdmissionRefusal::Rejected,
    }
}

pub(super) async fn read_with_budget<T>(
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

pub(super) const READ_RETRY_MICROS: u64 = 10_000;

fn read_retry_deadline(now: u64, prior: Option<u64>) -> Option<u64> {
    let retry = now.saturating_add(READ_RETRY_MICROS);
    Some(prior.map_or(retry, |prior| prior.min(retry)))
}

pub(super) async fn lock_owner_cycle<'a>(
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
    pub(super) fn scheduled_due(&self) -> Option<u64> {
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
    pub(in crate::gameplay_transport) step: &'static str,
    pub(in crate::gameplay_transport) expected_generation: u64,
    pub(in crate::gameplay_transport) actual_generation: Option<u64>,
    pub(in crate::gameplay_transport) actual_node: Option<NodeId>,
    // Boxed so the pass result stays small (clippy::result_large_err).
    error: Box<SoulpitRuntimeError>,
    scope: Option<RuntimeScopeRefV1>,
}

impl SoulpitOwnerPassFailure {
    fn new(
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

    fn for_scope(mut self, scope: RuntimeScopeRefV1) -> Self {
        self.scope = Some(scope);
        self
    }

    pub(super) async fn observe_assignment(
        &mut self,
        admission: &ComposedFreshAdmission<'_, '_, '_>,
    ) {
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

    fn durability_error(&self) -> Option<&DurabilityError> {
        match &*self.error {
            SoulpitRuntimeError::Durable(SoulpitWriteError::Unavailable(error)) => Some(error),
            _ => None,
        }
    }

    pub(super) fn holder_busy(&self) -> bool {
        self.durability_error()
            .as_ref()
            .is_some_and(|error| error.is_holder_unavailable())
    }

    pub(in crate::gameplay_transport) fn transient(&self) -> bool {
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
                        | DurabilityError::Database(SqlxFailureClass::RetryableStatement)
                )
            )
    }

    pub(in crate::gameplay_transport) fn error_token(&self) -> String {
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

/// See `SoulpitFixtureDrive`.
#[cfg(test)]
impl oteryn_gameplay_dispatch_core::gameplay_transport::soulpit::handoff_owner::SoulpitFixtureDrive
    for ComposedFreshAdmission<'_, '_, '_>
{
    type Wake = SoulpitWake;
    type Failure = SoulpitOwnerPassFailure;

    async fn drive_soulpit(
        &self,
        owner: &NativeSoulpitHandoff,
        now_micros: u64,
        global_tick: bool,
    ) -> Result<SoulpitWake, SoulpitOwnerPassFailure> {
        let (cycle, now_micros) = lock_owner_cycle(
            &self.activity_runtimes.soulpit_transitions,
            now_micros,
            || self.owner_now().get(),
        )
        .await;
        owner
            .drive_soulpit_locked(
                self,
                now_micros,
                global_tick,
                cycle,
                &mut crate::durability::activity_handoff::soulpit::SoulpitHolderRetry::new(
                    "source_fixture",
                ),
            )
            .await
    }
}

/// The Soulpit owner work, which reaches the admission.
pub(super) trait NativeSoulpitOwner {
    async fn drive_soulpit_locked(
        &self,
        admission: &ComposedFreshAdmission<'_, '_, '_>,
        now_micros: u64,
        global_tick: bool,
        _cycle: tokio::sync::MutexGuard<'_, ()>,
        holder_retry: &mut crate::durability::activity_handoff::soulpit::SoulpitHolderRetry,
    ) -> Result<SoulpitWake, SoulpitOwnerPassFailure>;
    async fn drive_soulpit_room(
        &self,
        admission: &ComposedFreshAdmission<'_, '_, '_>,
        owner: &ActivityHandoffOwner,
        binding: crate::durability::activity_handoff::soulpit::SoulpitBinding,
        now_micros: u64,
        global_tick: bool,
    ) -> Result<Option<u64>, SoulpitOwnerPassFailure>;
    async fn enter_soulpit(
        &self,
        admission: &ComposedFreshAdmission<'_, '_, '_>,
        request: SoulpitEntryIntent,
    ) -> Result<Option<UseOutcome>, ()>;
    async fn return_from_soulpit(
        &self,
        admission: &ComposedFreshAdmission<'_, '_, '_>,
        actor: ExactActorRef,
        session: GameSessionId,
        command_id: u64,
    ) -> Result<(), ()>;
}

impl NativeSoulpitOwner for NativeSoulpitHandoff {
    async fn drive_soulpit_locked(
        &self,
        admission: &ComposedFreshAdmission<'_, '_, '_>,
        now_micros: u64,
        global_tick: bool,
        _cycle: tokio::sync::MutexGuard<'_, ()>,
        holder_retry: &mut crate::durability::activity_handoff::soulpit::SoulpitHolderRetry,
    ) -> Result<SoulpitWake, SoulpitOwnerPassFailure> {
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
            admission
                .root
                .with_background_operation(super::owner_runtime::cleanup_terminal(
                    admission,
                    &registered,
                ))
                .await
                .map_err(|error| {
                    SoulpitOwnerPassFailure::new(
                        "cleanup_terminal",
                        registered.generation,
                        actual,
                        error,
                    )
                    .for_scope(registered.scope)
                })?;
        }
        Ok(SoulpitWake::Scheduled(next))
    }

    async fn drive_soulpit_room(
        &self,
        admission: &ComposedFreshAdmission<'_, '_, '_>,
        owner: &ActivityHandoffOwner,
        binding: crate::durability::activity_handoff::soulpit::SoulpitBinding,
        now_micros: u64,
        global_tick: bool,
    ) -> Result<Option<u64>, SoulpitOwnerPassFailure> {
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
            runtime.owner_fence().map_err(|error| fail(error.into()))?;
        }
        let members = owner
            .soulpit_members(admission.character, admission.holder, binding)
            .await
            .map_err(|error| fail("soulpit_members", SoulpitWriteError::from(error).into()))?;
        super::owner_runtime::drive_registered(
            admission,
            &registered,
            super::runtime::SoulpitActivityBinding {
                handoff_id: binding.handoff_id,
                scope: binding.scope,
                generation: binding.generation,
            },
            &members,
            now_micros,
            global_tick,
        )
        .await
        .map_err(|error| fail("drive_registered", error))
    }

    async fn enter_soulpit(
        &self,
        admission: &ComposedFreshAdmission<'_, '_, '_>,
        request: SoulpitEntryIntent,
    ) -> Result<Option<UseOutcome>, ()> {
        admission.enter_shared_soulpit(request).await
    }

    async fn return_from_soulpit(
        &self,
        admission: &ComposedFreshAdmission<'_, '_, '_>,
        actor: ExactActorRef,
        session: GameSessionId,
        command_id: u64,
    ) -> Result<(), ()> {
        return_shared_soulpit(admission.clone(), actor, session, command_id).await
    }
}

async fn return_shared_soulpit<'a, 'f, 's>(
    admission: ComposedFreshAdmission<'a, 'f, 's>,
    actor: ExactActorRef,
    session: GameSessionId,
    command_id: u64,
) -> Result<(), ()> {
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
    admission
        .runtime_view(&registered)
        .leave_soulpit(
            super::runtime::SoulpitActivityBinding {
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

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) fn soulpit_result(
        &self,
        result: NativeActivityOutcome,
    ) -> Result<Option<UseOutcome>, ()> {
        match result {
            NativeActivityOutcome::Committed(commit) => {
                self.publish_activity_commit(&commit)?;
                Ok(Some(outcome(UseDisposition::Committed)))
            }
            NativeActivityOutcome::Refused(_) => Ok(Some(outcome(UseDisposition::Rejected))),
        }
    }

    pub(in crate::gameplay_transport) async fn enter_shared_soulpit(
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
        let solo = matches!(
            &selected,
            super::handoff::SoulpitSelection::Soulseals { .. }
        );
        let funding = match selected {
            super::handoff::SoulpitSelection::Core(core) => {
                crate::durability::soulpit::SoulpitFunding::Core {
                    source: core.item_instance_id,
                    definition: core.definition,
                }
            }
            super::handoff::SoulpitSelection::Soulseals { species } => {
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
                let (x, first_y, floor) =
                    super::super::task_board::soulseals::SOULPIT_STATIONS.leader;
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
        if !participants.iter().any(|p| {
            p.source == fence
                && p.source_position.cell.y
                    == super::super::task_board::soulseals::SOULPIT_STATIONS
                        .leader
                        .1
        }) {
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
        #[cfg(test)]
        let handoff_id = super::SOULPIT_TEST_HANDOFF_ID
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

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod read_retry_tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn soulpit_owner_busy_reads_retry_next_deadline_without_masking_authority_loss() {
        let transient = |error: DurabilityError| {
            SoulpitOwnerPassFailure::new(
                "active_soulpits",
                1,
                None,
                SoulpitWriteError::from(error).into(),
            )
            .transient()
        };
        assert!(transient(DurabilityError::Database(
            SqlxFailureClass::RetryableStatement
        )));
        assert!(!transient(DurabilityError::Database(
            SqlxFailureClass::Database(None)
        )));
        assert!(
            transient(DurabilityError::RootPassDeadlineExceeded),
            "a read deadline is not proof that the Channel owner became stale"
        );
        assert!(transient(DurabilityError::RootNotReady));
        assert!(
            transient(DurabilityError::Unavailable),
            "an unobserved fence needs another read"
        );
        assert!(!transient(DurabilityError::InvalidStoredState));
        assert!(!transient(DurabilityError::CommitOutcomeUnknown));
        assert_eq!(read_retry_deadline(1_000, None), Some(11_000));
        assert_eq!(read_retry_deadline(1_000, Some(5_000)), Some(5_000));
    }

    #[test]
    fn soulpit_command_reads_retry_only_busy_root_under_existing_budget() -> Result<(), String> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .map_err(|error| format!("{error:?}"))?;
        runtime.block_on(async {
            tokio::time::pause();
            let budget = AdmissionRetryBudget {
                deadline: tokio::time::Instant::now() + Duration::from_secs(1),
                backoff: Duration::from_millis(50),
                retry_holder: true,
                stale_rounds: 1,
                root: None,
                _foreground: None,
                waiter: std::sync::OnceLock::new(),
            };
            let mut calls = 0;
            let result = read_with_budget(&budget, async || {
                calls += 1;
                if calls == 1 {
                    Err(DurabilityError::RootNotReady)
                } else {
                    Ok(7)
                }
            })
            .await;
            assert_eq!(result, Ok(7));
            assert_eq!(calls, 2);
            let mut calls = 0;
            let result = read_with_budget::<()>(&budget, async || {
                calls += 1;
                Err(DurabilityError::Unavailable)
            })
            .await;
            assert_eq!(result, Err(ActivityRefusal::AuthorityRejected));
            assert_eq!(calls, 1);
        });
        Ok(())
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod clock_contention_tests {
    use super::lock_owner_cycle;
    use crate::domain::soulpit::SoulpitEncounter;
    use std::sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    };
    use tokio::sync::{Mutex, oneshot};

    #[test]
    fn soulpit_tick_clock_waits_for_entry_transition() -> Result<(), String> {
        contention(false)
    }

    #[test]
    fn soulpit_tick_clock_waits_for_exit_transition() -> Result<(), String> {
        contention(true)
    }

    fn contention(exit: bool) -> Result<(), String> {
        fn debug(error: impl std::fmt::Debug) -> String {
            format!("{error:?}")
        }
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .map_err(debug)?;
        runtime.block_on(async {
            let gate = Arc::new(Mutex::new(()));
            let clock = Arc::new(AtomicU64::new(100));
            let encounter = Arc::new(Mutex::new(if exit {
                Some(SoulpitEncounter::new(100, &[0, 1]).map_err(debug)?)
            } else {
                None
            }));
            let held = gate.lock().await;
            let (queued, waiting) = oneshot::channel();
            let tick_gate = Arc::clone(&gate);
            let tick_clock = Arc::clone(&clock);
            let tick_encounter = Arc::clone(&encounter);
            let tick = tokio::spawn(async move {
                queued
                    .send(())
                    .map_err(|_| "clock waiter receiver closed".to_string())?;
                let (_guard, now) =
                    lock_owner_cycle(&tick_gate, 100, || tick_clock.load(Ordering::SeqCst)).await;
                tick_encounter
                    .lock()
                    .await
                    .as_mut()
                    .ok_or("entry encounter")?
                    .advance(now)
                    .map_err(debug)?;
                Ok::<_, String>(now)
            });
            // On this current-thread runtime, the waiter reaches the held gate before
            // this receiver resumes. No guessed sleep controls the contention.
            waiting.await.map_err(debug)?;
            if exit {
                encounter
                    .lock()
                    .await
                    .as_mut()
                    .ok_or("exit encounter")?
                    .leave(1, 200)
                    .map_err(debug)?;
            } else {
                *encounter.lock().await = Some(SoulpitEncounter::new(200, &[0, 1]).map_err(debug)?);
            }
            clock.store(200, Ordering::SeqCst);
            drop(held);
            assert_eq!(tick.await.map_err(debug)??, 200);
            // Existing trusted PG scenarios can advance a future owner deadline without
            // sleeping. Preserve that lower bound while taking the fresh clock sample.
            let (_guard, now) = lock_owner_cycle(&gate, 300, || clock.load(Ordering::SeqCst)).await;
            assert_eq!(now, 300);
            Ok(())
        })
    }
}
