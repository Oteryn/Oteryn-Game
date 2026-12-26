//! Core part of `gameplay_transport::actor_spell`, moved unchanged from `oteryn-gameplay-dispatch`.

#[cfg(any(test, feature = "test-support"))]
#[allow(clippy::expect_used)]
pub mod test_runtime;
pub mod training_save;

pub use crate::monster_combat_lane::native_ticks::PlayerDeath;
pub use oteryn_protocol_oteryn::actor_spell::*;
pub(in crate::gameplay_transport) use training_save::TrainingSave;
