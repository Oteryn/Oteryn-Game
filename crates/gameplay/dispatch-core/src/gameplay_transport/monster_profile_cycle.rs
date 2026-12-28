//! Core part of `gameplay_transport::monster_profile_cycle`, moved unchanged from `oteryn-gameplay-dispatch`.

pub mod memory_turn;
pub mod native_callbacks;
pub mod physical_spell;
pub mod retained;
pub mod rotten_area;
pub mod rotten_waves;
pub mod source_heals;
pub mod source_items;
pub mod turn_catalogue;

use super::actor_spell::ChannelSpellStates;
use super::attack::ChannelAttackStates;
use crate::content::QualifiedNativeEntryRoom;
use crate::content::native_gameplay::NativeGameplayState;
use crate::foundation::ChannelRuntimeV1;
use crate::movement::monster_map::CurrentMonsterMap;
use oteryn_simulation_determinism::GameplayDecisionRoot;
use std::sync::Arc;
