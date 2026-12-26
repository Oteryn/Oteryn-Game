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
use crate::durability::item_loop_move::queued::quick_loot::{
    QuickLootAsk, QuickLootFacts, plan_quick_loot,
};
use crate::durability::item_transfer::queued::CorpseCopy;
use crate::gameplay_transport::channel_journal::Corpses;
use crate::gameplay_transport::connection::AdmittedSession;
use crate::gameplay_transport::item_use::from_memory::QuickLooted;
use crate::gameplay_transport::item_view::SessionItemView;
use crate::gameplay_transport::item_view::corpse_open::within_reach;
use crate::gameplay_transport::quick_loot::resolve_targets;
use crate::gameplay_transport::world_spatial::ActorPosition;
use oteryn_gameplay_items::quick_loot::{MAX_NEARBY_CORPSES, Recipient};
use oteryn_protocol_oteryn::quick_loot::{self as wire, QuickLootAction, QuickLootRequest};

/// What the command opens, and where the player stands.
struct Opened {
    selected: Option<[u8; 16]>,
    /// In the order of their ids.
    corpses: Vec<[u8; 16]>,
    cell: [u8; 10],
}

enum LootTurn {
    Answered(Vec<u8>),
    NotFromMemory,
    /// The carried items or a corpse moved. Plan again.
    Again,
    /// A commit-first action has the Character.
    Frozen,
}

