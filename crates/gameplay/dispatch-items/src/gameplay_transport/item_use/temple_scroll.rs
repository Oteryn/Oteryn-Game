//! WU26-06 Temple Teleport Scroll (`docs/contracts/TEMPLE_TELEPORT_SCROLL_V1.md`): the Channel
//! owner's use of item 25718 from the carried tree. PREPARE refuses a NOLOGOUT cell, a logout
//! block and a protection-zone block, resolves the home temple and checks its landing; the
//! native item-use writer burns the scroll with its use row and, before COMMIT, moves the actor
//! to the free landing closest to the temple. No landing rolls the burn back, so the scroll is
//! never consumed without the move. An expired scroll is removed by the Item deadline owner,
//! not by a use; a use that races its deadline is refused with nothing written. English
//! TibiaWiki "Temple Teleport Scroll"; Winter Update 2026 thread 565.

use crate::content::NativeEntryMovementCells;
use crate::durability::character_authority::SERVER_BUILD_ID;
use crate::durability::item_transfer::{BackpackEntry, CurrentCharacterItemFence};
use crate::durability::item_use::temple_scroll::{TempleLanding, TempleScrollOutcome};
use crate::durability::item_use::{
    ItemUseError, ItemUseFlaskPlan, ItemUseInventory, ItemUseKind, ItemUseRequest,
};
use crate::foundation::{
    ChannelRuntimeV1, ExactActorRef, GameSessionId, MovementLocalPosition, RuntimeScopeRefV1,
};
use crate::gameplay_transport::host::{ItemsHost, ItemsOwner};
use crate::gameplay_transport::item_use::unix_ms;
use crate::interaction_chest_use::entry_chest;
use crate::map::floor::CellBlocker;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::combat_lock_fact::PvpLockSource;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::UseCommand;
use oteryn_gameplay_dispatch_core::gameplay_transport::item_use::ITEMUSE0_RL_04_AMBIGUOUS_MS;
use oteryn_gameplay_dispatch_core::gameplay_transport::logout::in_fight_logout_retry;
use oteryn_gameplay_dispatch_core::gameplay_transport::pvp_live::locks::pz_blocked;
use oteryn_protocol_oteryn::world_object::UseDisposition;
use oteryn_simulation_determinism::SemanticTimeMicros;
use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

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
    fn temple(&self) -> Option<[i32; 3]> {
        Some([self.temple.x, self.temple.y, i32::from(self.temple.floor)])
    }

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

