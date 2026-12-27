//! D1103: Dawnport NPC confirmation through the existing Character build writer.
//!
//! The request builder preserves cumulative progress. The native caller uses the admitted
//! per-session NPC conversation, saves actual pending training, reads current build/stance,
//! retains one occurrence and commits through the Character revision slot. A historical
//! receipt never substitutes for independently current session/actor authority.
//! Dawnport caps remain specifically unqualified; no cap,
//! departure destination or world-start coordinate is inferred here.

use crate::domain::CharacterId;
use crate::durability::character_authority::{
    CharacterAuthorityError, ReconciledCharacterAuthority,
};
use crate::durability::character_build::NO_VOCATION;
use crate::durability::character_build::{
    BuildCause, BuildChangeRequest, BuildCommitOutcome, BuildFormula, BuildOccurrence,
    CommittedBuildChange, DurableBuildState, convert_vocation,
};
use crate::durability::character_progression::{
    CharacterProgressionError, CurrentCharacterGameplayFence,
};
use crate::durability::character_revision_sequencer::RevisionSlot;
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::durability::runtime_scope_assignment::NodeIncarnationProof;
use crate::durability::{DurabilityError, DurabilityRoot};
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId, GameSessionState};
use crate::gameplay_transport::host::{ProgressionHost, ProgressionOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::training_save::TrainingSave;
use oteryn_gameplay_dispatch_core::gameplay_transport::npc_command::dialogue::services::TEXT as LINES;
use oteryn_gameplay_dispatch_core::gameplay_transport::vocation_choice::{
    ConfirmedNpcVocation, RetainedNpcVocation,
};
use oteryn_gameplay_npc::npc_command::NpcTalkOutcome;
use oteryn_gameplay_npc::vocation_choice::answer;
use oteryn_protocol_oteryn::npc_service::NpcTalkIntent;

/// Always derive `after` using the same cumulative-progress conversion the writer verifies
/// (SKILLS-0 §3.3), never by copying raw levels/tries or resetting progress. A formula's `None`
/// keeps its existing meaning, unreachable; it is not a vocation-admission decision.
///
/// `pruned_stance` is the owner's already-qualified decision: `None` leaves the stored stance
/// alone, `Some` names the stored key to prune in this same build receipt. No extra stance
/// receipt is created. The occurrence is preserved for the writer's existing replay contract.
#[allow(
    dead_code,
    reason = "D1220: A2 native NPC caller needs the cumulative conversion request; D1173 caller integration is pending."
)]
pub fn vocation_choice_request(
    occurrence: BuildOccurrence,
    before: DurableBuildState,
    selected_vocation: &str,
    formula: &dyn BuildFormula,
    pruned_stance: Option<String>,
) -> Result<BuildChangeRequest, CharacterProgressionError> {
    let after = convert_vocation(formula, &before, selected_vocation)?;
    Ok(BuildChangeRequest {
        occurrence,
        cause: BuildCause::VocationChoice,
        before,
        after,
        pruned_stance,
    })
}

/// Called only after the existing NPC owner applies rate, exact NPC-generation and range checks.
#[allow(
    clippy::too_many_arguments,
    reason = "native NPC owner context after its rate/generation/range admission"
)]
#[allow(
    dead_code,
    reason = "D1220: A2 native NPC caller must recheck current actor and NPC ownership; D1173 integration is pending."
)]
pub fn current_npc_owner(
    owner: &ProgressionOwner<'_, '_, '_, '_, impl ProgressionHost>,
    runtime: &ChannelRuntimeV1,
    actor: ExactActorRef,
    session: GameSessionId,
    choice: &ConfirmedNpcVocation,
    fence: &CurrentCharacterGameplayFence,
) -> bool {
    let binding = runtime.binding();
    if fence.game_session_id != session
        || fence.runtime_scope != binding.runtime_scope()
        || fence.scope_ownership_generation != binding.scope_generation()
    {
        return false;
    }
    oteryn_gameplay_npc::vocation_choice::current_npc_owner(
        runtime,
        actor,
        session,
        choice,
        &owner.states.chat,
    )
}

pub fn same_authority(
    a: &CurrentCharacterGameplayFence,
    b: &CurrentCharacterGameplayFence,
) -> bool {
    a.character_id == b.character_id
        && a.game_session_id == b.game_session_id
        && a.connection_generation == b.connection_generation
        && a.character_lease_generation == b.character_lease_generation
        && a.runtime_scope == b.runtime_scope
        && a.scope_ownership_generation == b.scope_ownership_generation
}

