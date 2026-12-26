//! Items that a lever puts down and that blow up where the players pushed them, such as the
//! barrels of the Dangerous Depths. They live in Channel memory: a restart removes them and the
//! player pulls the lever again.

use crate::durability::quest_state::SourceStepOccurrence;
use crate::foundation::{CommandId, CommandRef, ExactActorRef};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use crate::map::boot::BundleMap;
use crate::map::overlay::TilePos;
use crate::map::view::MapFacts;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::UseCommand;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::fuses::{Fuse, Stage};
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::tile;
use oteryn_gameplay_quests::quest::world_callbacks::{Callback, FuseItem, Position};

/// A credit that meets a busy Character or holder is tried again this often.
pub const CREDIT_TRIES: u8 = 30;

pub const SECOND_US: u64 = 1_000_000;

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    /// Runs after the Use of the row committed.
    pub fn light_fuse(&self, callback: &Callback, actor: ExactActorRef, command: UseCommand) {
        let (Some(fuse), Some(map)) = (&callback.effects.fuse, self.bundle_map()) else {
            return;
        };
        let Ok(id) = CommandId::new(command.command_id) else {
            return;
        };
        let session = command.game_session_id;
        let Ok(mut fuses) = self.states.quest_callbacks.fuses.lock() else {
            return;
        };
        if !fuses.accepts(session) {
            return;
        }
        let Some(key) = map
            .facts
            .place_movement_item(tile(fuse.position), fuse.item)
        else {
            return;
        };
        fuses.0.insert(
            key,
            Fuse {
                row: callback.key.clone(),
                actor,
                session,
                command: CommandRef::new(session, id),
                stage: Stage::Burning,
                due_us: self
                    .owner_now()
                    .get()
                    .saturating_add(u64::from(fuse.burn_ms) * 1_000),
            },
        );
    }

    pub fn fuse_row(&self, key: &str) -> Option<&FuseItem> {
        self.host
            .callback_content()
            .iter()
            .find(|callback| callback.key == key)?
            .effects
            .fuse
            .as_ref()
    }

    pub fn ignite(&self, map: &BundleMap, key: u64, fuse: &Fuse, now: u64) -> (Option<Stage>, u64) {
        let Some(((at, _), row)) = map.facts.movement_item(key).zip(self.fuse_row(&fuse.row))
        else {
            return (None, now);
        };
        if !map.facts.transform_movement_item(key, row.lit) {
            return (None, now);
        }
        say(map, fuse.actor, at, &row.lit_text);
        (
            Some(Stage::Lit),
            now.saturating_add(u64::from(row.lit_ms) * 1_000),
        )
    }

    /// Removes the item. The answer names the credit that its room still owes the player.
    pub fn blow_up(&self, map: &BundleMap, key: u64, fuse: &Fuse) -> Option<Stage> {
        let row = self.fuse_row(&fuse.row)?;
        let at = take_where_it_is(
            || map.facts.movement_item(key).map(|(at, _)| at),
            |at| map.facts.remove_movement_item(at, key, row.lit),
        )?;
        for tile in square(at, row.radius) {
            if map
                .overlay
                .base()
                .tile(tile.x, tile.y, tile.floor)
                .is_some()
            {
                map.facts.emit_movement_effect(tile, row.effect);
            }
        }
        say(map, fuse.actor, at, &row.blast_text);
        let at = Position {
            x: at.x,
            y: at.y,
            floor: at.floor,
        };
        self.host
            .callback_content()
            .iter()
            .find(|callback| {
                callback
                    .effects
                    .blast_room
                    .as_ref()
                    .is_some_and(|room| room.fuse == fuse.row && room.contains(callback, at))
            })
            .map(|callback| Stage::Owed {
                room: callback.key.clone(),
                tries: CREDIT_TRIES,
            })
    }

    /// The player's own fenced transaction, bound to the Use of the lever.
    pub async fn pay_blast(&self, fuse: &Fuse, room: &str, tries: u8) -> Option<Stage> {
        let callback = self
            .host
            .callback_content()
            .iter()
            .find(|callback| callback.key == room)?;
        if !self.meets_storage(callback, fuse.session) {
            return None;
        }
        let again = tries.checked_sub(1).map(|tries| Stage::Owed {
            room: room.to_owned(),
            tries,
        });
        let fence = match self.current_quest_fence_durable(fuse.session).await {
            Ok(Some(fence)) => fence,
            Ok(None) => return None,
            Err(_) => return again,
        };
        let Some(slot) = self.revision_sequencer.try_acquire(fence.character_id) else {
            return again;
        };
        let occurrence = SourceStepOccurrence::nearby_use(fuse.command, &callback.key);
        if self.credit_player(callback, fence, slot, occurrence).await {
            None
        } else {
            again
        }
    }
}

/// The tile where the item was taken. A push may come between the look and the removal; then
/// the item is looked up again, so the blast and its credit belong to the tile it ended on.
pub fn take_where_it_is(
    find: impl Fn() -> Option<TilePos>,
    remove: impl Fn(TilePos) -> bool,
) -> Option<TilePos> {
    let mut at = find()?;
    while !remove(at) {
        let next = find()?;
        if next == at {
            // It stands still and cannot be taken; the blast still happens here.
            break;
        }
        at = next;
    }
    Some(at)
}

pub fn say(map: &BundleMap, speaker: ExactActorRef, position: TilePos, text: &str) {
    map.facts
        .emit_movement_speech(crate::map::facts::MovementSpeech {
            speaker,
            position,
            talk_type: 36,
            text: text.to_owned(),
            captured_name: None,
        });
}

pub fn square(centre: TilePos, radius: u8) -> impl Iterator<Item = TilePos> {
    let around =
        move |at: u16| at.saturating_sub(u16::from(radius))..=at.saturating_add(u16::from(radius));
    around(centre.x).flat_map(move |x| {
        around(centre.y).map(move |y| TilePos {
            x,
            y,
            floor: centre.floor,
        })
    })
}
