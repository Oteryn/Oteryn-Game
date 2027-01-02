//! Items that a lever puts down and that blow up where the players pushed them, such as the
//! barrels of the Dangerous Depths. They live in Channel memory: a restart removes them and the
//! player pulls the lever again.

#[cfg(any(test, feature = "test-support"))]
use crate::foundation::GameSessionId;
use crate::foundation::{CommandId, CommandRef, ExactActorRef};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use crate::map::boot::BundleMap;
use crate::map::overlay::TilePos;
use crate::map::view::MapFacts;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::UseCommand;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::fuses::{Fuse, Stage};
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::script_debts::{
    Debt, Owed,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::tile;
use oteryn_gameplay_quests::quest::world_callbacks::{Callback, FuseItem, Position};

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

    /// Removes the item. Its room then owes the player a credit.
    pub fn blow_up(&self, map: &BundleMap, key: u64, fuse: &Fuse) {
        let Some(row) = self.fuse_row(&fuse.row) else {
            return;
        };
        let Some(at) = take_where_it_is(
            || map.facts.movement_item(key).map(|(at, _)| at),
            |at| map.facts.remove_movement_item(at, key, row.lit),
        ) else {
            return;
        };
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
        self.owe_blast(fuse, at);
    }

    /// The room of the blast credits the player. The script debts pay him, so neither a busy store
    /// nor the end of his session loses it.
    pub fn owe_blast(&self, fuse: &Fuse, at: Position) {
        let room = self.host.callback_content().iter().find(|callback| {
            callback
                .effects
                .blast_room
                .as_ref()
                .is_some_and(|room| room.fuse == fuse.row && room.contains(callback, at))
        });
        let Some(room) = room else { return };
        let owed = Owed {
            debt: Debt::Credit {
                callback: room.key.clone(),
                wearing: &[],
            },
            actor: fuse.actor,
            session: fuse.session,
            command: fuse.command,
            due_us: self.owner_now().get(),
        };
        match self.states.quest_callbacks.scripts.lock() {
            Ok(mut scripts) => scripts.debts.owe(owed),
            Err(_) => oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(
                "event=quest_script_credit_lost reason=ledger",
            ),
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

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    /// As an item of this row that blew up here.
    #[cfg(any(test, feature = "test-support"))]
    pub fn owe_blast_for_test(
        &self,
        (actor, session): (ExactActorRef, GameSessionId),
        command: CommandRef,
        (row, at): (&str, Position),
    ) {
        let fuse = Fuse {
            row: row.to_owned(),
            actor,
            session,
            command,
            stage: Stage::Lit,
            due_us: 0,
        };
        self.owe_blast(&fuse, at);
    }
}

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    /// Called by the source owner cycle; bounded by the burning items and the waiting scripts.
    pub async fn burn_fuses(&self) {
        self.refresh_harm_wards().await;
        self.run_due_scripts().await;
        let now = self.owner_now().get();
        let due = match self.states.quest_callbacks.fuses.lock() {
            Ok(fuses) if !fuses.0.is_empty() => fuses.due(now),
            _ => return,
        };
        let Some(map) = self.bundle_map() else { return };
        for (key, fuse) in due {
            let (stage, due_us) = match fuse.stage {
                Stage::Burning => self.ignite(map, key, &fuse, now),
                Stage::Lit => {
                    self.blow_up(map, key, &fuse);
                    (None, now)
                }
            };
            if let Ok(mut fuses) = self.states.quest_callbacks.fuses.lock() {
                fuses.next(key, stage, due_us);
            }
        }
    }
}
