//! Core part of `gameplay_transport::loop_move::from_memory::quick_loot`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;
use crate::gameplay_transport::channel_journal::Corpses;
use crate::gameplay_transport::item_view::corpse_open::within_reach;
use crate::gameplay_transport::world_spatial::ActorPosition;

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
