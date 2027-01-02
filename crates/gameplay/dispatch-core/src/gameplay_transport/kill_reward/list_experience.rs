//! Core part of `gameplay_transport::kill_reward::list_experience`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::super::party_kill_settlement::SharedLootRecipients;
use super::PendingKillSettlement;
use crate::domain::CharacterId;
#[cfg(any(test, feature = "test-support"))]
use std::sync::Arc;

/// Where the experience of a death goes. Chosen once.
#[derive(Debug)]
pub enum ExperienceRoute {
    /// A transaction of the settle writes it, as without the list. It may have done so already.
    Commit,
    /// It is in the list.
    Listed(ListedExperience),
}

/// What the rest of the settle needs to know of experience that is in the list.
#[derive(Debug, Clone, Default)]
pub struct ListedExperience {
    pub leveled: Vec<CharacterId>,
    pub shared_loot: Option<SharedLootRecipients>,
    /// The Bestiary kill is in the same entry.
    pub bestiary: bool,
}

impl PendingKillSettlement {
    /// The Bestiary kill of this death is in the list, so the settle writes none.
    pub fn lists_bestiary(&self) -> bool {
        matches!(
            self.experience_route.get(),
            Some(ExperienceRoute::Listed(listed)) if listed.bestiary
        )
    }
}

#[cfg(any(test, feature = "test-support"))]
impl PendingKillSettlement {
    /// The same death as a process meets it that has settled nothing of it.
    pub fn unsettled(&self) -> Self {
        Self {
            prepared_experience: Arc::default(),
            experience_route: Arc::default(),
            prepared_loot: Arc::default(),
            recorded_corpse: Arc::default(),
            task_board_recipients: Arc::default(),
            talisman: Arc::default(),
            ..self.clone()
        }
    }
}
