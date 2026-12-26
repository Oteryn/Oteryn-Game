//! State, values and refusals shared by the gameplay features and the connection router.
//!
//! The module tree mirrors `oteryn-gameplay-dispatch`, which re-exports every item at its old
//! path. This crate depends on no feature and never on `oteryn-gameplay-dispatch`.

pub mod gameplay_transport;

use oteryn_gameplay_durability::durability;
use oteryn_gameplay_world::map;
