//! Combat rules and projections used by the gameplay attack dispatcher.

pub mod charm;
pub mod cyclopedia;
pub mod equipped_offence;
pub mod melee_damage;
pub mod momentum;
pub mod perfect_shot;
pub mod ranged;
pub mod skill_training;
mod swing;

pub use swing::*;

use oteryn_gameplay_combat::ability;
use oteryn_gameplay_combat::combat_attack;
use oteryn_gameplay_content::content;
use oteryn_gameplay_durability::durability;
use oteryn_gameplay_entities as foundation;
use oteryn_gameplay_spell::spell;
use oteryn_gameplay_world::{map, movement};
