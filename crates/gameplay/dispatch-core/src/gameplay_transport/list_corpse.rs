//! Core part of `gameplay_transport::list_corpse`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::foundation::ChannelRuntimeV1;

/// Take corpses whose time is over out of view and out of reach. The caller holds the item lane,
/// so no use of one of them is under way. Answers whether one of them was still shown.
pub fn hide_due_corpses(runtime: &mut ChannelRuntimeV1, due: &[[u8; 16]]) -> bool {
    let shown = due
        .iter()
        .any(|item| runtime.visible_corpse_item(*item).is_some());
    for item in due {
        let _ = runtime.set_corpse_item_ground_position(*item, None);
    }
    shown
}
