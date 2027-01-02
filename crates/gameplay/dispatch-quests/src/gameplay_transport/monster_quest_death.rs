//! Transport adapters for the source-qualified Herald encounter owner.

use crate::crystal_death_composition::{
    CrystalDeathCompositionError, CrystalDeathOwner, QualifiedCrystalDeaths,
};
use crate::crystal_herald_quest::HeraldQuestError;
use crate::durability::quest_state::QuestTransitionOutcome;
use crate::foundation::{ExactActorRef, GameSessionId, RuntimeWorkStamp, ScopeRuntimeFence};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use oteryn_gameplay_encounters::bosses::herald_of_fire::death_dispatch::{
    CrystalDeathQuestOutcome, HeraldDeathContext,
};

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    pub async fn consume_herald_committed_death(
        &self,
        qualified: &QualifiedCrystalDeaths,
        source_fence: &ScopeRuntimeFence,
        stamp: RuntimeWorkStamp,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Result<Option<QuestTransitionOutcome>, HeraldQuestError> {
        HeraldDeathContext {
            root: self.root,
            character: self.character,
            holder: self.holder,
            runtime: &self.runtime,
            revision_sequencer: &self.revision_sequencer,
        }
        .consume_herald_committed_death(
            qualified,
            source_fence,
            stamp,
            actor,
            self.current_quest_fence(session),
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn project_and_consume_crystal_death(
        &self,
        owner: &mut CrystalDeathOwner,
        current: &ScopeRuntimeFence,
        stamp: RuntimeWorkStamp,
        actor: ExactActorRef,
        listeners: &[(ExactActorRef, GameSessionId)],
        server_rum_draw: Option<i64>,
        current_recipient_session: GameSessionId,
    ) -> Result<CrystalDeathQuestOutcome, CrystalDeathCompositionError> {
        HeraldDeathContext {
            root: self.root,
            character: self.character,
            holder: self.holder,
            runtime: &self.runtime,
            revision_sequencer: &self.revision_sequencer,
        }
        .project_and_consume_crystal_death(
            owner,
            current,
            stamp,
            actor,
            listeners,
            server_rum_draw,
            self.current_quest_fence(current_recipient_session),
        )
        .await
    }
}
