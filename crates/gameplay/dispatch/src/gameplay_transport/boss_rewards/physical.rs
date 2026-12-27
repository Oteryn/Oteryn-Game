use super::*;
use crate::durability::item_transfer::CurrentCharacterItemFence;

#[cfg(test)]
pub(super) async fn current_session(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    fence: CurrentCharacterItemFence,
) -> bool {
    oteryn_gameplay_dispatch_quests::gameplay_transport::boss_rewards::physical::current_session(
        &owner.quests(),
        fence,
    )
    .await
}
