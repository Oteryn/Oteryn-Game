//! What the client sees of the materials and the gold: the main backpack and its open bags. The
//! server also takes them out of closed ones, so a shortage here never blocks a button.
use super::*;
use crate::play::PlayLink;

const COINS: [(&str, u64); 3] = [
    ("oteryn:item.tibia.i3031", 1),
    ("oteryn:item.tibia.i3035", 100),
    ("oteryn:item.tibia.i3043", 10_000),
];
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Carried(pub Vec<ItemEntry>);
impl Carried {
    /// Nothing before the inventory has come.
    pub fn read(link: &PlayLink) -> Option<Self> {
        let items = link.carried_shortcut_items();
        (!items.is_empty()).then_some(Self(items))
    }
    pub fn count(&self, key: &str) -> u64 {
        let Some(definition) = PlayLink::key_definition(key) else {
            return 0;
        };
        self.0
            .iter()
            .filter(|item| item.item_definition_ref.get() == definition)
            .map(|item| u64::from(item.count.get()))
            .sum()
    }
    pub fn gold(&self) -> u64 {
        COINS
            .iter()
            .map(|(key, worth)| self.count(key).saturating_mul(*worth))
            .sum()
    }
}
