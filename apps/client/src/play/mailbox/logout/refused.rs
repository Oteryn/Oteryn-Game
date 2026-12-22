//! What a refused logout must hand back: the server refused after every command queued or in
//! flight outside the exchange registry was dropped, so none of these requests gets a reply.
use super::{ExchangeRegistry, Retirement};
use crate::play::mailbox::Mailbox;
use oteryn_client_runtime::house::house_sale;

impl Mailbox {
    /// Lets each dropped request be made again. Registered exchanges keep their own state, and
    /// a dropped purchase order keeps its operation, because it may have committed.
    pub(super) fn release_refused_requests(&mut self) {
        self.release_refused_analyser();
        self.boss_difficulty.pending = false;
        self.cast_control.pending = false;
        self.cast_chat.pending = false;
        self.chat_party_room.pending = false;
        self.premium_game.pending = false;
        self.familiar_appearance.request_dropped();
        self.player_typing.request_dropped();
        self.battle.metadata.request_dropped();
        self.quest.tracker.command_dropped();
        self.market.coins.pending = None;
        self.store.coin_history.pending = false;
        self.store_inbox_request_opening = None;
        self.task_board.weekly_checked &= self.task_board.weekly.is_some();
        self.retire_death_scope();

        let inspection = &mut self.discovery.inspection;
        inspection.permission_pending = None;
        if let Some(id) = inspection.equipment_pending.take() {
            inspection.equipment_details.remove(&id);
        }

        let properties = &mut self.properties;
        properties.house_furniture_rotation.pending = false;
        properties.house_furniture_rotation.pending_payload.clear();
        properties.charm_progression.capture_pending = false;
        properties.charm_progression.discard_capture = false;
        properties.cyclopedia_map.raid_warnings.pending = false;
        properties.cyclopedia_map.raid_warnings.refresh_at = None;
    }

    /// Replaces the "reading" texts only of the reads that were really open.
    fn release_refused_analyser(&mut self) {
        let panel = &mut self.analyser;
        if std::mem::take(&mut panel.party_pending) {
            panel.party_feedback = Some(tr!("Refresh to load the current party.\n"));
        }
        if !std::mem::take(&mut panel.catalogue_pending).is_empty() {
            panel.feedback = Some(tr!(
                "Item identities unavailable; unresolved values remain excluded"
            ));
        }
        let supplies = std::mem::take(&mut panel.supply_quote_pending);
        if !std::mem::take(&mut panel.npc_prices_pending).is_empty() && !supplies {
            panel.feedback = Some(tr!("NPC prices unavailable. Previous quotes retained"));
        }
    }

    /// The house list ends with its exchange; a refused logout does not end its capability.
    pub(super) fn retire_refused_exchanges(&mut self) {
        let house_list = self.properties.house.ownership.model.available();
        ExchangeRegistry::retire(self, Retirement::Refusal);
        let list = &mut self.properties.house.ownership.model;
        if house_list && !list.available() {
            let feedback = std::mem::take(&mut list.feedback);
            list.admitted(&[house_sale::CAPABILITY]);
            list.feedback = feedback;
        }
    }
}
