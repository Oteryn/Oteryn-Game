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

use crate::durability::character_quick_loot::DurableQuickLootSettings;
use crate::durability::item_loop_move::QuickLootInput;
use crate::durability::item_loop_move::queued::MoveIds;
use crate::durability::item_loop_move::queued::quick_loot::{
    QuickLootAsk, QuickLootFacts, plan_quick_loot,
};
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::item_transfer::queued::CorpseCopy;
use crate::durability::item_use::ItemUseInventory;
use crate::foundation::ExactActorRef;
use crate::gameplay_transport::host::{MovementHost, MovementOwner};
use crate::gameplay_transport::loop_move::from_memory::CarriedItems;
use oteryn_gameplay_dispatch_core::gameplay_transport::channel_journal::{
    ChannelJournal, NotRecorded,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::loop_move::from_memory::quick_loot::corpses_in_reach;
use oteryn_protocol_oteryn::quick_loot as wire;
use oteryn_protocol_oteryn::quick_loot::{QuickLootAction, QuickLootRequest};
use std::sync::Arc;

pub enum LootTurn {
    Answered(Vec<u8>),
    NotFromMemory,
    /// The carried items or a corpse moved. Plan again.
    Again,
    /// A commit-first action has the Character.
    Frozen,
}

/// The Click or Loot All in `input`. A click on an item inside an open corpse is none: it comes
/// as a managed command 114.
pub fn loot_request(input: &QuickLootInput<'_>) -> Option<QuickLootRequest> {
    let request = match input {
        QuickLootInput::Legacy(request) | QuickLootInput::LegacyWire(request, _) => *request,
        QuickLootInput::Managed {
            command_type: wire::COMMAND_TYPE_QUICK_LOOT_V2,
            request: Some(request),
            ..
        } => *request,
        QuickLootInput::Managed { .. } => return None,
    };
    matches!(
        request.action,
        QuickLootAction::Click | QuickLootAction::LootAll
    )
    .then_some(request)
}

impl<H: MovementHost> MovementOwner<'_, '_, '_, '_, H> {
    /// Check, plan and record one command without a wait between the check and the record.
    pub async fn quick_loot_turn(
        &self,
        actor: ExactActorRef,
        fence: CurrentCharacterItemFence,
        ask: QuickLootAsk,
        journal: &ChannelJournal,
        (carried, limit, settings): (&Arc<ItemUseInventory>, u64, &DurableQuickLootSettings),
        held: Vec<Arc<CorpseCopy>>,
    ) -> LootTurn {
        let session = fence.game_session_id;
        let Some(content) = self
            .active_generation
            .and_then(crate::content::ActiveGeneration::shared_native_gameplay)
        else {
            return LootTurn::NotFromMemory;
        };
        let (runtime, mut states) = self.runtime_with_spell_states().await;
        let states = &mut *states;
        let near = corpses_in_reach(&runtime, actor).unwrap_or_default();
        if !self.may_take_from_corpses(&runtime, states, actor, fence)
            || held.iter().any(|corpse| !near.contains(&corpse.corpse))
        {
            return LootTurn::NotFromMemory;
        }
        let content = Arc::new(CarriedItems(content));
        let ids = || {
            Some(MoveIds {
                transaction: crate::operator_files::uuid_v7().ok()?,
                event: crate::operator_files::uuid_v7().ok()?,
                fresh: crate::operator_files::uuid_v7().ok()?,
            })
        };
        let corpses: Vec<_> = held
            .iter()
            .map(|corpse| (Arc::clone(corpse), journal.corpse_is_free(corpse.corpse)))
            .collect();
        let command = ask.command.command_id().get();
        let planned = ids().and_then(|ids| {
            plan_quick_loot(
                carried,
                QuickLootFacts {
                    character: fence.character_id,
                    settings,
                    limit,
                    corpses: &corpses,
                },
                ask,
                &*content,
                |definition: &TypedDefinitionRef| content.is_plain_container(definition),
                ids,
            )
        });
        let Some(planned) = planned else {
            return LootTurn::NotFromMemory;
        };
        if self.host.carries_a_collection(&planned.after)
            || !states.item_uses.admit_move(
                &runtime,
                (actor, session),
                planned.touches(),
                self.host.owner_ms(),
            )
        {
            return LootTurn::NotFromMemory;
        }
        let result = planned.result.clone();
        let (item, after, left) = planned.into_queued(&fence, content, self.spell_lane.clone());
        let corpses = held.into_iter().zip(left).collect();
        match journal.record_quick_loot(item, (carried, after), corpses) {
            Ok(()) => {
                states.item_uses.keep_quick_loot(
                    &runtime,
                    (actor, session),
                    command,
                    Some(result.clone()),
                );
                LootTurn::Answered(result)
            }
            Err(NotRecorded::Differs) => LootTurn::Again,
            Err(NotRecorded::Frozen) => LootTurn::Frozen,
            Err(
                NotRecorded::Off
                | NotRecorded::Brake
                | NotRecorded::Held
                | NotRecorded::Full
                | NotRecorded::Ended
                | NotRecorded::Closed,
            ) => LootTurn::NotFromMemory,
        }
    }
}
