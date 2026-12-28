//! Composes the real kill drain with one atomic multi-Character XP transaction.
use super::chat_intent::host::{ComposedFreshAdmission, PendingKillSettlement};
use crate::durability::character_progression::CharacterProgressionError;
use crate::durability::spell_owner_commit::SpellLanePermit;

pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::party_kill_settlement::SharedLootRecipients;
pub(super) use oteryn_gameplay_dispatch_social::gameplay_transport::party_kill_settlement::SettledPartyXp;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn freeze_task_board_recipients(
        &self,
        permit: &SpellLanePermit,
        entry: &PendingKillSettlement,
    ) -> Result<(), CharacterProgressionError> {
        self.social()
            .freeze_task_board_recipients(permit, entry)
            .await
    }

    pub(super) async fn settle_party_experience(
        &self,
        permit: &SpellLanePermit,
        entry: &PendingKillSettlement,
    ) -> Result<SettledPartyXp, CharacterProgressionError> {
        self.social().settle_party_experience(permit, entry).await
    }

    pub(super) async fn settle_source_soul_war_experience(
        &self,
        permit: &SpellLanePermit,
        entry: &PendingKillSettlement,
        source: &super::chat_intent::host::SoulWarAction,
    ) -> Result<SettledPartyXp, CharacterProgressionError> {
        self.social()
            .settle_source_soul_war_experience(permit, entry, source)
            .await
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn settle_boss_without_experience(
        &self,
        permit: &SpellLanePermit,
        entry: &PendingKillSettlement,
        skips_corpse: bool,
    ) -> Result<(), CharacterProgressionError> {
        self.social()
            .settle_boss_without_experience(permit, entry, skips_corpse)
            .await
    }
}
