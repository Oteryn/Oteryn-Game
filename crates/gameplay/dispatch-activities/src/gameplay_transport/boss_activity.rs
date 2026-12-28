//! Boss lever commands compose authored content, native participants and the
//! shared scope handoff. A client key never supplies an actor, position or grant.

pub mod source_extra;

use crate::gameplay_transport::native_activity::NativeActivityError;

pub fn log_native_activity_error(command_id: u64, error: NativeActivityError) {
    let (stage, cause) = error.diagnostic();
    oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(&format!(
        "event=boss_activity_unavailable stage=native_handoff_{stage} phase=native_handoff_{stage} cause={cause} error={cause} command_id={command_id}"
    ));
}
