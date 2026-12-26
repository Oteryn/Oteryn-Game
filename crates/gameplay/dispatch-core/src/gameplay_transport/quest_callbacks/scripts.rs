//! Core part of `gameplay_transport::quest_callbacks::scripts`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::script_actors::Killer;
use super::*;
use std::collections::BTreeSet;
use std::sync::Arc;

/// Who started a script, and where.
#[derive(Clone, Debug)]
pub struct Turn {
    pub actor: ExactActorRef,
    /// Nobody when a creature or the clock started it.
    pub session: Option<GameSessionId>,
    pub id: CommandId,
    pub at: Position,
    /// The tile that a creature came from.
    pub from: Option<Position>,
    /// The players who hurt the creature that died, when the script asks for them.
    pub killers: Arc<[Killer]>,
    /// The creature that the item was used on, or that started the script.
    pub target: Option<ExactActorRef>,
    /// The items that the player had when the script started, when it asks for them.
    pub carried: Option<Arc<BTreeSet<String>>>,
}

impl Turn {
    pub fn of_player(actor: ExactActorRef, command: CommandRef, at: Position) -> Self {
        Self {
            actor,
            session: Some(command.game_session_id()),
            id: command.command_id(),
            at,
            from: None,
            killers: Arc::default(),
            target: None,
            carried: None,
        }
    }

    /// Started by this creature, which is at `at`.
    pub fn of_creature(actor: ExactActorRef, id: CommandId, at: Position) -> Self {
        Self {
            actor,
            session: None,
            id,
            at,
            from: None,
            killers: Arc::default(),
            target: Some(actor),
            carried: None,
        }
    }

    pub fn command(&self) -> Option<CommandRef> {
        self.session
            .map(|session| CommandRef::new(session, self.id))
    }

    /// The command that a credit of this player is bound to: the one of the trigger, or the
    /// player's own when no player started the script.
    pub fn command_for(&self, session: GameSessionId) -> CommandRef {
        CommandRef::new(self.session.unwrap_or(session), self.id)
    }
}
