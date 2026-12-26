//! The mail of the gameplay transport.
//!
//! The module tree mirrors `oteryn-gameplay-dispatch`, which registers the command and implements
//! `MailHost`. This crate depends on no other feature and never on `oteryn-gameplay-dispatch`.

pub mod gameplay_transport;

use oteryn_gameplay_durability::durability;
use oteryn_gameplay_entities as foundation;
use oteryn_gameplay_world::map;
