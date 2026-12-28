//! Core part of `gameplay_transport::source_death::heart`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;
use crate::durability::character_progression::ExperienceRewardOccurrence;
use crate::map::overlay::TilePos;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Player {
    pub recipient: super::super::quest_kills::Recipient,
    pub occurrence: ExperienceRewardOccurrence,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Vortex {
    pub tile: TilePos,
    pub placement: u64,
    pub revision: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeartAction {
    pub vortex: Option<Vortex>,
    pub players: Vec<Player>,
    pub actors: Vec<ExactActorRef>,
}

impl HeartAction {
    pub fn actors(&self) -> &[ExactActorRef] {
        &self.actors
    }
}
