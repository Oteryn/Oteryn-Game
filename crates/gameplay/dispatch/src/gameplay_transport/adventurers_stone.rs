//! Carried Adventurer's Stone admission and its paired Guild return.
use super::*;
use crate::durability::character_last_position::{FinalLastPosition, LastVitals};
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::quest_state::adventurers_stone::GuildStoneTravel;
use crate::foundation::{CommandId, CommandRef, MovementLocalPosition, MovementPositionSnapshot};
use crate::map::overlay::TilePos;
use crate::map::view::MapFacts;
use oteryn_protocol_oteryn::world_object::UseDisposition;
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

// Crystal 201189f8 data-global/scripts/actions/adventurers_guild/adventurers_stone.lua:5-22,96.
// Tibia Fandom, Adventurer's Stone: use from a city temple. Depot use is disabled.
const ARRIVAL: MovementLocalPosition = MovementLocalPosition {
    x: 32210,
    y: 32300,
    floor: 6,
};
pub(super) const TEMPLES: [(u32, i16, [i32; 4]); 17] = [
    (5, 7, [32727, 31632, 32736, 31639]),
    (6, 7, [32358, 31777, 32364, 31787]),
    (7, 11, [32642, 31921, 32656, 31929]),
    (8, 7, [32365, 32231, 32374, 32243]),
    (9, 7, [32953, 32072, 32963, 32081]),
    (10, 8, [33188, 32844, 33201, 32857]),
    (11, 8, [33208, 31803, 33225, 31819]),
    (12, 11, [33018, 31514, 33032, 31531]),
    (13, 1, [33210, 32450, 33217, 32457]),
    (14, 7, [32313, 32818, 32322, 32830]),
    (15, 7, [32590, 32740, 32600, 32750]),
    (16, 7, [32209, 31130, 32215, 31136]),
    (17, 7, [32785, 31275, 32789, 31279]),
    (18, 9, [33444, 31313, 33452, 31324]),
    (20, 6, [33586, 31895, 33602, 31902]),
    (21, 6, [33510, 32360, 33516, 32365]),
    (22, 5, [33916, 31474, 33926, 31480]),
];
// Pinned donor doNotTeleport, lines 48-58, with only temple admission enabled.
const REFUSAL: &str =
    "Try to move more to the center of a temple to use the spiritual energy for a teleport.";

fn tile(at: MovementLocalPosition) -> Option<TilePos> {
    Some(TilePos {
        x: u16::try_from(at.x).ok()?,
        y: u16::try_from(at.y).ok()?,
        floor: i8::try_from(at.floor.checked_neg()?).ok()?,
    })
}

// Prevent periodic captures of the old position between the durable write and its live install.
// A travel whose outcome is not proven keeps its record, including when the operation is
// cancelled, until movement, capture or resume settles it (the Dawnport departure pattern).
#[derive(Default)]
pub(super) struct GuildStoneMoves {
    moving: Mutex<HashSet<GameSessionId>>,
    pending: Mutex<HashMap<GameSessionId, PendingStone>>,
    #[cfg(test)]
    pub(super) lose_outcome: std::sync::atomic::AtomicBool,
    #[cfg(test)]
    pub(super) busy_lookup: std::sync::atomic::AtomicBool,
}

#[derive(Clone, Copy)]
struct PendingStone {
    movement: StoneMove,
    placed: FinalLastPosition,
}

impl GuildStoneMoves {
    pub(super) fn held(&self, session: GameSessionId) -> bool {
        self.moving
            .lock()
            .map_or(true, |moving| moving.contains(&session))
            || self
                .pending
                .lock()
                .map_or(true, |pending| pending.contains_key(&session))
    }

    pub(super) fn forget(&self, session: GameSessionId) {
        if let Ok(mut pending) = self.pending.lock() {
            pending.remove(&session);
        }
    }

    fn start(&self, session: GameSessionId, resume: bool) -> Option<MoveHold<'_>> {
        if !resume && self.pending.lock().ok()?.contains_key(&session) {
            return None;
        }
        self.moving.lock().ok()?.insert(session).then(|| MoveHold {
            moves: self,
            session,
        })
    }
}

struct MoveHold<'a> {
    moves: &'a GuildStoneMoves,
    session: GameSessionId,
}

