//! The existing native death queue credits the personal Kollos objective only.
use super::{ComposedFreshAdmission, kill_reward::PendingKillSettlement};
use crate::durability::character_progression::{
    CharacterProgressionError, CurrentCharacterGameplayFence,
};

pub(super) async fn settle(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    entry: &PendingKillSettlement,
    fence: CurrentCharacterGameplayFence,
) -> Result<(), CharacterProgressionError> {
    oteryn_gameplay_dispatch_combat::gameplay_transport::hive_shared_kills::settle(
        &admission.combat(),
        entry,
        fence,
    )
    .await
}
