//! Two reviewed wiki-backed caches; no claim that their allocation is donor-exact.
use super::{Callback, Trigger};

pub(super) fn admitted(c: &Callback) -> bool {
    let Some(row) = super::witness::TREASURE.get(&c.key) else {
        return false;
    };
    let [storage] = row.storage.as_slice() else {
        return false;
    };
    c.quest == row.quest
        && c.trigger == Trigger::Use
        && c.selector.position == row.selector.position
        && c.selector.appearance == row.selector.appearance
        && c.selector.unique.is_none()
        && c.selector.action.is_none()
        && c.sources.iter().any(|s| s == "https://www.tibiawiki.com.br/index.php?title=Treasure_Hunt_Quest&oldid=431833#Recompensa")
        && c.completes == row.completes
        && match &row.effects.item_reward {
            Some(expected) => c.effects.item_reward.as_ref().is_some_and(|r|
                r.item == expected.item && r.count == expected.count && r.additional.is_empty() && r.contents.is_empty()),
            None => c.effects.is_empty() && c.item_reward.is_none(),
        }
        && c.storage.len() == 1
        && c.storage[0].track == storage.track
        && (c.storage[0].minimum, c.storage[0].maximum, c.storage[0].set) == (storage.minimum, storage.maximum, storage.set)
        && !c.storage[0].preserve && !c.storage[0].increment && !c.storage[0].at_least
}
