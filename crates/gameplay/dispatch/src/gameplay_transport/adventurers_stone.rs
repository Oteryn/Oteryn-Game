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
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct AdventurersStoneContent {
    #[serde(rename = "source")]
    _source: &'static str,
    arrival: (i32, i32, i16),
    temples: [(u32, i16, [i32; 4]); 17],
}
// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
static STONE: std::sync::LazyLock<AdventurersStoneContent> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../content/movement/adventurers-stone.json"
    ))
    .expect("invalid adventurers stone content")
});

#[test]
fn adventurers_stone_content_invariants() {
    assert_eq!(STONE.temples.len(), 17);
    assert!(STONE.temples.windows(2).all(|w| w[0].0 < w[1].0));
}

// Pinned donor doNotTeleport, lines 48-58, with only temple admission enabled.

fn tile(at: MovementLocalPosition) -> Option<TilePos> {
    Some(TilePos {
        x: u16::try_from(at.x).ok()?,
        y: u16::try_from(at.y).ok()?,
        floor: i8::try_from(at.floor.checked_neg()?).ok()?,
    })
}

/// Every end of a travel that leaves the player where they stand names its stage.
pub(super) fn report_stone_move(stage: &'static str, cause: &str) {
    super::operator_event(&format!(
        "event=guild_stone_move_unfinished stage={stage} cause={cause}"
    ));
}

fn movement_cause(error: &crate::movement::MovementError) -> &'static str {
    match error {
        crate::movement::MovementError::Blocked => "blocked",
        _ => "refused",
    }
}

fn unfinished<T>(stage: &'static str, cause: &str) -> Option<T> {
    report_stone_move(stage, cause);
    None
}

// Prevent periodic captures of the old position between the durable write and its live install.
// A travel whose outcome is not proven keeps its record, including when the operation is
// cancelled, until movement, capture or resume settles it (the Dawnport departure pattern).
#[derive(Default)]
pub(super) struct GuildStoneMoves {
    moving: Mutex<HashSet<GameSessionId>>,
    pending: Mutex<HashMap<GameSessionId, PendingStone>>,
    // Since when a Guild exit runs again because it could not move its player.
    exits: Mutex<HashMap<GameSessionId, tokio::time::Instant>>,
    #[cfg(test)]
    pub(super) lose_outcome: std::sync::atomic::AtomicBool,
    #[cfg(test)]
    pub(super) busy_lookup: std::sync::atomic::AtomicBool,
    #[cfg(test)]
    pub(super) reject_once: std::sync::atomic::AtomicBool,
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

    /// Whether the exit of this session may run once more. The time counts from its first
    /// failed run, so an exit that can never finish does not hold the player's other work.
    pub(super) fn exit_may_run_again(&self, session: GameSessionId) -> bool {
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

    pub(super) fn exit_is_over(&self, session: GameSessionId) {
        if let Ok(mut exits) = self.exits.lock() {
            exits.remove(&session);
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
        self.states
            .chat
            .push_quest_feedback(session, TRAVEL.refusal);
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
            let town =
                STONE
                    .temples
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
                    destination: MovementLocalPosition {
                        x: STONE.arrival.0,
                        y: STONE.arrival.1,
                        floor: STONE.arrival.2,
                    },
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
            .start(session, stored.is_some())
            .or_else(|| unfinished("start", "travel_running"))?;
        // Travel advances the quest and Character root together. It follows the
        // same spell lane then Character revision order as other quest callbacks.
        let mut revision = self.revision_sequencer.acquire(fence.character_id).await;
        let (proof, placed, from) = {
            let (runtime, states) =
                super::lock_runtime_and_spell_states(&self.runtime, &self.states.spell_states)
                    .await;
            let state = states
                .get(&runtime, actor, session)
                .or_else(|| unfinished("actor", "no_spell_state"))?;
            let lease = runtime
                .bound_attacker_lease(actor, session)
                .ok()
                .or_else(|| unfinished("actor", "no_lease"))?;
            if runtime.binding().runtime_scope() != fence.runtime_scope
                || runtime.binding().scope_generation() != fence.scope_ownership_generation
                || lease.character_id().as_bytes() != fence.character_id.as_bytes()
                || lease.generation() != fence.character_lease_generation
                || states.is_dead(actor)
            {
                return unfinished("actor", "changed");
            }
            // A resumed travel installs from the live position; its landing is the stored one.
            let from = match stored {
                Some(_) => runtime
                    .read_actor_position(actor)
                    .ok()
                    .or_else(|| unfinished("actor", "no_position"))?,
                None => expected,
            };
            // Crystal 201189f8 src/game/game.cpp:3275 `internalTeleport` uses `FLAG_NOLIMIT`:
            // another creature on the temple tile does not refuse the landing.
            let proof = crate::map::floor::prepare_quest_step_refusal(
                &runtime,
                self.movement_cells(),
                actor,
                session,
                from,
                destination,
                super::pvp_live::pz_blocked(&states, actor, session, self.owner_now()),
                &closed,
            )
            .inspect_err(|error| report_stone_move("landing", movement_cause(error)))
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
        #[cfg(test)]
        if self
            .states
            .guild_stone_moves
            .reject_once
            .swap(false, std::sync::atomic::Ordering::SeqCst)
        {
            // The store refused this run and kept nothing of it.
            self.states.guild_stone_moves.forget(session);
            return unfinished("commit", "test_rejected");
        }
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
            report_stone_move("commit", super::logout::durability_failure_kind(&error));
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
        let arrival = runtime
            .commit_source_step(proof)
            .ok()
            .or_else(|| unfinished("install", "refused"))?;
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

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct TravelContent {
    refusal: &'static str,
    exit_seconds: u64,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
static TRAVEL: std::sync::LazyLock<TravelContent> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../content/movement/stone-travel.json"
    ))
    .expect("invalid movement/stone-travel content")
});

#[test]
fn load_travel_content() {
    assert!(!TRAVEL.refusal.is_empty() && TRAVEL.exit_seconds > 0);
}
