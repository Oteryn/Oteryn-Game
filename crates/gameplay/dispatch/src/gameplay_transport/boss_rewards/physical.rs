use super::*;
use crate::durability::item_transfer::CurrentCharacterItemFence;
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::boss_rewards::physical::reward_chest;

oteryn_gameplay_domain::content_profile!(include_str!("../../../../../../content/items/boss-reward-chest.json"),
    reward_chest_key: Key,
);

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
