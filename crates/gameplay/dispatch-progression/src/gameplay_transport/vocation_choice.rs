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
use oteryn_gameplay_dispatch_core::gameplay_transport::vocation_choice::{
    ConfirmedNpcVocation, RetainedNpcVocation,
};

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
