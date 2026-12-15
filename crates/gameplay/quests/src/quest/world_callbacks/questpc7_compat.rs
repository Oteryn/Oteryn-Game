//! Preserve the lane's existing reward wire field alongside main's structured effects.
use super::Callback;
impl Callback {
    pub fn has_item_reward(&self) -> bool {
        self.item_reward().is_some() || self.effects.reward_draw.is_some()
    }

    pub fn item_reward(&self) -> &Option<super::super::reward_callbacks::ItemReward> {
        if self.item_reward.is_some() {
            &self.item_reward
        } else {
            &self.effects.item_reward
        }
    }
}
impl From<super::effects::CallbackEffects> for super::effects::CallbackEffectSet {
    fn from(shared: super::effects::CallbackEffects) -> Self {
        Self::from_shared(shared)
    }
}
