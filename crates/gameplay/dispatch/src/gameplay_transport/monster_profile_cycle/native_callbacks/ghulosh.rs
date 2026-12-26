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

impl crate::gameplay_transport::channel_states::ChannelSessionStates {
    pub(in crate::gameplay_transport) fn register_ghulosh(
        &mut self,
        template: &str,
        runtime: &ChannelRuntimeV1,
        room: &QualifiedNativeEntryRoom,
        active: &crate::content::ActiveGeneration,
    ) -> Result<(), crate::gameplay_transport::activity_runtime::ActivityRuntimeRegistrationError>
    {
        self.spell_states
            .get_mut()
            .native_callbacks
            .register_ghulosh(template, runtime, room, active)
            .map_err(|_| {
                crate::gameplay_transport::activity_runtime::ActivityRuntimeRegistrationError::ContentUnavailable
            })
    }
}
