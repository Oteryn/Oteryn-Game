//! Crystal's fixed Soul War chest delivers the retained reward through the existing MINT owner.

use crate::durability::reward_claim_mint::{RewardClaimMintError, RewardClaimRefusal};
use crate::foundation::GameSessionId;
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use crate::map::overlay::TilePos;
use oteryn_protocol_oteryn::world_object::UseDisposition;

pub fn is_source_chest(position: TilePos) -> bool {
    // Crystal201189f action-reward_soul_war.lua:4-28 registers this position.
    // BundleMap TilePos is native negative depth; carrier z is converted once for reach.
    position
        == (TilePos {
            x: REWARD_CHEST.position.0,
            y: REWARD_CHEST.position.1,
            floor: REWARD_CHEST.position.2,
        })
}

pub fn disposition(error: &RewardClaimMintError) -> UseDisposition {
    match error {
        RewardClaimMintError::Refused(
            RewardClaimRefusal::MainBackpackFull
            | RewardClaimRefusal::CarryingCapacity
            | RewardClaimRefusal::NoMainBackpack,
        ) => UseDisposition::NoRoom,
        _ => UseDisposition::Rejected,
    }
}

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    /// Receipt reconciliation only. A disconnected character cannot authorize a new MINT.
    pub async fn reconcile_soul_war_reward_receipts(&self, session: GameSessionId) -> bool {
        let pending = match self.states.quest_callbacks.soul_rewards.lock() {
            Ok(records) => records.get(&session).cloned(),
            Err(_) => return false,
        };
        let Some(pending) = pending else {
            return true;
        };
        let mut slot = self.revision_sequencer.acquire(pending.character).await;
        slot.observe_endgame_progression();
        let result = match self
            .root
            .reconcile_soul_war_reward(self.character, pending.character, &pending.request)
            .await
        {
            Ok(Some(_)) => UseDisposition::Committed,
            Ok(None) => UseDisposition::Rejected,
            Err(_) => return false,
        };
        if self
            .states
            .command_ingress
            .complete_quest_callback(pending.request.command, result)
            .is_none()
        {
            return false;
        }
        if result == UseDisposition::Committed {
            self.states.loop_ground.invalidate();
        }
        match self.states.quest_callbacks.soul_rewards.lock() {
            Ok(mut records) => {
                records.remove(&session);
                true
            }
            Err(_) => false,
        }
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RewardChest {
    pub position: (u16, u16, i8),
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static REWARD_CHEST: std::sync::LazyLock<RewardChest> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/quests/soul-war-chest.json"
    ))
    .expect("invalid soul-war-chest content")
});

#[test]
pub fn loads_reward_chest() {
    assert!(REWARD_CHEST.position.2 <= 0);
}
