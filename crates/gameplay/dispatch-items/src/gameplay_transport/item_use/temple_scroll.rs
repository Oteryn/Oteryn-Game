//! WU26-06 Temple Teleport Scroll (`docs/contracts/TEMPLE_TELEPORT_SCROLL_V1.md`): the Channel
//! owner's use of item 25718 from the carried tree. PREPARE refuses a NOLOGOUT cell, a logout
//! block and a protection-zone block, resolves the home temple and checks its landing; the
//! native item-use writer burns the scroll with its use row and, before COMMIT, moves the actor
//! to the free landing closest to the temple. No landing rolls the burn back, so the scroll is
//! never consumed without the move. An expired scroll is removed by the Item deadline owner,
//! not by a use; a use that races its deadline is refused with nothing written. English
//! TibiaWiki "Temple Teleport Scroll"; Winter Update 2026 thread 565.

use crate::content::NativeEntryMovementCells;
use crate::durability::item_use::temple_scroll::TempleLanding;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId, MovementLocalPosition};
use crate::map::floor::CellBlocker;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_protocol_oteryn::world_object::UseDisposition;
use oteryn_simulation_determinism::SemanticTimeMicros;
use std::future::Future;
use std::pin::Pin;

/// The landing order around the temple, after the temple cell itself: Crystal's placement
/// ring (`Map::placeCreature`'s normal relative list, the closest-free-tile search a temple
/// teleport uses), row by row from the north-west.
pub const LANDING_RING: [(i32, i32); 8] = [
    (-1, -1),
    (0, -1),
    (1, -1),
    (-1, 0),
    (1, 0),
    (-1, 1),
    (0, 1),
    (1, 1),
];

/// A PREPARE refusal of the scroll; each burns, moves and writes nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TempleScrollRefusal {
    /// The actor's cell is NOLOGOUT, or its zone evidence is unreadable.
    NoLogoutZone,
    /// The `LOGOUT_INTENT` predicate refuses: a live PvP lock or the PvE in-fight deadline.
    InFight,
    /// The live PvP lock blocks protection-zone entry.
    PzBlocked,
}

impl TempleScrollRefusal {
    pub const fn disposition(self) -> UseDisposition {
        match self {
            Self::NoLogoutZone | Self::InFight => UseDisposition::NotPossible,
            Self::PzBlocked => UseDisposition::PzBlocked,
        }
    }
}

/// The contract's refusal order: the zone, then the logout block, then the PZ block.
pub const fn temple_scroll_refusal(
    no_logout: Option<bool>,
    in_fight: bool,
    pz_blocked: bool,
) -> Option<TempleScrollRefusal> {
    if !matches!(no_logout, Some(false)) {
        Some(TempleScrollRefusal::NoLogoutZone)
    } else if in_fight {
        Some(TempleScrollRefusal::InFight)
    } else if pz_blocked {
        Some(TempleScrollRefusal::PzBlocked)
    } else {
        None
    }
}

/// The burn's move to the temple: under the runtime and spell-state guards, in their
/// established order, the first free landing of the temple and its ring.
pub struct ScrollLanding<'s> {
    pub runtime: &'s tokio::sync::Mutex<ChannelRuntimeV1>,
    pub spell_states: &'s tokio::sync::Mutex<ChannelSpellStates>,
    pub cells: &'s NativeEntryMovementCells,
    pub actor: ExactActorRef,
    pub session: GameSessionId,
    pub temple: MovementLocalPosition,
    pub closed: &'s dyn CellBlocker,
    pub owner_now: &'s (dyn Fn() -> SemanticTimeMicros + Sync),
}

impl TempleLanding for ScrollLanding<'_> {
    fn land(&self) -> Pin<Box<dyn Future<Output = bool> + Send + '_>> {
        Box::pin(async move {
            let mut runtime = self.runtime.lock().await;
            let mut states = self.spell_states.lock().await;
            !states.is_dead(self.actor)
                && temple_landing(
                    &mut runtime,
                    &mut states,
                    self.cells,
                    self.actor,
                    self.session,
                    self.temple,
                    self.closed,
                    (self.owner_now)(),
                    true,
                )
        })
    }
}

/// The landings in order: the temple cell, then [`LANDING_RING`] on the temple's floor.
pub fn landing_candidates(temple: MovementLocalPosition) -> [MovementLocalPosition; 9] {
    let mut candidates = [temple; 9];
    for (candidate, (dx, dy)) in candidates.iter_mut().skip(1).zip(LANDING_RING) {
        candidate.x = temple.x.saturating_add(dx);
        candidate.y = temple.y.saturating_add(dy);
    }
    candidates
}

/// The callback teleport proof, the one the citizenship and quest teleports use, from the
/// actor's current position to the first landing that admits it (walkable, open, unoccupied,
/// not closed by the PvP block); `commit` applies it. `false` when no landing admits one.
#[allow(
    clippy::too_many_arguments,
    reason = "binds the exact actor, session, landing, closed doors, clock and the commit step"
)]
pub fn temple_landing(
    runtime: &mut ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    cells: &NativeEntryMovementCells,
    actor: ExactActorRef,
    session: GameSessionId,
    temple: MovementLocalPosition,
    closed: &dyn CellBlocker,
    now: SemanticTimeMicros,
    commit: bool,
) -> bool {
    let Ok(entered) = runtime.read_actor_position(actor) else {
        return false;
    };
    let blocked = oteryn_gameplay_dispatch_core::gameplay_transport::pvp_live::locks::pz_blocked(
        states, actor, session, now,
    );
    for landing in landing_candidates(temple) {
        if let Ok(proof) = crate::map::floor::prepare_quest_callback_teleport_facing(
            runtime, cells, actor, session, entered, landing, blocked, closed, None,
        ) {
            return !commit || states.commit_relocation(runtime, cells, session, now.get(), proof);
        }
    }
    false
}
