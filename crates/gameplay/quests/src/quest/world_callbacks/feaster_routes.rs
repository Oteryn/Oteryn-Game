//! Closed chosen-recipe profile, not a donor-equivalence claim.
//! content/quests/questpc7-world-callbacks.json:6127,6708 at 2caf66704f735bde02cb68370a5b5e00dd2d87a6,
//! entry/purification-entry; Feaster Wiki oldid421868, recipe s2/s6.
use super::Callback;

pub(super) fn admitted(callback: &Callback) -> bool {
    super::witness::FEASTER.get(&callback.key) == Some(callback)
}
