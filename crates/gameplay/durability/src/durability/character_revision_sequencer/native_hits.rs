//! Native hit settlement joins the existing per-character revision queue.
use super::super::quest_state::native_hits::NativeQuestHit;
use super::*;

impl RevisionSlot {
    pub async fn commit_native_quest_hit(
        &mut self,
        root: &DurabilityRoot,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
        hit: &NativeQuestHit,
        catalogue: Arc<QuestStateCatalogue>,
    ) -> Result<QuestTransitionOutcome, CharacterProgressionError> {
        self.sequenced(
            root_revision(root, authority),
            fence,
            Expect::Cursor(OnMismatch::RetryOnce),
            |fence| {
                root.commit_character_native_quest_hit(
                    authority,
                    node,
                    fence,
                    hit.clone(),
                    Arc::clone(&catalogue),
                )
            },
        )
        .await
    }
    #[allow(
        clippy::too_many_arguments,
        reason = "native hit evidence and actor admission share one revision cursor"
    )]
    pub async fn commit_native_quest_hit_with_admission<
        G: super::super::quest_state::grizzly::GrizzlyPremiumGate,
    >(
        &mut self,
        root: &DurabilityRoot,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
        hit: &NativeQuestHit,
        catalogue: Arc<QuestStateCatalogue>,
        gate: &G,
    ) -> Result<QuestTransitionOutcome, CharacterProgressionError> {
        self.sequenced(
            root_revision(root, authority),
            fence,
            Expect::Cursor(OnMismatch::RetryOnce),
            |fence| {
                root.commit_character_native_quest_hit_with_admission(
                    authority,
                    node,
                    fence,
                    hit.clone(),
                    Arc::clone(&catalogue),
                    gate,
                )
            },
        )
        .await
    }
}