/// Shared by the actual NPC caller and its PostgreSQL qualification. Only real owners accepted.
/// Retained expected revision and intent are never rebuilt from a newer build on replay.
#[allow(
    clippy::too_many_arguments,
    reason = "existing real writer inputs plus retained intent and per-character slot"
)]
pub async fn commit_retained_npc_vocation(
    slot: &mut RevisionSlot,
    root: &DurabilityRoot,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    node: &NodeIncarnationProof,
    retained: &RetainedNpcVocation,
    formula: &dyn BuildFormula,
) -> Result<CommittedBuildChange, CharacterProgressionError> {
    if formula.digest() != retained.formula_digest {
        return Err(CharacterProgressionError::ProgressionContextMismatch);
    }
    let receipt = match slot
        .commit_build(
            root,
            authority,
            node,
            retained.fence,
            retained.request.clone(),
            formula,
            Some(retained.fence.expected_character_revision),
        )
        .await
    {
        Ok(
            BuildCommitOutcome::Committed(receipt) | BuildCommitOutcome::AlreadyCommitted(receipt),
        ) => receipt,
        Err(error @ CharacterProgressionError::Unavailable(_)) => match root
            .reconcile_character_build(authority, retained.request.occurrence)
            .await
        {
            Ok(Some(receipt)) => receipt,
            _ => return Err(error),
        },
        Err(error) => return Err(error),
    };
    if receipt.character_id != retained.fence.character_id
        || receipt.occurrence != retained.request.occurrence
        || receipt.cause != retained.request.cause
        || receipt.original_character_revision != retained.fence.expected_character_revision
        || receipt.before != retained.request.before
        || receipt.after != retained.request.after
        || receipt.pruned_stance != retained.request.pruned_stance
    {
        return Err(CharacterProgressionError::ConflictingOccurrence);
    }
    Ok(receipt)
}

/// The same words as every NPC request the database could not answer in time.
pub const CHOICE_BUSY: &str = "I cannot check your request right now. Please try again.";

/// A session read whose store found no current session says so with `Unavailable`; every other
/// error is a read that could not be made.
pub fn current_or_unavailable<T>(
    read: Result<T, DurabilityError>,
) -> Result<Option<T>, DurabilityError> {
    match read {
        Ok(current) => Ok(Some(current)),
        Err(DurabilityError::Unavailable) => Ok(None),
        Err(error) => Err(error),
    }
}

/// One Character read of the choice within the command's budget. `Ok(None)` is a refusal of the
/// store; an error is an unavailable database.
pub async fn choice_read<T, F, Fut>(
    budget: &AdmissionRetryBudget<'_>,
    stage: &'static str,
    mut read: F,
) -> Result<Option<T>, DurabilityError>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Result<T, CharacterProgressionError>>,
{
    budget
        .retry_durability(stage, || {
            let read = read();
            async move {
                match read.await {
                    Ok(value) => Ok(Some(value)),
                    Err(CharacterProgressionError::Unavailable(error)) => Err(error),
                    Err(_) => Ok(None),
                }
            }
        })
        .await
}

impl<H: ProgressionHost> ProgressionOwner<'_, '_, '_, '_, H> {
    /// The current fence of a talking session, in one try. `Ok(None)` is a session that is no
    /// longer current; an error is a read that proved nothing about the session.
    pub async fn npc_vocation_fence(
        &self,
        session: GameSessionId,
    ) -> Result<Option<CurrentCharacterGameplayFence>, DurabilityError> {
        let store = FreshAdmissionStore::from_root(self.root.clone());
        let Some((current, _)) = current_or_unavailable(store.current_session_at(session).await)?
        else {
            return Ok(None);
        };
        if current.session_state() != GameSessionState::Active {
            return Ok(None);
        }
        let Ok(character_id) = CharacterId::from_bytes(*current.commit().character_id().as_bytes())
        else {
            return Ok(None);
        };
        let root = match self
            .root
            .read_current_character(self.character, character_id)
            .await
        {
            Ok(root) => root,
            Err(CharacterAuthorityError::Unavailable(error)) => return Err(error),
            Err(_) => return Ok(None),
        };
        Ok(Some(CurrentCharacterGameplayFence {
            character_id,
            game_session_id: session,
            connection_generation: current.current_connection_generation(),
            character_lease_generation: current.current_character_lease().generation(),
            runtime_scope: current.current_runtime_scope(),
            scope_ownership_generation: current.current_scope_generation(),
            expected_character_revision: root.revision,
        }))
    }

    /// [`Self::npc_vocation_fence`], waiting for a busy holder within the command's budget.
    pub async fn npc_vocation_fence_within(
        &self,
        session: GameSessionId,
        budget: &AdmissionRetryBudget<'_>,
    ) -> Result<Option<CurrentCharacterGameplayFence>, DurabilityError> {
        budget
            .retry_durability("npc_vocation_fence", || self.npc_vocation_fence(session))
            .await
    }
}

