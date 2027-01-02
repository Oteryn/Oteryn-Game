//! Quick Loot of one corpse and Loot All answered from memory (channel memory save design 8.3,
//! step 5).
//!
//! Everything that the settings ask for is taken from the Channel's copies of the corpses at
//! once, and the whole command is one entry of the list. The copies stay free for the others all
//! the time: whoever records second plans again from what is left.
//!
//! Left to the transaction, which asks for everything to be saved: the settings themselves, a
//! target by category or the Gold Pouch, a click on one item inside a corpse, a corpse of a
//! player or with a filled container, one that is still reserved for others, and whenever
//! something wanted does not fit or nothing is wanted. The last one may find a corpse that only
//! the stored rows still have.
use super::*;
use crate::durability::character_quick_loot::DurableQuickLootSettings;
use crate::durability::item_loop_move::QuickLootInput;
use crate::durability::item_loop_move::queued::quick_loot::QuickLootAsk;
use crate::durability::item_transfer::queued::CorpseCopy;
use crate::gameplay_transport::connection::AdmittedSession;
use crate::gameplay_transport::item_use::from_memory::QuickLooted;
use crate::gameplay_transport::item_view::SessionItemView;
use crate::gameplay_transport::quick_loot::resolve_targets;
use oteryn_protocol_oteryn::quick_loot as wire;

use oteryn_gameplay_dispatch_movement::gameplay_transport::loop_move::from_memory::quick_loot::{
    LootTurn, loot_request,
};

impl ComposedFreshAdmission<'_, '_, '_> {
    /// The result of a Click or a Loot All as the client gets it. `None` leaves the command to
    /// its transaction; nothing has happened then.
    pub(in crate::gameplay_transport) async fn quick_loot_from_memory(
        &self,
        admitted: AdmittedSession,
        command: UseCommand,
        input: &QuickLootInput<'_>,
        (command_type, payload): (u32, &[u8]),
        view: Option<&SessionItemView>,
    ) -> Option<Vec<u8>> {
        let request = loot_request(input)?;
        let actor = admitted.runtime_actor?;
        let session = command.game_session_id;
        let fence = command
            .item_fence
            .filter(|fence| fence.game_session_id == session)?;
        let reference = CommandRef::new(session, CommandId::new(command.command_id).ok()?);
        let (journal, saved) = self.journal_of(&fence)?;
        let request = if command_type == wire::COMMAND_TYPE_QUICK_LOOT_V2 {
            let runtime = self.runtime.lock().await;
            resolve_targets(view.map(SessionItemView::table), request, |identity| {
                runtime
                    .bound_corpse(identity)
                    .map(|corpse| corpse.item.item_instance_id)
            })
        } else {
            Some(request)
        };
        let deadline = Instant::now() + SAVED_WITHIN;
        for _ in 0..PLANS {
            {
                let (_runtime, states) = self.runtime_with_spell_states().await;
                match states
                    .item_uses
                    .quick_looted(actor, session, command.command_id)
                {
                    QuickLooted::New => {}
                    QuickLooted::Stored => return None,
                    QuickLooted::Answered(result) => return Some(result),
                }
            }
            // A repeated command is answered although its handles name nothing any more.
            let request = request?;
            if !journal.may_loot() {
                return None;
            }
            let opened = self.opened_corpses(actor, command_type, request).await?;
            let settings = self.plain_loot_settings(admitted, fence).await?;
            let held = self.corpse_copies(journal, fence, &opened.corpses).await?;
            let (carried, limit) = self.carried_up_to(journal, saved, fence).await?;
            // That read forgets the settings, and nobody else of this session runs now.
            self.states
                .owner_copies
                .keep_loot_settings(session, Arc::clone(&settings));
            let ask = QuickLootAsk {
                command: reference,
                command_type,
                payload: payload.to_vec(),
                action: request.action,
                selected: opened.selected,
                cell: opened.cell,
                loop_map_revision: self
                    .bundle_map()
                    .map(|map| crate::map::overlay::map_revision(map.overlay.base())),
                include_committed_corpse_count: admitted
                    .continuity
                    .selected_capabilities
                    .contains(wire::CAPABILITY_QUICK_LOOT_CORPSE_COUNT_V1),
            };
            match self
                .quick_loot_turn(
                    actor,
                    fence,
                    ask,
                    journal,
                    (&carried, limit, &settings),
                    held,
                )
                .await
            {
                LootTurn::Answered(result) => return Some(result),
                LootTurn::NotFromMemory => return None,
                LootTurn::Again => {}
                LootTurn::Frozen => {
                    tokio::time::timeout_at(deadline, journal.thawed(&[saved]))
                        .await
                        .ok()?;
                }
            }
        }
        // Nothing was recorded, so the transaction may still answer.
        None
    }

    async fn quick_loot_turn(
        &self,
        actor: ExactActorRef,
        fence: CurrentCharacterItemFence,
        ask: QuickLootAsk,
        journal: &ChannelJournal,
        arg5: (&Arc<ItemUseInventory>, u64, &DurableQuickLootSettings),
        held: Vec<Arc<CorpseCopy>>,
    ) -> LootTurn {
        self.movement()
            .quick_loot_turn(actor, fence, ask, journal, arg5, held)
            .await
    }
}
