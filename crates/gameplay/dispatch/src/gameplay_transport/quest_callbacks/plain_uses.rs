//! Scripts that a plain USE starts without a callback row, and tiles that throw a player about.
//! Both live in Channel memory; what a player keeps comes from a row that the script credits.
use super::script_actors::roll;
use super::scripts::{Turn, place_of};
use super::*;
use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::plain_uses::{
    FALL_DIE, GASP_DIE,
};
use oteryn_gameplay_quests::quest::staggers;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn start_unowned_use(
        &self,
        actor: ExactActorRef,
        command: &UseCommand,
        map: &BundleMap,
        arg4: (Position, u64),
    ) -> Option<UseOutcome> {
        self.quests()
            .start_unowned_use(actor, command, map, arg4)
            .await
    }

    pub(super) async fn start_missed_use(
        &self,
        actor: ExactActorRef,
        command: &UseCommand,
        at: Position,
        rows: &[&Callback],
    ) -> UseOutcome {
        self.quests()
            .start_missed_use(actor, command, at, rows)
            .await
    }

    pub(in crate::gameplay_transport) async fn start_use(
        &self,
        actor: ExactActorRef,
        command: &UseCommand,
        at: Position,
        starts: &'static str,
    ) -> UseOutcome {
        let session = command.game_session_id;
        let Ok(id) = CommandId::new(command.command_id) else {
            return UseOutcome::rejected();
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
            return UseOutcome::rejected();
        }
        self.settle_scripts(starts, &turn, UseDisposition::Committed)
            .await;
        UseOutcome {
            disposition: UseDisposition::Committed,
            ..UseOutcome::rejected()
        }
    }

    /// Answers where the player stands then. A landing that is closed leaves him on the tile.
    pub(super) async fn step_staggers(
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
