//! Items that a lever puts down and that blow up where the players pushed them, such as the
//! barrels of the Dangerous Depths. They live in Channel memory: a restart removes them and the
//! player pulls the lever again.
use super::*;
use crate::durability::quest_state::SourceStepOccurrence;
use std::collections::BTreeMap;
use world_callbacks::FuseItem;

const MAX_FUSES: usize = 256;
/// A credit that meets a busy Character or holder is tried again this often.
const CREDIT_TRIES: u8 = 30;
const SECOND_US: u64 = 1_000_000;

#[derive(Clone, Debug, PartialEq, Eq)]
enum Stage {
    Burning,
    Lit,
    /// The item is gone and its player still gets the credit of this row.
    Owed {
        room: String,
        tries: u8,
    },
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
        self.0.len() < MAX_FUSES
            && !self
                .0
                .values()
                .any(|fuse| fuse.session == session && !matches!(fuse.stage, Stage::Owed { .. }))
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
        self.fuses.lock().is_ok_and(|fuses| {
            fuses
                .0
                .get(&key)
                .is_some_and(|fuse| !matches!(fuse.stage, Stage::Owed { .. }))
        })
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
            let (stage, due_us) = match &fuse.stage {
                Stage::Burning => self.ignite(map, key, &fuse, now),
                Stage::Lit => (self.blow_up(map, key, &fuse), now),
                Stage::Owed { room, tries } => (
                    self.pay_blast(&fuse, room, *tries).await,
                    now.saturating_add(SECOND_US),
                ),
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

    /// Removes the item. The answer names the credit that its room still owes the player.
    fn blow_up(&self, map: &BundleMap, key: u64, fuse: &Fuse) -> Option<Stage> {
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
        self.callback_content()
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
    async fn pay_blast(&self, fuse: &Fuse, room: &str, tries: u8) -> Option<Stage> {
        let callback = self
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
mod tests {
    use super::*;
    use crate::gameplay_transport::actor_spell::tests::runtime_with_player;

    #[test]
    fn a_player_has_one_burning_item_and_a_credit_ends() -> Result<(), Box<dyn std::error::Error>> {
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
        let owed = Stage::Owed {
            room: "room".into(),
            tries: 0,
        };
        fuses.next(7, Some(owed), 122);
        assert!(fuses.accepts(session), "the lever works again");
        fuses.next(7, None, 122);
        assert!(fuses.0.is_empty());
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