impl<H: ItemsHost> ItemsOwner<'_, '_, '_, '_, H> {
    /// One scroll use. The caller holds the spell lane permit and has admitted the command on
    /// the actor's item-use gate.
    pub async fn use_temple_scroll(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        fence: CurrentCharacterItemFence,
        inventory: &ItemUseInventory,
        entry: &BackpackEntry,
    ) -> Result<UseDisposition, UseDisposition> {
        let session = command.game_session_id;
        if !matches!(fence.runtime_scope, RuntimeScopeRefV1::Channel { .. }) {
            return Err(UseDisposition::Rejected);
        }
        // An unreadable fence or PvP row proves no fight deadline (LOGOUT_INTENT's own rule).
        if !self.host.refresh_pvp_locks_for_use(actor, session).await {
            return Err(UseDisposition::Rejected);
        }
        let Some(zones) = self.logout_zones(actor).await else {
            return Err(UseDisposition::NotPossible);
        };
        let no_logout = self.no_logout_tile(&mut *self.runtime.lock().await, actor);
        let fact = self.host.combat_lock_fact(actor, session).await;
        let in_fight = in_fight_logout_retry(
            fact.pvp == PvpLockSource::LiveBlocked,
            fact.pve_in_fight_until.map(|until| until.get()),
            fact.sampled_at().get(),
            zones.protection_zone,
        )
        .is_some();
        let pz_blocked = pz_blocked(
            &*self.states.spell_states.lock().await,
            actor,
            session,
            self.owner_now(),
        );
        if let Some(refusal) = temple_scroll_refusal(no_logout, in_fight, pz_blocked) {
            return Err(refusal.disposition());
        }
        let temple = self
            .host
            .home_temple(session)
            .await
            .ok_or(UseDisposition::NotPossible)?;
        // The closed doors are read before the runtime guard, as the paced movement owner does.
        let (bundle_doors, legacy);
        let closed: &dyn CellBlocker = if let Some(map) = self.bundle_map() {
            bundle_doors = crate::map::floor::BundleDoors(&map.facts);
            &bundle_doors
        } else {
            legacy = self.door.lock().await.blocking_cells().clone();
            &legacy
        };
        let source = entry.item.item_instance_id;
        let ids = crate::operator_files::uuid_v7()
            .and_then(|transaction| Ok((transaction, crate::operator_files::uuid_v7()?)));
        let (Ok((transaction_id, event_id)), Ok(occurred_at_unix_ms)) = (ids, unix_ms()) else {
            return Err(UseDisposition::Rejected);
        };
        let request = ItemUseRequest {
            kind: ItemUseKind::TempleScroll,
            command_id: command.command_id,
            content_revision: inventory.content_revision.clone(),
            ruleset_revision: inventory.ruleset_revision.clone(),
            sim_revision: entry_chest::SIM_REVISION.to_owned(),
            transaction_id,
            event_id,
            occurred_at_unix_ms,
            server_build_id: SERVER_BUILD_ID.to_owned(),
            source_item_instance_id: source,
            source_definition: entry.item.definition.clone(),
            source_quantity_before: entry.item.quantity,
            flask: ItemUseFlaskPlan::None,
        };
        // PREPARE: the actor and the landing, then the gate (one use in flight).
        {
            let mut runtime = self.runtime.lock().await;
            let mut states = self.states.spell_states.lock().await;
            if states.is_dead(actor) || !states.spell_idle(&runtime, actor, session) {
                return Err(UseDisposition::Rejected);
            }
            if !temple_landing(
                &mut runtime,
                &mut states,
                self.movement_cells(),
                actor,
                session,
                temple,
                closed,
                self.owner_now(),
                false,
            ) {
                return Err(UseDisposition::NotPossible);
            }
            let gate = states
                .item_uses
                .gate(&runtime, actor, session)
                .ok_or(UseDisposition::Rejected)?;
            if gate.unspendable.contains(&source) {
                return Err(UseDisposition::StaleState);
            }
            gate.start(ItemUseKind::TempleScroll, self.owner_ms())?;
        }
        // The move runs inside the burn's transaction, before COMMIT (the writer calls it).
        let owner_now = || self.owner_now();
        let landing = ScrollLanding {
            runtime: &self.runtime,
            spell_states: &self.states.spell_states,
            cells: self.movement_cells(),
            actor,
            session,
            temple,
            closed,
            owner_now: &owner_now,
        };
        let commit = self.root.commit_temple_scroll_use(
            self.character,
            self.holder,
            fence,
            request,
            &landing,
        );
        let bound = Duration::from_millis(ITEMUSE0_RL_04_AMBIGUOUS_MS);
        let (disposition, ambiguous) = match tokio::time::timeout(bound, commit).await {
            // Every landing was taken at commit, or the scroll's deadline passed before the
            // Item deadline owner removed it: the burn rolled back and nothing was written.
            Ok(Ok(TempleScrollOutcome::NoLanding | TempleScrollOutcome::Expired)) => {
                (UseDisposition::NotPossible, false)
            }
            Ok(Ok(TempleScrollOutcome::Used | TempleScrollOutcome::AlreadyCommitted)) => {
                (UseDisposition::Committed, false)
            }
            Ok(Err(ItemUseError::StaleState)) => (UseDisposition::StaleState, false),
            Ok(Err(ItemUseError::Unavailable(_))) | Err(_) => (UseDisposition::Rejected, true),
            Ok(Err(_)) => (UseDisposition::Rejected, false),
        };
        // A use moved the actor before its COMMIT; a replay applied its effect then.
        let runtime = self.runtime.lock().await;
        let mut states = self.states.spell_states.lock().await;
        let reserved = [source];
        let unspendable: &[[u8; 16]] = if ambiguous { &reserved } else { &[] };
        if let Some(gate) = states.item_uses.gate(&runtime, actor, session) {
            gate.settle(command.command_id, disposition, unspendable);
        }
        Ok(disposition)
    }
}
