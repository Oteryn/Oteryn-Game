//! I19 use-with adapter. The craft receipt, resource save and live successor share one window.

use crate::foundation::ChannelRuntimeV1;
use oteryn_gameplay_dispatch_core::gameplay_transport::item_craft::enchanting::PendingEnchanting;

pub fn finish(
    pending: &PendingEnchanting,
    runtime: &ChannelRuntimeV1,
    states: &mut oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates,
    committed: bool,
) -> bool {
    if committed
        && states.get(runtime, pending.actor, pending.session) != Some(&pending.after)
        && (states.get(runtime, pending.actor, pending.session) != Some(&pending.before)
            || !states.commit(
                runtime,
                pending.actor,
                pending.session,
                pending.after.clone(),
            ))
    {
        return false;
    }
    states
        .enchanting_pending
        .retain(|pair| *pair != (pending.actor, pending.session));
    true
}
