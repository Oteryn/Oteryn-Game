//! Core part of `gameplay_transport::quest_callbacks::script_actors`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::scripts::Turn;
use super::*;
use crate::gameplay_transport::owner_copy::OwnerCopies;
use crate::map::facts::MonsterStep;
use oteryn_gameplay_quests::quest::quest_scripts::{self, Script};
use sha2::{Digest, Sha256};
use std::sync::Arc;

const MAX_TRIGGERS: usize = 1_024;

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

pub fn on_map(at: MovementLocalPosition) -> Option<Position> {
    let at = native(at)?;
    Some(Position {
        x: at.x,
        y: at.y,
        floor: at.floor,
    })
}

/// A number for this event of this creature. The identity already names the run of the Channel.
pub fn creature_event(actor: ExactActorRef, kind: &[u8], number: u64) -> Option<CommandId> {
    let digest = Sha256::new()
        .chain_update(b"oteryn:quest-script-creature:v1")
        .chain_update(actor.placement_identity())
        .chain_update(kind)
        .chain_update(number.to_be_bytes())
        .finalize();
    let mut id = [0; 8];
    id.copy_from_slice(&digest[..8]);
    CommandId::new(u64::from_be_bytes(id).max(1)).ok()
}

pub fn wait_for_owner(states: &ChannelSpellStates, trigger: Trigger) {
    let Ok(mut waiting) = states.script_triggers.lock() else {
        return;
    };
    if waiting.len() >= MAX_TRIGGERS {
        super::super::operator_event("event=quest_script_refused reason=triggers_full");
        return;
    }
    waiting.push(trigger);
    states.owner_wake.notify_one();
}

pub fn note_creature_step(
    states: &ChannelSpellStates,
    runtime: &ChannelRuntimeV1,
    step: MonsterStep,
) {
    if !quest_scripts::has_creature_triggers() {
        return;
    }
    let (Some(from), Some(at)) = (on_map(step.from), on_map(step.to)) else {
        return;
    };
    let scripts = quest_scripts::at_creature_step(at);
    if scripts.is_empty() {
        return;
    }
    let (Ok(creature), Ok(position)) = (
        runtime.current_live_creature_identity(step.actor),
        runtime.read_movement_actor_position(step.actor),
    ) else {
        return;
    };
    let Some(id) = creature_event(step.actor, b"step", position.revision()) else {
        return;
    };
    for (on, script) in scripts {
        if on.creatures.is_empty() || on.creatures.iter().any(|key| key.as_bytes() == creature) {
            let turn = Turn {
                from: Some(from),
                ..Turn::of_creature(step.actor, id, at)
            };
            wait_for_owner(states, Trigger { script, turn });
        }
    }
}
