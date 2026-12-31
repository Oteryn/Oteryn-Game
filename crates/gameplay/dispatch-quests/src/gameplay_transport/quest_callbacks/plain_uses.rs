//! Scripts that a plain USE starts without a callback row, and tiles that throw a player about.
//! Both live in Channel memory; what a player keeps comes from a row that the script credits.

use crate::foundation::ExactActorRef;
use crate::foundation::{CommandId, CommandRef, GameSessionId, MovementPositionSnapshot};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use crate::gameplay_transport::quest_callbacks::script_actors::roll;
use crate::gameplay_transport::quest_callbacks::scripts::place_of;
use crate::gameplay_transport::quest_callbacks::step_command;
use crate::map::boot::BundleMap;
use crate::map::overlay::TilePos;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{UseCommand, UseOutcome};
use oteryn_gameplay_dispatch_core::gameplay_transport::paced_movement::special_movement::tile_entries;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::local;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::scripts::Turn;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::{native, tile};
use oteryn_gameplay_quests::quest::use_starts;
use oteryn_gameplay_quests::quest::world_callbacks::{Callback, Position};
use oteryn_gameplay_quests::quest::{quest_scripts, staggers};
use oteryn_protocol_oteryn::world_object::UseDisposition;

/// The number that decides about the fall, and the one that decides about the gasp.
pub const FALL_DIE: u8 = 0;

pub const GASP_DIE: u8 = 1;

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    /// `None` when no row names the object, which leaves the USE to the other mechanics.
    pub async fn start_unowned_use(
        &self,
        actor: ExactActorRef,
        command: &UseCommand,
        map: &BundleMap,
        (at, key): (Position, u64),
    ) -> Option<UseOutcome> {
        let shown = tile_entries(map, local(at))?
            .entries
            .into_iter()
            .find(|(entry, _)| *entry == key)?
            .1
            .appearance_id;
        let starts = use_starts::of_object(shown)?;
        Some(self.start_use(actor, command, at, starts).await)
    }

    /// The stored values of the player fit none of the rows of this object.
    pub async fn start_missed_use(
        &self,
        actor: ExactActorRef,
        command: &UseCommand,
        at: Position,
        rows: &[&Callback],
    ) -> UseOutcome {
        match use_starts::of_missed(rows.iter().map(|row| row.key.as_str())) {
            Some(starts) => self.start_use(actor, command, at, starts).await,
            None => super::refusal::unstarted_use(command.command_id),
        }
    }
}

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    pub async fn start_use(
        &self,
        actor: ExactActorRef,
        command: &UseCommand,
        at: Position,
        starts: &'static str,
    ) -> UseOutcome {
        let session = command.game_session_id;
        let Ok(id) = CommandId::new(command.command_id) else {
            return super::refusal::unstarted_use(command.command_id);
        };
        let ready = {
            let (runtime, states) = self.lock_callback_guards().await;
            place_of(&runtime, actor).is_some_and(|player| {
                player.floor == at.floor
                    && player.x.abs_diff(at.x) <= 1
                    && player.y.abs_diff(at.y) <= 1
            }) && !states.is_dead(actor)
                && states.spell_idle(&runtime, actor, session)
        };
        let turn = Turn::of_player(actor, CommandRef::new(session, id), at);
        if !ready
            || quest_scripts::of_callback(starts).is_empty()
            || !self.scripts_admit(starts, &turn).await
        {
            return super::refusal::unstarted_use(command.command_id);
        }
        self.settle_scripts(starts, &turn, UseDisposition::Committed)
            .await;
        UseOutcome {
            disposition: UseDisposition::Committed,
            ..UseOutcome::rejected()
        }
    }

    /// Answers where the player stands then. A landing that is closed leaves him on the tile.
    pub async fn step_staggers(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        origin: MovementPositionSnapshot,
        entered: MovementPositionSnapshot,
    ) -> MovementPositionSnapshot {
        let (Some(from), Some(at)) = (native(origin.position()), native(entered.position())) else {
            return entered;
        };
        let place = |at: TilePos| Position {
            x: at.x,
            y: at.y,
            floor: at.floor,
        };
        let (from, at) = (place(from), place(at));
        let Some(row) = staggers::at(at).filter(|_| from != at) else {
            return entered;
        };
        let (Some(map), Some(command)) = (
            self.bundle_map(),
            step_command(actor, session, entered.revision(), self.reset_epoch),
        ) else {
            return entered;
        };
        let turn = Turn::of_player(actor, command, at);
        let (mut runtime, mut states) = self.lock_callback_guards().await;
        if states.is_dead(actor) || runtime.read_actor_position(actor) != Ok(entered) {
            return runtime.read_actor_position(actor).unwrap_or(entered);
        }
        let Some(outcome) =
            roll(&runtime, &turn, (FALL_DIE, row.of)).and_then(|draw| row.outcome(draw))
        else {
            return entered;
        };
        if let Some(gasp) = &outcome.gasp
            && roll(&runtime, &turn, (GASP_DIE, gasp.one_in)) == Some(gasp.one_in)
        {
            map.facts.emit_movement_effect(tile(from), gasp.effect);
            self.states.chat.push_quest_feedback(session, &gasp.message);
        }
        if let Some(landing) = outcome.landing(at, from) {
            self.move_player((&mut runtime, &mut states), map, (actor, session), landing);
        }
        runtime.read_actor_position(actor).unwrap_or(entered)
    }
}
