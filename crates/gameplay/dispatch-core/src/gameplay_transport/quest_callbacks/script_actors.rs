//! Core part of `gameplay_transport::quest_callbacks::script_actors`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::scripts::Turn;
use super::*;
use crate::gameplay_transport::owner_copy::OwnerCopies;
use oteryn_gameplay_quests::quest::quest_scripts::Script;
use std::sync::Arc;

/// A script that a creature started. It runs in the next owner cycle.
#[derive(Clone, Debug)]
pub struct Trigger {
    pub script: &'static Script,
    pub turn: Turn,
}

/// A player who hurt the creature that died, or belongs to the party of the first of them.
#[derive(Clone, Debug)]
pub struct Killer {
    pub actor: ExactActorRef,
    pub session: GameSessionId,
    pub hurt: bool,
    pub top: bool,
    pub party: bool,
    /// What the player wore when the creature died, when it was known.
    pub worn: Option<Arc<[String]>>,
}

/// The equipment copies of the Channel, for a death that the monster owner settles. Nothing
/// before the first owner cycle.
#[derive(Default)]
pub struct WornCopies(pub Option<Arc<OwnerCopies>>);

impl std::fmt::Debug for WornCopies {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("WornCopies")
            .field(&self.0.is_some())
            .finish()
    }
}