/// The Click or Loot All in `input`. A click on an item inside an open corpse is none: it comes
/// as a managed command 114.
fn loot_request(input: &QuickLootInput<'_>) -> Option<QuickLootRequest> {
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

    /// From here on the transaction of `command` answers it, also when it is sent again.
    pub(in crate::gameplay_transport) async fn quick_loot_is_stored(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
    ) {
        let (runtime, mut states) = self.runtime_with_spell_states().await;
        states.item_uses.keep_quick_loot(
            &runtime,
            (actor, command.game_session_id),
            command.command_id,
            None,
        );
    }

    /// The corpses that the command opens. A named corpse that memory does not show in reach, and
    /// no corpse at all, is left to the stored rows.
    async fn opened_corpses(
        &self,
        actor: ExactActorRef,
        command_type: u32,
        request: QuickLootRequest,
    ) -> Option<Opened> {
        let runtime = self.runtime.lock().await;
        let own = runtime.read_actor_position(actor).ok()?.position();
        let mut near = corpses_in_reach(&runtime, actor)?;
        if let Some(journal) = self.states.journal.get() {
            near.retain(|corpse| !journal.is_left_behind(*corpse));
        }
        let selected = match request.corpse {
            Some(identity) if command_type != wire::COMMAND_TYPE_QUICK_LOOT_V2 => {
                Some(runtime.bound_corpse(identity)?.item.item_instance_id)
            }
            named => named,
        };
        let mut corpses = match selected {
            Some(corpse) => {
                if !near.contains(&corpse) {
                    return None;
                }
                vec![corpse]
            }
            None if request.action == QuickLootAction::Click => return None,
            None => near,
        };
        corpses.sort_unstable();
        corpses.truncate(MAX_NEARBY_CORPSES);
        let cell = [
            own.x.to_be_bytes().as_slice(),
            own.y.to_be_bytes().as_slice(),
            own.floor.to_be_bytes().as_slice(),
        ]
        .concat()
        .try_into()
        .ok()?;
        (!corpses.is_empty()).then_some(Opened {
            selected,
            corpses,
            cell,
        })
    }

    /// Before the stored corpses beside `actor` are looted: one that lies in memory alone is saved,
    /// and loot from them too. `false` when it is not in time. A body that nobody can save any more
    /// does not keep the others back, and neither does one that finds no place in the store, unless
    /// the command is for it: `named` is that corpse or an item in it. The caller holds no lane.
    pub(in crate::gameplay_transport) async fn near_corpses_are_stored(
        &self,
        actor: ExactActorRef,
        named: Option<[u8; 16]>,
    ) -> bool {
        let Some(journal) = self.states.journal.get() else {
            return true;
        };
        let mut near = corpses_in_reach(&*self.runtime.lock().await, actor).unwrap_or_default();
        let shown = near.len();
        near.retain(|corpse| !journal.is_left_behind(*corpse));
        if let Some(named) = named.filter(|named| near.contains(named)) {
            near = vec![named];
        }
        if near.is_empty() {
            return shown == 0;
        }
        let deadline = Instant::now() + SAVED_BEFORE_COMMAND;
        let stored = journal.store_corpses(&near);
        // An item in an open body has its body stored with it.
        let named_waits = named.is_some_and(|named| journal.store_corpses(&[named]).is_empty());
        if stored.is_empty() || named_waits {
            return false;
        }
        journal.loot_saved(Corpses::These(&stored), deadline).await
    }

    /// `named` when it is a body beside `actor` itself, and not an item in one.
    pub(in crate::gameplay_transport) async fn named_body(
        &self,
        actor: ExactActorRef,
        named: Option<[u8; 16]>,
    ) -> Option<[u8; 16]> {
        let near = corpses_in_reach(&*self.runtime.lock().await, actor)?;
        named.filter(|named| near.contains(named))
    }

    /// The settings of the Character. The first command that needs them reads them.
    pub(super) async fn known_loot_settings(
        &self,
        channel: crate::foundation::ChannelId,
        fence: CurrentCharacterItemFence,
    ) -> Option<Arc<DurableQuickLootSettings>> {
        let copies = &self.states.owner_copies;
        if let Some(known) = copies.loot_settings(fence.game_session_id) {
            return Some(known);
        }
        let (_, read) = self
            .root
            .read_quick_loot_settings(self.character, self.holder, fence, channel)
            .await
            .ok()?;
        let read = Arc::new(read);
        copies.keep_loot_settings(fence.game_session_id, Arc::clone(&read));
        Some(read)
    }

    /// The settings of the Character, when memory can follow them.
    async fn plain_loot_settings(
        &self,
        admitted: AdmittedSession,
        fence: CurrentCharacterItemFence,
    ) -> Option<Arc<DurableQuickLootSettings>> {
        let settings = self.known_loot_settings(admitted.channel_id, fence).await?;
        (settings.category_targets.is_empty()
            && !matches!(settings.unassigned_target, Recipient::GoldPouch(_)))
        .then_some(settings)
    }

    /// The copies of `corpses` that all players take from, in the same order. Those that memory
    /// does not know yet are read in one pass.
    async fn corpse_copies(
        &self,
        journal: &ChannelJournal,
        fence: CurrentCharacterItemFence,
        corpses: &[[u8; 16]],
    ) -> Option<Vec<Arc<CorpseCopy>>> {
        let mut known = Vec::with_capacity(corpses.len());
        let mut reads = Vec::new();
        for corpse in corpses {
            let copy = journal.corpse(*corpse);
            if copy.is_none() {
                reads.push((known.len(), journal.begin_corpse_read(*corpse)?));
            }
            known.push(copy);
        }
        if !reads.is_empty() {
            let missing = reads
                .iter()
                .filter_map(|(index, _)| corpses.get(*index).copied())
                .collect();
            let stored = self
                .root
                .read_corpse_copies(self.character, fence.runtime_scope, missing)
                .await
                .ok()?;
            for ((index, read), stored) in reads.into_iter().zip(stored) {
                let stored = stored?;
                let copy = Arc::new(stored.copy);
                // As for one corpse: the window ends here a little later than it does there.
                let free = Instant::now() + stored.exclusive;
                if !journal.keep_corpse(read, Arc::clone(&copy), free) {
                    return None;
                }
                *known.get_mut(index)? = Some(copy);
            }
        }
        known.into_iter().collect()
    }

    /// Check, plan and record one command without a wait between the check and the record.
    async fn quick_loot_turn(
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
        if quest_collections::carries_a_collection(self, &planned.after)
            || !states.item_uses.admit_move(
                &runtime,
                (actor, session),
                planned.touches(),
                self.owner_ms(),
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

/// The items of the corpses beside `actor` that everybody sees.
fn corpses_in_reach(
    runtime: &crate::foundation::ChannelRuntimeV1,
    actor: ExactActorRef,
) -> Option<Vec<[u8; 16]>> {
    let centre = runtime.read_actor_position(actor).ok()?.position();
    let own = ActorPosition {
        x: centre.x,
        y: centre.y,
        floor: centre.floor,
    };
    Some(
        runtime
            .visible_corpses_near(centre, 1)
            .into_iter()
            .filter(|corpse| {
                within_reach(
                    own,
                    ActorPosition {
                        x: corpse.position.x,
                        y: corpse.position.y,
                        floor: corpse.position.floor,
                    },
                )
            })
            .map(|corpse| corpse.item.item_instance_id)
            .collect(),
    )
}
