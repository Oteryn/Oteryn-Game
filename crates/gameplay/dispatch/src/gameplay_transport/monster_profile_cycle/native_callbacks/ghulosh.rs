//! Ghulosh's Crystal phase callbacks, bound to the boss born in one activity Instance.
use super::*;
use crate::content::bosses::activity_template::library;
use crate::foundation::RuntimeScopeRefV1;

use oteryn_gameplay_dispatch_core::gameplay_transport::monster_profile_cycle::native_callbacks::ghulosh::{position, spawn};

pub(in crate::gameplay_transport) fn spawn_initial(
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
