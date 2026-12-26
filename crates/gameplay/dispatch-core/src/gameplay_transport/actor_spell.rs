//! Core part of `gameplay_transport::actor_spell`, moved unchanged from `oteryn-gameplay-dispatch`.

pub mod training_save;

pub use crate::monster_combat_lane::native_ticks::PlayerDeath;
pub use oteryn_protocol_oteryn::actor_spell::*;
pub(in crate::gameplay_transport) use training_save::TrainingSave;
