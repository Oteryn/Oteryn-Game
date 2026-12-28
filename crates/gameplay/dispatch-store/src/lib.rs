//! The Store of the gameplay transport.
//!
//! The module tree mirrors `oteryn-gameplay-dispatch`, which registers the commands and implements
//! `StoreHost`. This crate depends on no other feature and never on `oteryn-gameplay-dispatch`.
#![allow(
    clippy::result_unit_err,
    reason = "moved from the Dispatch crate, where these items were private to it"
)]

pub mod gameplay_transport;

use oteryn_gameplay_content::content;
use oteryn_gameplay_domain::domain;
use oteryn_gameplay_durability::durability;
use oteryn_gameplay_entities as foundation;
use oteryn_gameplay_native_admission_source as native_admission_source;
use oteryn_gameplay_spell::spell;
