//! Ghulosh's Crystal phase callbacks, bound to the boss born in one activity Instance.

use crate::content::QualifiedNativeEntryRoom;
use crate::content::bosses::activity_template::library;
use crate::foundation::{ChannelRuntimeV1, RuntimeScopeRefV1};
use oteryn_gameplay_dispatch_core::gameplay_transport::monster_profile_cycle::native_callbacks::ghulosh::{position, spawn};

#[allow(clippy::result_unit_err)]
pub fn spawn_initial(
    runtime: &mut ChannelRuntimeV1,
    room: &QualifiedNativeEntryRoom,
) -> Result<(), ()> {
    if !matches!(
        runtime.binding().runtime_scope(),
        RuntimeScopeRefV1::Instance { .. }
    ) {
        return Err(());
    }
    for (key, at) in library::INITIAL_CREATURES {
        spawn(runtime, room, key, position(at))?;
    }
    Ok(())
}
