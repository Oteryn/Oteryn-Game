//! Monster profile callbacks and room state for gameplay dispatch.

use oteryn_gameplay_combat::{ability, combat, creature_auto_attack};
use oteryn_gameplay_content::content;
use oteryn_gameplay_durability::durability;
use oteryn_gameplay_encounters::bosses::threshold_heals::source_threshold_heal;
use oteryn_gameplay_entities as foundation;
use oteryn_gameplay_monster_ai::{ai_think, monster_summon};
use oteryn_gameplay_spell::spell;
use oteryn_gameplay_world::{map, movement};

pub mod bloodjaw_targeting;
pub mod conditions;
pub mod gaz;
pub mod ghulosh;
pub mod outburst_entry;
pub mod outburst_events;
pub mod outburst_state;
pub mod presentation;
pub mod profile;
pub mod rotten_waves;
pub mod source_heals;
pub mod spawns;
pub mod spell_source;
pub mod teleports;
pub mod tenebris;
pub mod thresholds;
pub mod vortex;

#[derive(Debug)]
pub struct Memo {
    pub proposal: creature_auto_attack::ProfileAbilityProposal,
    pub sequence: u64,
}
