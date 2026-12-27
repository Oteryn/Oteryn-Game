//! Items that a lever puts down and that blow up where the players pushed them, such as the
//! barrels of the Dangerous Depths. They live in Channel memory: a restart removes them and the
//! player pulls the lever again.
use super::script_debts::{Debt, Owed};
use super::*;
use std::collections::BTreeMap;
use world_callbacks::FuseItem;

const MAX_FUSES: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Burning,
    Lit,
}

#[derive(Clone)]
struct Fuse {
    row: String,
    actor: ExactActorRef,
    session: GameSessionId,
    command: CommandRef,
    stage: Stage,
    due_us: u64,
}

/// By the key of the item on the map.
#[derive(Default)]
pub(super) struct Fuses(BTreeMap<u64, Fuse>);

impl Fuses {
    /// Crystal actions_lever_barrel.lua:134: a player has one item at a time.
    fn accepts(&self, session: GameSessionId) -> bool {
        self.0.len() < MAX_FUSES && !self.0.values().any(|fuse| fuse.session == session)
    }

    fn due(&self, now_us: u64) -> Vec<(u64, Fuse)> {
        self.0
            .iter()
            .filter(|(_, fuse)| fuse.due_us <= now_us)
            .map(|(key, fuse)| (*key, fuse.clone()))
            .collect()
    }

    fn next(&mut self, key: u64, stage: Option<Stage>, due_us: u64) {
        match (stage, self.0.get_mut(&key)) {
            (Some(stage), Some(fuse)) => {
                fuse.stage = stage;
                fuse.due_us = due_us;
            }
            _ => {
                self.0.remove(&key);
            }
        }
    }
}

impl PendingCallbacks {
    /// Whether the players may push this item.
    pub(in crate::gameplay_transport) fn is_burning(&self, key: u64) -> bool {
        self.fuses
            .lock()
            .is_ok_and(|fuses| fuses.0.contains_key(&key))
    }

    /// The next item or script step of a quest.
    pub(in crate::gameplay_transport) fn next_fuse_due_us(&self) -> Option<u64> {
        let fuses = self.fuses.lock().ok()?;
        let burning = fuses.0.values().map(|fuse| fuse.due_us).min();
        burning.into_iter().chain(self.next_script_due_us()).min()
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    /// Runs after the Use of the row committed.
    pub(super) fn light_fuse(
        &self,
        callback: &Callback,
        actor: ExactActorRef,
        command: UseCommand,
    ) {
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

    /// Called by the source owner cycle; bounded by the burning items and the waiting scripts.
    pub(in crate::gameplay_transport) async fn burn_fuses(&self) {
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

    fn fuse_row(&self, key: &str) -> Option<&FuseItem> {
        self.callback_content()
            .iter()
            .find(|callback| callback.key == key)?
            .effects
            .fuse
            .as_ref()
    }

    fn ignite(&self, map: &BundleMap, key: u64, fuse: &Fuse, now: u64) -> (Option<Stage>, u64) {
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
    fn blow_up(&self, map: &BundleMap, key: u64, fuse: &Fuse) {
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
    fn owe_blast(&self, fuse: &Fuse, at: Position) {
        let room = self.callback_content().iter().find(|callback| {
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
            Err(_) => super::super::operator_event("event=quest_script_credit_lost reason=ledger"),
        }
    }
}

/// The tile where the item was taken. A push may come between the look and the removal; then
/// the item is looked up again, so the blast and its credit belong to the tile it ended on.
fn take_where_it_is(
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

fn say(map: &BundleMap, speaker: ExactActorRef, position: TilePos, text: &str) {
    map.facts
        .emit_movement_speech(crate::map::facts::MovementSpeech {
            speaker,
            position,
            talk_type: 36,
            text: text.to_owned(),
            captured_name: None,
        });
}

fn square(centre: TilePos, radius: u8) -> impl Iterator<Item = TilePos> {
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

#[cfg(test)]
impl ComposedFreshAdmission<'_, '_, '_> {
    /// As an item of this row that blew up here.
    pub(in crate::gameplay_transport) fn owe_blast_for_test(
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gameplay_transport::actor_spell::tests::runtime_with_player;

    #[test]
    fn a_player_has_one_burning_item() -> Result<(), Box<dyn std::error::Error>> {
        let (_, actor, session) = runtime_with_player(0x75);
        let (_, _, other) = runtime_with_player(0x76);
        let mut fuses = Fuses::default();
        assert!(fuses.accepts(session));
        fuses.0.insert(
            7,
            Fuse {
                row: "row".into(),
                actor,
                session,
                command: CommandRef::new(
                    session,
                    CommandId::new(1).map_err(|error| format!("{error:?}"))?,
                ),
                stage: Stage::Burning,
                due_us: 120,
            },
        );
        assert!(!fuses.accepts(session));
        assert!(fuses.accepts(other));
        assert!(fuses.due(119).is_empty());
        assert_eq!(fuses.due(120).len(), 1);
        fuses.next(7, Some(Stage::Lit), 122);
        assert!(!fuses.accepts(session));
        assert!(fuses.due(121).is_empty());
        fuses.next(7, None, 122);
        assert!(fuses.0.is_empty());
        assert!(fuses.accepts(session), "the lever works again");
        Ok(())
    }

    #[test]
    fn a_push_during_the_blast_moves_the_blast() {
        let from = TilePos {
            x: 100,
            y: 100,
            floor: -14,
        };
        let to = TilePos { x: 101, ..from };
        let place = std::cell::Cell::new(Some(from));
        let taken = take_where_it_is(
            || place.get(),
            |at| {
                if at == from {
                    // The push wins this race.
                    place.set(Some(to));
                    return false;
                }
                place.get() == Some(at)
            },
        );
        assert_eq!(taken, Some(to));
        assert_eq!(take_where_it_is(|| None, |_| true), None);
    }

    #[test]
    fn the_blast_covers_thirteen_by_thirteen_tiles() {
        let centre = TilePos {
            x: 33880,
            y: 32064,
            floor: -14,
        };
        let tiles: std::collections::BTreeSet<_> = square(centre, 6).collect();
        assert_eq!(tiles.len(), 169);
        assert!(tiles.contains(&TilePos { x: 33886, ..centre }));
        assert!(!tiles.contains(&TilePos { x: 33887, ..centre }));
    }
}