impl<H: ProgressionHost> ProgressionOwner<'_, '_, '_, '_, H> {
    /// Runs only after native NPC admission and explicit confirmation. The CP caller hunk invokes
    /// this after dropping the runtime lock. No runtime/spell/NPC lock crosses the build write.
    #[allow(
        dead_code,
        reason = "D1220: A2 NPC dispatch is held under D1173; preserve the real native finish operation."
    )]
    pub async fn finish_npc_vocation_choice(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        intent: &NpcTalkIntent,
        fallback: NpcTalkOutcome,
    ) -> NpcTalkOutcome {
        use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition as D;
        let Some(choice) = self.states.npc_conversations.dawnport_choice(session) else {
            return fallback;
        };
        let reject = |line: &str| answer(choice.npc, D::Rejected, line);
        // A refusal before retention releases the confirmation: the conversation continues and
        // no later line commits this choice without a new `yes`.
        let cancel = |line: &str| {
            self.states
                .npc_conversations
                .cancel_dawnport_choice(session, choice.occurrence);
            reject(line)
        };
        // Nothing was written and nothing was refused: a database that could not answer in time
        // leaves the quoted vocation in place, so the next `yes` asks again. A retained request
        // stays for its own retry.
        let busy = |line: &str| {
            self.states
                .npc_conversations
                .ask_dawnport_choice_again(session, choice.occurrence);
            answer(choice.npc, D::RateLimited, line)
        };
        if choice.actor != actor || choice.npc != intent.npc_actor {
            return cancel("The confirmed NPC is no longer current.");
        }
        let Some(formula) = self
            .active_generation
            .and_then(|active| active.native_gameplay())
            .and_then(|native| native.training_formula())
        else {
            return cancel("Vocation conversion is temporarily unavailable.");
        };
        let budget = AdmissionRetryBudget::for_command(self.root);
        let initial_fence = match self.npc_vocation_fence_within(session, &budget).await {
            Ok(Some(fence)) => fence,
            Ok(None) => return cancel("Your session is no longer current."),
            Err(_) => return busy(CHOICE_BUSY),
        };
        let (retained, _slot) = if let Some(retained) = choice.retained.clone() {
            let mut slot = self
                .revision_sequencer
                .acquire(retained.fence.character_id)
                .await;
            if let Err(error) = commit_retained_npc_vocation(
                &mut slot,
                self.root,
                self.character,
                self.holder,
                &retained,
                formula,
            )
            .await
            {
                if matches!(error, CharacterProgressionError::CharacterRevisionMismatch) {
                    self.states
                        .npc_conversations
                        .rollback_dawnport_request(session, choice.occurrence);
                }
                return reject("The choice is still being checked. Please try again.");
            }
            (retained, slot)
        } else {
            match self
                .host
                .save_spell_training_checked_with_budget(actor, session, true, &budget)
                .await
            {
                Ok(TrainingSave::Saved | TrainingSave::NotApplicable) => {}
                // The training owner keeps its own occurrence; the choice was not touched.
                Ok(TrainingSave::Unknown) | Err(_) => {
                    return busy("Your training is still being saved. Please try again.");
                }
                Ok(TrainingSave::FencedOut) => return cancel("Your session is no longer current."),
            }
            let fence = match self.npc_vocation_fence_within(session, &budget).await {
                Ok(Some(fence)) => fence,
                Ok(None) => return cancel("Your session is no longer current."),
                Err(_) => return busy(CHOICE_BUSY),
            };
            if !same_authority(&initial_fence, &fence) {
                return cancel("Your session changed while training was saved.");
            }
            let mut slot = self.revision_sequencer.acquire(fence.character_id).await;
            let before = match choice_read(&budget, "npc_vocation_build", || {
                self.root
                    .read_character_build_state(self.character, fence.character_id)
            })
            .await
            {
                Ok(Some(before)) => before,
                Ok(None) => return cancel("Your build is temporarily unavailable."),
                Err(_) => return busy(CHOICE_BUSY),
            };
            match choice_read(&budget, "npc_vocation_stance", || {
                self.root
                    .read_character_stance(self.character, fence.character_id)
            })
            .await
            {
                Ok(Some(_)) => {}
                Ok(None) => return cancel("Your stance is temporarily unavailable."),
                Err(_) => return busy(CHOICE_BUSY),
            }
            let progress = match choice_read(&budget, "npc_vocation_progress", || {
                self.root
                    .read_character_progression(self.character, fence.character_id)
            })
            .await
            {
                Ok(Some(Some(progress))) => progress,
                Ok(_) => return cancel("Your progress is temporarily unavailable."),
                Err(_) => return busy(CHOICE_BUSY),
            };
            let current = match self.npc_vocation_fence_within(session, &budget).await {
                Ok(Some(current)) => current,
                Ok(None) => return cancel("Your session is no longer current."),
                Err(_) => return busy(CHOICE_BUSY),
            };
            if !same_authority(&fence, &current)
                || current.expected_character_revision != fence.expected_character_revision
                || progress.character_revision > current.expected_character_revision
                || progress.level < 8
                || before.vocation() != NO_VOCATION
            {
                return cancel(LINES.vocation_choice_level);
            }
            // Crystal ff7ede59 dawnport.lua:55 calls setVocation; player.cpp:125-134
            // leaves existing stance/conditions intact. Preserve the durable key as well.
            {
                let runtime = self.runtime.lock().await;
                let states = self.states.spell_states.lock().await;
                if !current_npc_owner(self, &runtime, actor, session, &choice, &current)
                    || states.has_pending_spell_commit(actor, session)
                {
                    return cancel("Your current action must finish first.");
                }
                if states.is_dead(actor)
                    || states.get(&runtime, actor, session).is_none_or(|state| {
                        state.character_facts().vocation != crate::spell::Vocation::None
                            || state.has_training_to_flush()
                    })
                {
                    return cancel("The existing live build must be settled by its owner first.");
                }
            }
            let Ok(request) =
                vocation_choice_request(choice.occurrence, before, choice.selected, formula, None)
            else {
                return cancel("This vocation cannot be converted with the current content.");
            };
            let retained = RetainedNpcVocation {
                fence: current,
                request,
                formula_digest: formula.digest(),
            };
            if !self.states.npc_conversations.retain_dawnport_choice(
                session,
                choice.occurrence,
                retained.clone(),
            ) {
                return reject("The confirmed choice is no longer current.");
            }
            if !self
                .save_first_vocation_vitals(actor, session, current, &retained.request.before)
                .await
            {
                self.states
                    .npc_conversations
                    .rollback_dawnport_request(session, choice.occurrence);
                return reject("Your vitals are still being saved. Please try again.");
            }
            let receipt = commit_retained_npc_vocation(
                &mut slot,
                self.root,
                self.character,
                self.holder,
                &retained,
                formula,
            )
            .await;
            if let Err(error) = receipt {
                if matches!(error, CharacterProgressionError::CharacterRevisionMismatch) {
                    self.states
                        .npc_conversations
                        .rollback_dawnport_request(session, choice.occurrence);
                }
                return reject("The choice is still being checked. Please try again.");
            }
            (retained, slot)
        };
        let Some((facts, character_revision, true)) = self
            .host
            .loaded_cast_facts(retained.fence.character_id)
            .await
        else {
            return reject("Your committed choice is waiting for current character facts.");
        };
        let Ok(build) = self
            .root
            .read_character_build_state(self.character, retained.fence.character_id)
            .await
        else {
            return reject("Your committed build is temporarily unavailable.");
        };
        let Ok(stance) = self
            .root
            .read_character_stance(self.character, retained.fence.character_id)
            .await
        else {
            return reject("Your committed stance is temporarily unavailable.");
        };
        // The request stays retained after its commit, so any later line repeats this readback.
        let current = match self.npc_vocation_fence_within(session, &budget).await {
            Ok(Some(current)) => current,
            Ok(None) => return reject("The choice committed; your session is no longer current."),
            Err(_) => return reject(LINES.vocation_choice_retry),
        };
        if !same_authority(&retained.fence, &current)
            || current.expected_character_revision != character_revision
            || build != retained.request.after
        {
            return reject("The choice committed; current character state must be reloaded.");
        }
        let runtime = self.runtime.lock().await;
        let mut states = self.states.spell_states.lock().await;
        if !current_npc_owner(self, &runtime, actor, session, &choice, &current) {
            return reject("The choice committed; current actor authority changed.");
        }
        if states.has_pending_spell_commit(actor, session) {
            return reject("Your current action must finish first.");
        }
        let Some(state) = states.get(&runtime, actor, session) else {
            return reject("Your live vitals must be restored by admission first.");
        };
        let Some(next) = state.after_first_vocation(
            &retained.request.before,
            &build,
            facts,
            formula,
            self.owner_now(),
        ) else {
            return reject("Your live build must be settled by its owner first.");
        };
        let Some(state) = states.get_mut(&runtime, actor, session) else {
            return reject("Your live vitals are temporarily unavailable.");
        };
        *state = next;
        if !states.load_owned_build(&runtime, actor, session, &build)
            || !states.load_owned_stance(&runtime, actor, session, &stance, self.spells)
            || states
                .get_mut(&runtime, actor, session)
                .is_none_or(|state| state.enable_owned_training(&build, formula).is_err())
        {
            return reject("The choice committed; your actor is waiting for its owned build.");
        }
        self.invalidate_first_vocation_position(session, actor, std::time::Instant::now());
        self.states
            .npc_conversations
            .complete_dawnport_choice(session, choice.occurrence);
        answer(
            choice.npc,
            D::Ok,
            &LINES.vocation_choice_success.render([&choice.selected]),
        )
    }
}
