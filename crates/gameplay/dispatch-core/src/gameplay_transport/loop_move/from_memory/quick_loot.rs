//! Core part of `gameplay_transport::loop_move::from_memory::quick_loot`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::super::Digest;
use super::*;
use crate::durability::character_quick_loot::DurableQuickLootSettings;
use crate::durability::item_transfer::queued::CorpseCopy;
use crate::gameplay_transport::channel_journal::Corpses;
use crate::gameplay_transport::connection::AdmittedSession;
use crate::gameplay_transport::item_view::corpse_open::within_reach;
use crate::gameplay_transport::world_spatial::ActorPosition;
use oteryn_gameplay_items::quick_loot::MAX_NEARBY_CORPSES;
use oteryn_gameplay_items::quick_loot::Recipient;
use oteryn_protocol_oteryn::quick_loot as wire;
use oteryn_protocol_oteryn::quick_loot::QuickLootAction;
use oteryn_protocol_oteryn::quick_loot::QuickLootRequest;

impl AdmissionOwners<'_, '_, '_> {
    /// From here on the transaction of `command` answers it, also when it is sent again.
    pub async fn quick_loot_is_stored(&self, actor: ExactActorRef, command: UseCommand) {
        let (runtime, mut states) = self.runtime_with_spell_states().await;
        states.item_uses.keep_quick_loot(
            &runtime,
            (actor, command.game_session_id),
            command.command_id,
            None,
        );
    }

    /// Before the stored corpses beside `actor` are looted: one that lies in memory alone is saved,
    /// and loot from them too. `false` when it is not in time. A body that nobody can save any more
    /// does not keep the others back, and neither does one that finds no place in the store, unless
    /// the command is for it: `named` is that corpse or an item in it. The caller holds no lane.
    pub async fn near_corpses_are_stored(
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
    pub async fn named_body(
        &self,
        actor: ExactActorRef,
        named: Option<[u8; 16]>,
    ) -> Option<[u8; 16]> {
        let near = corpses_in_reach(&*self.runtime.lock().await, actor)?;
        named.filter(|named| near.contains(named))
    }
}

/// The items of the corpses beside `actor` that everybody sees.
pub fn corpses_in_reach(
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

/// What the command opens, and where the player stands.
pub struct Opened {
    pub selected: Option<[u8; 16]>,
    /// In the order of their ids.
    pub corpses: Vec<[u8; 16]>,
    pub cell: [u8; 10],
}

impl AdmissionOwners<'_, '_, '_> {
    /// The corpses that the command opens. A named corpse that memory does not show in reach, and
    /// no corpse at all, is left to the stored rows.
    pub async fn opened_corpses(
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

    /// The settings of the Character. The first command that needs them reads them.
    pub async fn known_loot_settings(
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
    pub async fn plain_loot_settings(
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
    pub async fn corpse_copies(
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
}
