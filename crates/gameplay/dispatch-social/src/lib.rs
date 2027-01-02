//! The social features of the gameplay transport: guilds, the Team Finder and shared experience.
//!
//! The module tree mirrors `oteryn-gameplay-dispatch`, which registers the commands and implements
//! `SocialHost`. This crate depends on no other feature and never on `oteryn-gameplay-dispatch`.
#![allow(
    clippy::result_unit_err,
    reason = "moved from the Dispatch crate, where these items were private to it"
)]

pub mod gameplay_transport;

use oteryn_gameplay_combat::combat;
use oteryn_gameplay_content::content;
use oteryn_gameplay_domain::domain;
use oteryn_gameplay_durability::durability;
use oteryn_gameplay_entities as foundation;
use oteryn_gameplay_node_files::secure_file;
use oteryn_gameplay_social::chat;
use oteryn_gameplay_social::premium;
use oteryn_gameplay_spell::spell;
use oteryn_gameplay_world::map;
