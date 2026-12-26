//! What a quest script knows about its player's items, the feigned death, items that a player
//! uses on nothing, and the scripts after a credit.
use super::scripts::{BossWaits, Guards, Turn, place_of};
use super::*;
use crate::durability::item_use::ItemUseInventory;
use crate::gameplay_transport::mount_taming::quest_objects::matches_source;
use oteryn_gameplay_quests::quest::quest_scripts::{self, Script};
use oteryn_protocol_oteryn::world_object::UseIntent;
use std::sync::Arc;
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::script_players::{carried_keys, held};

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn worn_now(&self, session: GameSessionId) -> Option<Arc<[String]>> {
        self.quests().worn_now(session)
    }

    pub(super) async fn with_carried(&self, turn: Turn, scripts: &[&'static Script]) -> Turn {
        self.quests().with_carried(turn, scripts).await
    }

    pub(super) fn disguise(
        &self,
        arg1: (&ChannelRuntimeV1, &mut ChannelSpellStates),
        arg2: (ExactActorRef, GameSessionId),
        look: Option<(u16, u32)>,
    ) {
        self.quests().disguise(arg1, arg2, look);
    }

    pub(super) fn run_missed_scripts(
        &self,
        arg1: Guards<'_, '_>,
        map: &BundleMap,
        arg3: (&Turn, &str),
    ) {
        self.quests().run_missed_scripts(arg1, map, arg3);
    }

    /// A carried or worn item that a player uses on nothing. Nothing when no script knows it.
    pub(in crate::gameplay_transport) async fn use_item_script(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: &UseIntent,
        source: Option<[u8; 16]>,
        inventory: &ItemUseInventory,
    ) -> Option<UseOutcome> {
        let rows = quest_scripts::of_uses();
        if rows.is_empty() {
            return None;
        }
        let index = self
            .active_generation
            .and_then(crate::content::ActiveGeneration::native_gameplay)
            .and_then(|native| native.item_index());
        let script = held(inventory)
            .filter(|item| {
                let definition = index.and_then(|index| {
                    index.definition_ref(
                        &item.definition.family,
                        &item.definition.production_key,
                        &item.definition.revision_ref,
                    )
                });
                matches_source(&intent.target, source, item.item_instance_id, definition)
            })
            .find_map(|item| {
                rows.iter()
                    .find(|(on, _)| on.items.contains(&item.definition.production_key))
            })
            .map(|(_, script)| *script)?;
        let map = self.bundle_map()?;
        let session = command.game_session_id;
        let command = CommandRef::new(session, CommandId::new(command.command_id).ok()?);
        let at = place_of(&*self.runtime.lock().await, actor)?;
        let mut turn = Turn::of_player(actor, command, at);
        turn.carried = script.asks_carried().then(|| carried_keys(inventory));
        let waits = self.boss_waits(&turn, &[script]).await;
        let (mut runtime, mut states) = self.lock_callback_guards().await;
        if states.is_dead(actor)
            || !states.spell_idle(&runtime, actor, session)
            || !self.admits(map, (&mut runtime, &mut states), &turn, script, &waits)
        {
            return Some(UseOutcome::rejected());
        }
        self.start_script((&mut runtime, &mut states), map, script, turn);
        Some(UseOutcome {
            disposition: UseDisposition::Committed,
            ..UseOutcome::rejected()
        })
    }

    /// The scripts that follow a write for this player, under the player's own command.
    pub(in crate::gameplay_transport) async fn run_own_scripts(
        &self,
        (actor, session): (ExactActorRef, GameSessionId),
        command: CommandRef,
        scripts: &[&'static Script],
    ) {
        let Some(map) = self.bundle_map().filter(|_| !scripts.is_empty()) else {
            return;
        };
        self.refresh_quest_session(session, false).await;
        let (mut runtime, mut states) = self.lock_callback_guards().await;
        let own = CommandRef::new(session, command.command_id());
        for script in scripts {
            let Some(at) = place_of(&runtime, actor) else {
                return;
            };
            let turn = Turn::of_player(actor, own, at);
            let waits = BossWaits::new();
            if self.admits(map, (&mut runtime, &mut states), &turn, script, &waits) {
                self.start_script((&mut runtime, &mut states), map, script, turn);
            }
        }
    }

    pub(super) fn report_missing_rows(&self) {
        self.quests().report_missing_rows();
    }
}
