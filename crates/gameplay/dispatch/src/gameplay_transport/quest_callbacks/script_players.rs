//! What a quest script knows about its player's items, the feigned death, items that a player
//! uses on nothing, and the scripts after a credit.
use super::scripts::{Guards, Turn};
use super::*;
use crate::durability::item_use::ItemUseInventory;
use oteryn_gameplay_quests::quest::quest_scripts::Script;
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

    pub(in crate::gameplay_transport) async fn use_item_script(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: &UseIntent,
        source: Option<[u8; 16]>,
        inventory: &ItemUseInventory,
    ) -> Option<UseOutcome> {
        self.quests()
            .use_item_script(actor, command, intent, source, inventory)
            .await
    }

    pub(in crate::gameplay_transport) async fn run_own_scripts(
        &self,
        arg1: (ExactActorRef, GameSessionId),
        command: CommandRef,
        scripts: &[&'static Script],
    ) {
        self.quests().run_own_scripts(arg1, command, scripts).await;
    }

    pub(super) fn report_missing_rows(&self) {
        self.quests().report_missing_rows();
    }
}
