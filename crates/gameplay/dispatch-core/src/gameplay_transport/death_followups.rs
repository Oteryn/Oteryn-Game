//! Core part of `gameplay_transport::death_followups`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::content::ProjectV2Voice;
use crate::foundation::ExactActorRef;
use crate::foundation::MovementLocalPosition;

/// What the players around the place of a death still have to see and hear.
#[derive(Debug)]
pub struct DeathFollowup {
    pub dead: ExactActorRef,
    pub name: String,
    pub at: MovementLocalPosition,
    pub line: ProjectV2Voice,
    pub born: Vec<ExactActorRef>,
}