impl Drop for MoveHold<'_> {
    fn drop(&mut self) {
        if let Ok(mut moving) = self.moves.moving.lock() {
            moving.remove(&self.session);
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct StoneMove {
    pub actor: ExactActorRef,
    pub fence: CurrentCharacterItemFence,
    pub command: CommandRef,
    pub expected: MovementPositionSnapshot,
    pub destination: MovementLocalPosition,
    pub travel: GuildStoneTravel,
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn refuse_stone(&self, session: GameSessionId) -> UseDisposition {
        self.states.chat.push_quest_feedback(session, REFUSAL);
        UseDisposition::NotPossible
    }

    // The carried-item caller already holds the spell lane and proved the exact item.
    pub(super) async fn use_adventurers_stone(
        &self,
        actor: ExactActorRef,
        command: connection::UseCommand,
        fence: CurrentCharacterItemFence,
        item: [u8; 16],
    ) -> Result<UseDisposition, UseDisposition> {
        let session = command.game_session_id;
        let map = self
            .bundle_map()
            .ok_or_else(|| self.refuse_stone(session))?;
        if !matches!(
            fence.runtime_scope,
            crate::foundation::RuntimeScopeRefV1::Channel { .. }
        ) || !self.refresh_pvp_locks_for_use(actor, session).await
        {
            return Err(self.refuse_stone(session));
        }
        let fight = self.combat_lock_fact(actor, session).await;
        let (expected, town) = {
            let (runtime, states) =
                super::lock_runtime_and_spell_states(&self.runtime, &self.states.spell_states)
                    .await;
            let expected = runtime
                .read_actor_position(actor)
                .map_err(|_| UseDisposition::Rejected)?;
            let at = expected.position();
            let source = tile(at).ok_or_else(|| self.refuse_stone(session))?;
            let zones = self.movement_cells().spell_tiles().lookup(
                self.movement_cells().scope(),
                crate::content::LogicalCell {
                    x: at.x,
                    y: at.y,
                    z: i32::from(at.floor),
                },
            );
            let town = TEMPLES
                .iter()
                .find_map(|&(town, floor, [left, top, right, bottom])| {
                    (floor == at.floor
                        && (left..=right).contains(&at.x)
                        && (top..=bottom).contains(&at.y))
                    .then_some(town)
                });
            if fight.pve_in_fight_until.is_some()
                || super::pvp_live::logout_blocked(&states, actor, session, self.owner_now())
                || super::pvp_live::pz_blocked(&states, actor, session, self.owner_now())
                || map.facts.house_tile(source)
                || !zones.is_ok_and(|zone| zone.flags().protection_zone)
            {
                return Err(self.refuse_stone(session));
            }
            let town = town
                .filter(|town| {
                    map.overlay
                        .base()
                        .subareas
                        .town(*town)
                        .is_some_and(|area| area.temple.is_some())
                })
                .ok_or_else(|| self.refuse_stone(session))?;
            (expected, town)
        };
        let id = CommandId::new(command.command_id).map_err(|_| UseDisposition::Rejected)?;
        if self
            .commit_stone_move(
                map,
                StoneMove {
                    actor,
                    fence,
                    command: CommandRef::new(session, id),
                    expected,
                    destination: ARRIVAL,
                    travel: GuildStoneTravel::Enter { item, town },
                },
            )
            .await
            .is_none()
        {
            // An unresolved travel keeps its pending record: the USE still terminalises
            // here, so a reconnect stays resumable, and the join or the next movement
            // installs the committed landing before any capture.
            if super::pending_holder_busy() || self.states.guild_stone_moves.held(session) {
                return Err(UseDisposition::Rejected);
            }
            return Err(self.refuse_stone(session));
        }
        Ok(UseDisposition::Committed)
    }

    pub(super) async fn commit_stone_move(
        &self,
        map: &crate::map::boot::BundleMap,
        movement: StoneMove,
    ) -> Option<MovementPositionSnapshot> {
        self.run_stone_move(map, movement, None).await
    }

    /// Movement, capture and resume finish a travel whose commit outcome stayed unknown
    /// before they can overwrite its saved landing.
    pub(super) async fn resume_guild_stone_move(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> bool {
        let pending = match self.states.guild_stone_moves.pending.lock() {
            Ok(pending) => pending.get(&session).copied(),
            Err(_) => return false,
        };
        let Some(pending) = pending else {
            return true;
        };
        if pending.movement.actor != actor || self.states.spell_states.lock().await.is_dead(actor) {
            // A new actor restores the durable landing through first entry; death's respawn
            // owns placement.
            self.states.guild_stone_moves.forget(session);
            return true;
        }
        let Some(_permit) = self.optional_spell_lane_permit().await else {
            return false;
        };
        let Some(map) = self.bundle_map() else {
            return false;
        };
        let Ok((current, _)) = super::FreshAdmissionStore::from_root(self.root.clone())
            .current_session_at(session)
            .await
        else {
            return false;
        };
        let Some(fresh) = super::item_fence_of(current) else {
            return false;
        };
        // Same-session recovery may advance only the connection, as for a Dawnport departure.
        let mut movement = pending.movement;
        movement.fence.connection_generation = fresh.connection_generation;
        if movement.fence != fresh {
            return false;
        }
        self.run_stone_move(map, movement, Some(pending.placed))
            .await
            .is_some()
    }

    async fn run_stone_move(
        &self,
        map: &crate::map::boot::BundleMap,
        movement: StoneMove,
        stored: Option<FinalLastPosition>,
    ) -> Option<MovementPositionSnapshot> {
        let StoneMove {
            actor,
            fence,
            command,
            expected,
            destination,
            travel,
        } = movement;
        let session = command.game_session_id();
        let closed = crate::map::floor::BundleDoors(&map.facts);
        let _hold = self
            .states
            .guild_stone_moves
            .start(session, stored.is_some())?;
        // Travel advances the quest and Character root together. It follows the
        // same spell lane then Character revision order as other quest callbacks.
        let mut revision = self.revision_sequencer.acquire(fence.character_id).await;
        let (proof, placed, from) = {
            let (runtime, states) =
                super::lock_runtime_and_spell_states(&self.runtime, &self.states.spell_states)
                    .await;
            let state = states.get(&runtime, actor, session)?;
            let lease = runtime.bound_attacker_lease(actor, session).ok()?;
            if runtime.binding().runtime_scope() != fence.runtime_scope
                || runtime.binding().scope_generation() != fence.scope_ownership_generation
                || lease.character_id().as_bytes() != fence.character_id.as_bytes()
                || lease.generation() != fence.character_lease_generation
                || states.is_dead(actor)
            {
                return None;
            }
            // A resumed travel installs from the live position; its landing is the stored one.
            let from = match stored {
                Some(_) => runtime.read_actor_position(actor).ok()?,
                None => expected,
            };
            let proof = crate::map::floor::prepare_quest_callback_teleport(
                &runtime,
                self.movement_cells(),
                actor,
                session,
                from,
                destination,
                super::pvp_live::pz_blocked(&states, actor, session, self.owner_now()),
                &closed,
            )
            .ok()?;
            let placed = stored.unwrap_or_else(|| {
                let mut placed = self.placed_record(&runtime, destination);
                placed.record.vitals = state
                    .saved_vitals()
                    .and_then(|(health, mana)| LastVitals::new(health, mana));
                placed.record.rest = Some(state.bed_rest_snapshot(self.owner_now().get()));
                placed
            });
            (proof, placed, from)
        };
        self.states
            .guild_stone_moves
            .pending
            .lock()
            .ok()?
            .insert(session, PendingStone { movement, placed });
        let budget = super::AdmissionRetryBudget::for_command(self.root);
        let attempt = async || {
            self.root
                .commit_guild_stone_travel(
                    self.character,
                    self.holder,
                    fence,
                    command,
                    travel,
                    placed,
                )
                .await
        };
        let result = budget.retry_command_guard(attempt).await;
        #[cfg(test)]
        let busy_lookup = self
            .states
            .guild_stone_moves
            .busy_lookup
            .swap(false, std::sync::atomic::Ordering::SeqCst);
        #[cfg(test)]
        let result = if busy_lookup && stored.is_none() {
            result.and(Err(
                crate::durability::DurabilityError::CommitOutcomeUnknown,
            ))
        } else {
            result
        };
        let lost = matches!(
            result,
            Err(crate::durability::DurabilityError::CommitOutcomeUnknown)
        );
        let result = if lost {
            // Resolve the same command and captured landing through its immutable receipt.
            budget.retry_command_guard(attempt).await
        } else {
            result
        };
        #[cfg(test)]
        let result = if busy_lookup {
            // The commit happened, its outcome was lost and the lookup, or the resume, found
            // the holder busy.
            result.and(Err(crate::durability::DurabilityError::HolderBusy(
                crate::durability::HolderBusy::for_test(),
            )))
        } else {
            result
        };
        #[cfg(test)]
        let result = if self
            .states
            .guild_stone_moves
            .lose_outcome
            .swap(false, std::sync::atomic::Ordering::SeqCst)
        {
            // The commit happened, but its outcome and the receipt lookup were both lost.
            result.and(Err(
                crate::durability::DurabilityError::CommitOutcomeUnknown,
            ))
        } else {
            result
        };
        revision.observe_endgame_progression();
        if let Err(error) = result {
            // A busy checkout issued nothing, but an earlier attempt of this travel may have
            // committed: its outcome was lost, or this is the resume of such a travel.
            let unproven = lost || stored.is_some();
            let busy = super::checkout_outcome(&error);
            // Only a proven refusal or an unstarted travel releases the record; an unknown
            // outcome keeps it, so the committed landing is installed before any capture.
            if (busy.is_some() && !unproven)
                || matches!(error, crate::durability::DurabilityError::CommitRejected)
            {
                self.states.guild_stone_moves.forget(session);
            }
            // A resumed travel keeps its own retry; both fresh travels report a busy holder.
            // Running a lost travel again would read the origin it already consumed.
            if !lost
                && (stored.is_none() || matches!(travel, GuildStoneTravel::Enter { .. }))
                && let Some(busy) = busy
            {
                super::park_command(busy);
            }
            return None;
        }
        let mut runtime = self.runtime.lock().await;
        let arrival = runtime.commit_source_step(proof).ok()?;
        self.states.guild_stone_moves.forget(session);
        let _ = map.facts.emit_movement_effect(
            tile(from.position())?,
            super::character_home_town::TELEPORT_EFFECT,
        );
        let _ = map.facts.emit_movement_effect(
            tile(destination)?,
            super::character_home_town::TELEPORT_EFFECT,
        );
        Some(arrival)
    }
}
