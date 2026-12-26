//! State, values and refusals shared by the gameplay features and the connection router.
//!
//! The module tree mirrors `oteryn-gameplay-dispatch`, which re-exports every item at its old
//! path. This crate depends on no feature and never on `oteryn-gameplay-dispatch`.

pub mod gameplay_transport;

use oteryn_gameplay_admission_evidence as admission_evidence;
use oteryn_gameplay_combat::combat;
use oteryn_gameplay_content::content;
use oteryn_gameplay_domain::domain;
use oteryn_gameplay_durability::durability;
use oteryn_gameplay_encounters::bosses::native_combat::monster_combat_lane;
use oteryn_gameplay_entities as foundation;
use oteryn_gameplay_monster_ai::ai_think;
use oteryn_gameplay_native_admission_source as native_admission_source;
use oteryn_gameplay_social::achievement_catalogue;
use oteryn_gameplay_social::premium;
use oteryn_gameplay_spell::spell;
use oteryn_gameplay_world::map;
use oteryn_gameplay_world::world_runtime;
