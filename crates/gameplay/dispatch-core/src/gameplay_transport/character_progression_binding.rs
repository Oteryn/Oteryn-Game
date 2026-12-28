//! Core part of `gameplay_transport::character_progression_binding`, moved unchanged from `oteryn-gameplay-dispatch`.

#[cfg(any(test, feature = "test-support"))]
pub mod seam;

use crate::domain::CharacterRevision;
use crate::domain::progression::FiniteProgressionPolicy;
use crate::durability::DurabilityError;
use crate::durability::DurabilityRoot;
use crate::durability::character_authority::ReconciledCharacterAuthority;
use crate::durability::character_progression::CharacterProgressionError;
use crate::durability::character_progression::CharacterProgressionState;
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::durability::character_progression::ProgressionInitializationOutcome;
use crate::durability::character_progression::ProgressionInitializationRequest;
use crate::durability::runtime_scope_assignment::NodeIncarnationProof;
use std::future::Future;
use std::time::Duration;

/// Why an admitted session holds no progression binding (§1.5). Each is decided once, at
/// admission; the session's deaths then respawn non-durably and its kills award no XP.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProgressionUnbound {
    /// No row, and the Character has no valid progression initialization point.
    Uninitialized,
    /// The row's stored revisions are not the binding's.
    ContextMismatch,
    /// The row's `character_revision` is not the root revision of the session's fence.
    StaleRevision,
    /// The bounded rounds ended without a decision; the session is not input-eligible.
    InitializationUnavailable,
}

impl ProgressionUnbound {
    /// The `progression_unbound reason=` value of the admission log.
    pub const fn reason(self) -> &'static str {
        match self {
            Self::Uninitialized => "progression_uninitialized",
            Self::ContextMismatch => "progression_context_mismatch",
            Self::StaleRevision => "progression_stale_revision",
            Self::InitializationUnavailable => "progression_initialization_unavailable",
        }
    }
}

/// The outcome of the step: the policy the session's binding is built from, or why it has none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProgressionBinding<const N: usize> {
    Bound(Box<FiniteProgressionPolicy<String, N>>),
    Unbound(ProgressionUnbound),
}

/// The durable owners the step reads and writes through.
pub struct ProgressionDurable<'a, 'f, 's> {
    pub root: &'a DurabilityRoot,
    pub character: &'a ReconciledCharacterAuthority<'f, 's>,
    pub holder: &'a NodeIncarnationProof,
}

/// The bounded rounds of the step, like the first entry's (`RECONCILE_ATTEMPTS`,
/// `RECONCILE_BACKOFF`).
#[derive(Debug, Clone, Copy)]
pub struct ProgressionRounds {
    pub attempts: u32,
    pub backoff: Duration,
}

pub enum Round<const N: usize> {
    Decided(ProgressionBinding<N>),
    Retry,
}

/// §1.5: bind the admitted session's progression.
///
/// `policy_for` forms the World's pinned policy with the Character root's profile, ruleset and
/// content revisions (`None`: the content forms no policy for them). `fence` reads the session's
/// current gameplay fence: `Ok(None)` when the session is proven terminal, `Err` when a read
/// failed. The request is formed once, from the profile, ruleset and content revisions stored on
/// the fenced Character's own root (never the newest global interpretation, which may have
/// advanced since the Character was created), and every round sends it unchanged, so a round
/// whose initialization committed with its acknowledgement lost is reconciled by the next
/// round's `AlreadyInitialized`. A root whose interpretation is no longer the newest global one
/// is decided `ContextMismatch` in the round that reads it: the gameplay fence of every durable
/// progression write refuses it (§0.2), so a binding would leave each death of the session
/// retrying a write that can never commit.
pub async fn bind_character_progression<const N: usize, P, F, Fut>(
    durable: ProgressionDurable<'_, '_, '_>,
    policy_for: P,
    mut fence: F,
    rounds: ProgressionRounds,
) -> ProgressionBinding<N>
where
    P: Fn(&str, &str, &str) -> Option<FiniteProgressionPolicy<String, N>>,
    F: FnMut() -> Fut,
    Fut: Future<Output = Result<Option<CurrentCharacterGameplayFence>, ()>>,
{
    let mut request: Option<ProgressionInitializationRequest<N>> = None;
    for round in 1..=rounds.attempts.max(1) {
        if round > 1 {
            tokio::time::sleep(rounds.backoff).await;
        }
        if durable.root.await_ready().await.is_err() {
            continue;
        }
        let current_fence = match fence().await {
            Ok(Some(current_fence)) => current_fence,
            Ok(None) => {
                return ProgressionBinding::Unbound(ProgressionUnbound::InitializationUnavailable);
            }
            Err(()) => continue,
        };
        if durable.root.await_ready().await.is_err() {
            continue;
        }
        let Ok(interpretation) = durable
            .root
            .read_character_root_interpretation(durable.character, current_fence.character_id)
            .await
        else {
            continue;
        };
        let Some(interpretation) = interpretation else {
            return ProgressionBinding::Unbound(ProgressionUnbound::ContextMismatch);
        };
        if request.is_none() {
            let [profile, ruleset, content, _] = interpretation.revisions();
            let Some(policy) = policy_for(profile, ruleset, content) else {
                return ProgressionBinding::Unbound(ProgressionUnbound::ContextMismatch);
            };
            request = Some(ProgressionInitializationRequest {
                context: policy.context.clone(),
                policy_revision: policy.policy_revision.clone(),
                reward_revision: policy.reward_revision.clone(),
                policy,
            });
        }
        let Some(current) = request.as_ref() else {
            continue;
        };
        match bind_round(&durable, current, current_fence).await {
            Round::Decided(binding) => return binding,
            Round::Retry => {}
        }
    }
    ProgressionBinding::Unbound(ProgressionUnbound::InitializationUnavailable)
}

