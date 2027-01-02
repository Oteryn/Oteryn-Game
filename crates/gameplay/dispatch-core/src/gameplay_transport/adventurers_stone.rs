//! Core part of `gameplay_transport::adventurers_stone`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;
use crate::durability::character_last_position::FinalLastPosition;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::quest_state::adventurers_stone::GuildStoneTravel;
use crate::foundation::CommandRef;
use crate::foundation::MovementLocalPosition;
use crate::foundation::MovementPositionSnapshot;
use std::collections::HashMap;
use std::collections::HashSet;
use std::sync::Mutex;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TravelContent {
    pub refusal: &'static str,
    pub exit_seconds: u64,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static TRAVEL: std::sync::LazyLock<TravelContent> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../content/movement/stone-travel.json"
    ))
    .expect("invalid movement/stone-travel content")
});

#[test]
fn load_travel_content() {
    assert!(!TRAVEL.refusal.is_empty() && TRAVEL.exit_seconds > 0);
}

// Prevent periodic captures of the old position between the durable write and its live install.
// A travel whose outcome is not proven keeps its record, including when the operation is
// cancelled, until movement, capture or resume settles it (the Dawnport departure pattern).
#[derive(Default)]
pub struct GuildStoneMoves {
    moving: Mutex<HashSet<GameSessionId>>,
    pub pending: Mutex<HashMap<GameSessionId, PendingStone>>,
    // Since when a Guild exit runs again because it could not move its player.
    exits: Mutex<HashMap<GameSessionId, tokio::time::Instant>>,
    #[cfg(any(test, feature = "test-support"))]
    pub lose_outcome: std::sync::atomic::AtomicBool,
    #[cfg(any(test, feature = "test-support"))]
    pub busy_lookup: std::sync::atomic::AtomicBool,
    #[cfg(any(test, feature = "test-support"))]
    pub reject_once: std::sync::atomic::AtomicBool,
}

#[derive(Clone, Copy)]
pub struct PendingStone {
    pub movement: StoneMove,
    pub placed: FinalLastPosition,
}

impl GuildStoneMoves {
    pub fn held(&self, session: GameSessionId) -> bool {
        self.moving
            .lock()
            .map_or(true, |moving| moving.contains(&session))
            || self
                .pending
                .lock()
                .map_or(true, |pending| pending.contains_key(&session))
    }

    pub fn forget(&self, session: GameSessionId) {
        if let Ok(mut pending) = self.pending.lock() {
            pending.remove(&session);
        }
    }

    /// Whether the exit of this session may run once more. The time counts from its first
    /// failed run, so an exit that can never finish does not hold the player's other work.
    pub fn exit_may_run_again(&self, session: GameSessionId) -> bool {
        let Ok(mut exits) = self.exits.lock() else {
            return false;
        };
        let since = *exits
            .entry(session)
            .or_insert_with(tokio::time::Instant::now);
        let again = since.elapsed() < std::time::Duration::from_secs(TRAVEL.exit_seconds);
        if !again {
            exits.remove(&session);
        }
        again
    }

    pub fn exit_is_over(&self, session: GameSessionId) {
        if let Ok(mut exits) = self.exits.lock() {
            exits.remove(&session);
        }
    }

    pub fn start(&self, session: GameSessionId, resume: bool) -> Option<MoveHold<'_>> {
        if !resume && self.pending.lock().ok()?.contains_key(&session) {
            return None;
        }
        self.moving.lock().ok()?.insert(session).then(|| MoveHold {
            moves: self,
            session,
        })
    }
}

pub struct MoveHold<'a> {
    moves: &'a GuildStoneMoves,
    pub session: GameSessionId,
}

impl Drop for MoveHold<'_> {
    fn drop(&mut self) {
        if let Ok(mut moving) = self.moves.moving.lock() {
            moving.remove(&self.session);
        }
    }
}

#[derive(Clone, Copy)]
pub struct StoneMove {
    pub actor: ExactActorRef,
    pub fence: CurrentCharacterItemFence,
    pub command: CommandRef,
    pub expected: MovementPositionSnapshot,
    pub destination: MovementLocalPosition,
    pub travel: GuildStoneTravel,
}
