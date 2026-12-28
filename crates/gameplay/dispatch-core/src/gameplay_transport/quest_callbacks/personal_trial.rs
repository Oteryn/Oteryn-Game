//! Core part of `gameplay_transport::quest_callbacks::personal_trial`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;

pub fn cleanup(runtime: &mut ChannelRuntimeV1, spawned: &mut Vec<ExactActorRef>) {
    for actor in spawned.drain(..) {
        let _ = runtime.remove_encounter_actor(actor);
    }
}
