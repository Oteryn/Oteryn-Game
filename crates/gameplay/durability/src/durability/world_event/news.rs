//! Read the same World occurrence as the Board, qualified for the speaking player.
use super::*;
use crate::durability::character_progression::observe_item_only_fence;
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
        // Nothing here is spent or decided, so no writer of the World waits for a question.
        self.run_look(recovery, move |tx| {
            Box::pin(async move {
                let world = fence.runtime_scope.world_id();
                if fence.runtime_scope.channel_id().is_none()
                    || observe_item_only_fence(tx, &fence, &node).await?.is_err()
                    || !bank_robbery::controlled(tx, &fence).await?
                {
                    return Ok(Err(CharacterProgressionError::AuthorityRejected));
                }
                let Some(day) = changes::observe(tx, world, epoch).await? else {
                    return Ok(Err(CharacterProgressionError::AuthorityRejected));
                };
                if change == NOODLES_CHANGE && day.noodles_anchor.is_some() {
                    let state = changes::escort::state(tx, world, epoch, change).await?;
                    return Ok(Ok(match state {
                        EscortState::Available => Some(Status::Available),
                        EscortState::Following(player)
                            if player == *fence.character_id.as_bytes() =>
                        {
                            Some(Status::Following)
                        }
                        _ => None,
                    }));
                }
                Ok(Ok(CounterKind::from_key(change)
                    .filter(|kind| day.counter_enabled(*kind))
                    .map(|kind| Status::Stage {
                        stage: day.counter_stages[kind.index()],
                        counts: day.counter_progress[kind.index()],
                        age: day.counter_age[kind.index()],
                    })))
            })
        })
        .await?
    }
}
