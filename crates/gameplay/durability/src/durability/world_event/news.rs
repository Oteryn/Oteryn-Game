//! Read the same World occurrence as the Board, qualified for the speaking player.
use super::*;
use oteryn_gameplay_world_change::counter::CounterKind;
use oteryn_gameplay_world_change::escort::{EscortState, NOODLES_CHANGE};

pub enum Status {
    Available,
    Following,
    Stage {
        stage: u8,
        counts: [u64; 3],
        age: u64,
    },
}

impl DurabilityRoot {
    pub async fn npc_world_news(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        epoch: u64,
        change: &'static str,
    ) -> Result<Option<Status>, CharacterProgressionError> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| CharacterProgressionError::AuthorityRejected)?;
        let node = node.clone();
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    lock_admission_relations(&mut tx).await?;
                    let world = fence.runtime_scope.world_id();
                    if !bank_robbery::player_fenced(&mut tx, &node, &fence).await? {
                        return Ok(Err(CharacterProgressionError::AuthorityRejected));
                    }
                    let Some(day) = changes::load(&mut tx, world, epoch).await? else {
                        return Ok(Err(CharacterProgressionError::AuthorityRejected));
                    };
                    let status = if change == NOODLES_CHANGE && day.noodles_anchor.is_some() {
                        match changes::escort::state(&mut tx, world, epoch, change).await? {
                            EscortState::Available => Some(Status::Available),
                            EscortState::Following(player)
                                if player == *fence.character_id.as_bytes() =>
                            {
                                Some(Status::Following)
                            }
                            _ => None,
                        }
                    } else if let Some(kind) = CounterKind::from_key(change)
                        && day.counter_enabled(kind)
                    {
                        Some(Status::Stage {
                            stage: day.counter_stages[kind.index()],
                            counts: day.counter_progress[kind.index()],
                            age: day.counter_age[kind.index()],
                        })
                    } else {
                        None
                    };
                    commit_semantic_read(tx, deadline).await?;
                    Ok(Ok(status))
                })
            })
            .await?
    }
}