/// One round: `fence` was read in this round, before the row. For a missing row, the
/// initializer proves eligibility under the root lock.
async fn bind_round<const N: usize>(
    durable: &ProgressionDurable<'_, '_, '_>,
    request: &ProgressionInitializationRequest<N>,
    fence: CurrentCharacterGameplayFence,
) -> Round<N> {
    use ProgressionUnbound::{ContextMismatch, StaleRevision};
    if durable.root.await_ready().await.is_err() {
        return Round::Retry;
    }
    let row = match durable
        .root
        .read_character_progression_for_binding(durable.character, fence)
        .await
    {
        Ok(row) => row,
        Err(error) => return decide_error(&error),
    };
    let bound = || Round::Decided(ProgressionBinding::Bound(Box::new(request.policy.clone())));
    match row {
        Some(state) if !stored_matches(&state, request) => {
            Round::Decided(ProgressionBinding::Unbound(ContextMismatch))
        }
        Some(state) if state.character_revision != fence.expected_character_revision => {
            Round::Decided(ProgressionBinding::Unbound(StaleRevision))
        }
        Some(_) => bound(),
        None => match initialize(durable, fence, request.clone()).await {
            Ok(
                ProgressionInitializationOutcome::Initialized(_)
                | ProgressionInitializationOutcome::AlreadyInitialized(_),
            ) => bound(),
            Err(error) => decide_error(&error),
        },
    }
}

/// The eight stored revisions are the request's (`stored_context_matches`).
fn stored_matches<const N: usize>(
    state: &CharacterProgressionState,
    request: &ProgressionInitializationRequest<N>,
) -> bool {
    state.context == request.context
        && state.policy_revision == request.policy_revision
        && state.reward_revision == request.reward_revision
}

/// A context mismatch and an invalid stored state are decided at once; an unavailable holder,
/// a stale fence or a root that moved under the round is retried; anything else can never bind.
fn decide_error<const N: usize>(error: &CharacterProgressionError) -> Round<N> {
    use ProgressionUnbound::{ContextMismatch, InitializationUnavailable, Uninitialized};
    match error {
        CharacterProgressionError::ProgressionContextMismatch => {
            Round::Decided(ProgressionBinding::Unbound(ContextMismatch))
        }
        CharacterProgressionError::MissingProgressionState
        | CharacterProgressionError::Unavailable(DurabilityError::InvalidStoredState) => {
            Round::Decided(ProgressionBinding::Unbound(Uninitialized))
        }
        CharacterProgressionError::Unavailable(_)
        | CharacterProgressionError::AuthorityRejected
        | CharacterProgressionError::CharacterRevisionMismatch => Round::Retry,
        _ => Round::Decided(ProgressionBinding::Unbound(InitializationUnavailable)),
    }
}

async fn initialize<const N: usize>(
    durable: &ProgressionDurable<'_, '_, '_>,
    fence: CurrentCharacterGameplayFence,
    request: ProgressionInitializationRequest<N>,
) -> Result<ProgressionInitializationOutcome, CharacterProgressionError> {
    durable.root.await_ready().await?;
    #[cfg(any(test, feature = "test-support"))]
    let fault = seam::enter();
    #[cfg(any(test, feature = "test-support"))]
    if fault == Some(seam::InitializerFault::FailBeforeCommit) {
        return Err(CharacterProgressionError::Unavailable(
            DurabilityError::Unavailable,
        ));
    }
    let outcome = durable
        .root
        .initialize_character_progression(durable.character, durable.holder, fence, request)
        .await;
    #[cfg(any(test, feature = "test-support"))]
    if fault == Some(seam::InitializerFault::LoseAcknowledgement) {
        drop(outcome);
        return Err(CharacterProgressionError::Unavailable(
            DurabilityError::CommitOutcomeUnknown,
        ));
    }
    outcome
}

/// Match the session, connection, lease and scope of the prepared work at the facts revision.
pub fn level_up_binding_matches(
    binding: CurrentCharacterGameplayFence,
    facts_revision: CharacterRevision,
    current: CurrentCharacterGameplayFence,
) -> bool {
    binding.item_fence() == current.item_fence()
        && facts_revision == current.expected_character_revision
}
