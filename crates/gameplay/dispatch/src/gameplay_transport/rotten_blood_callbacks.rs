//! The durable half of the pinned Rotten callbacks: the portal Items, the footprints and the
//! taints of the current players. The callbacks are in `oteryn-gameplay-dispatch-monsters`.
use super::actor_spell::ChannelSpellStates;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId};
use oteryn_gameplay_encounters::bosses::rotten_blood::RoomPosition;
use std::sync::Arc;
mod advanced;
pub(super) use advanced::step::{committed, step_in};

use oteryn_gameplay_dispatch_core::gameplay_transport::rotten_blood_callbacks::{at, context, pos};
use oteryn_gameplay_dispatch_monsters::gameplay_transport::rotten_blood_callbacks::near;
pub(super) use oteryn_gameplay_dispatch_monsters::gameplay_transport::rotten_blood_callbacks::{
    drive, drive_due_before,
};
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::rotten_blood_callbacks::refresh_taints;
