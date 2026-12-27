//! Core part of `gameplay_transport::cosmetic_item_use`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::spell_premium_coordinator::RegisteredSpellAccessOwner;
use crate::durability::consume_transform_cosmetics::ItemCosmeticPremium;

impl ItemCosmeticPremium for RegisteredSpellAccessOwner {
    fn current(&self, account: [u8; 16]) -> bool {
        self.account_id() == Some(account) && self.premium_gate().premium_current()
    }
}
