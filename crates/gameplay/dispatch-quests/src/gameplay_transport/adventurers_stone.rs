//! Carried Adventurer's Stone admission and its paired Guild return.

use crate::durability::character_last_position::{FinalLastPosition, LastVitals};
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::quest_state::adventurers_stone::GuildStoneTravel;
use crate::foundation::MovementPositionSnapshot;
use crate::foundation::{
    CommandId, CommandRef, ExactActorRef, GameSessionId, MovementLocalPosition,
};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use crate::map::overlay::TilePos;
use crate::map::view::MapFacts;
use oteryn_gameplay_dispatch_core::gameplay_transport::adventurers_stone::PendingStone;
use oteryn_gameplay_dispatch_core::gameplay_transport::adventurers_stone::{StoneMove, TRAVEL};
use oteryn_protocol_oteryn::world_object::UseDisposition;

// Crystal 201189f8 data-global/scripts/actions/adventurers_guild/adventurers_stone.lua:5-22,96.
// Tibia Fandom, Adventurer's Stone: use from a city temple. Depot use is disabled.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AdventurersStoneContent {
    #[serde(rename = "source")]
    pub _source: &'static str,
    pub arrival: (i32, i32, i16),
    pub temples: [(u32, i16, [i32; 4]); 17],
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static STONE: std::sync::LazyLock<AdventurersStoneContent> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../content/movement/adventurers-stone.json"
    ))
    .expect("invalid adventurers stone content")
});

#[test]
pub fn adventurers_stone_content_invariants() {
    assert_eq!(STONE.temples.len(), 17);
    assert!(STONE.temples.windows(2).all(|w| w[0].0 < w[1].0));
}

/// Crystal `CONST_ME_POFF`, shown where the stone refuses (adventurers_stone.lua:56-58).
const REFUSED_EFFECT: u16 = 3;

pub fn tile(at: MovementLocalPosition) -> Option<TilePos> {
    Some(TilePos {
        x: u16::try_from(at.x).ok()?,
        y: u16::try_from(at.y).ok()?,
        floor: i8::try_from(at.floor.checked_neg()?).ok()?,
    })
}

/// Every end of a travel that leaves the player where they stand names its stage.
pub fn report_stone_move(stage: &'static str, cause: &str) {
    oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(&format!(
        "event=guild_stone_move_unfinished stage={stage} cause={cause}"
    ));
}

pub fn movement_cause(error: &crate::movement::MovementError) -> &'static str {
    match error {
        crate::movement::MovementError::Blocked => "blocked",
        _ => "refused",
    }
}

pub fn unfinished<T>(stage: &'static str, cause: &str) -> Option<T> {
    report_stone_move(stage, cause);
    None
}

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    pub fn refuse_stone(&self, session: GameSessionId) -> UseDisposition {
        self.states
            .chat
            .push_quest_feedback(session, TRAVEL.refusal);
        UseDisposition::NotPossible
    }

    // The carried-item caller already holds the spell lane and proved the exact item.
    pub async fn use_adventurers_stone(
        &self,
        actor: ExactActorRef,
        command: oteryn_gameplay_dispatch_core::gameplay_transport::connection::UseCommand,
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
        ) || !self.host.refresh_pvp_locks_for_use(actor, session).await
        {
            return Err(self.refuse_stone(session));
        }
        let fight = self.host.combat_lock_fact(actor, session).await;
        let (expected, town) = {
            let (runtime, states) =
                oteryn_gameplay_dispatch_core::gameplay_transport::lock_runtime_and_spell_states(
                    &self.runtime,
                    &self.states.spell_states,
                )
                .await;
            let expected = runtime
                .read_actor_position(actor)
                .map_err(|_| UseDisposition::Rejected)?;
            let at = expected.position();
            let source = tile(at).ok_or_else(|| self.refuse_stone(session))?;
            let refuse = || {
                // Hidden staff leave no trace.
                let ghost = runtime.actor_staff_visibility(actor);
                if !ghost.is_ok_and(|(ghost, _, _)| ghost) {
                    let _ = map.facts.emit_movement_effect(source, REFUSED_EFFECT);
                }
                self.refuse_stone(session)
            };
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
                || oteryn_gameplay_dispatch_core::gameplay_transport::pvp_live::locks::logout_blocked(&states, actor, session, self.owner_now())
                || oteryn_gameplay_dispatch_core::gameplay_transport::pvp_live::locks::pz_blocked(&states, actor, session, self.owner_now())
                || map.facts.house_tile(source)
                || !zones.is_ok_and(|zone| zone.flags().protection_zone)
            {
                return Err(refuse());
            }
            let town = town
                .filter(|town| {
                    map.overlay
                        .base()
                        .subareas
                        .town(*town)
                        .is_some_and(|area| area.temple.is_some())
                })
                .ok_or_else(refuse)?;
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
            if oteryn_gameplay_dispatch_core::gameplay_transport::pending_holder_busy()
                || self.states.guild_stone_moves.held(session)
            {
                return Err(UseDisposition::Rejected);
            }
            return Err(self.refuse_stone(session));
        }
        Ok(UseDisposition::Committed)
    }
}

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    pub async fn commit_stone_move(
        &self,
        map: &crate::map::boot::BundleMap,
        movement: StoneMove,
    ) -> Option<MovementPositionSnapshot> {
        self.run_stone_move(map, movement, None).await
    }

    /// Movement, capture and resume finish a travel whose commit outcome stayed unknown
    /// before they can overwrite its saved landing.
    pub async fn resume_guild_stone_move(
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
        let Some(_permit) = self.host.optional_spell_lane_permit().await else {
            return false;
        };
        let Some(map) = self.bundle_map() else {
            return false;
        };
        let Ok((current, _)) =
            crate::durability::fresh_admission::FreshAdmissionStore::from_root(self.root.clone())
                .current_session_at(session)
                .await
        else {
            return false;
        };
        let Some(fresh) = oteryn_gameplay_dispatch_core::gameplay_transport::item_fence_of(current)
        else {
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

    pub async fn run_stone_move(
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
                oteryn_gameplay_dispatch_core::gameplay_transport::lock_runtime_and_spell_states(
                    &self.runtime,
                    &self.states.spell_states,
                )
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
                oteryn_gameplay_dispatch_core::gameplay_transport::pvp_live::locks::pz_blocked(
                    &states,
                    actor,
                    session,
                    self.owner_now(),
                ),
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
        let budget =
            oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget::for_command(
                self.root,
            );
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
        #[cfg(any(test, feature = "test-support"))]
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
        #[cfg(any(test, feature = "test-support"))]
        let busy_lookup = self
            .states
            .guild_stone_moves
            .busy_lookup
            .swap(false, std::sync::atomic::Ordering::SeqCst);
        #[cfg(any(test, feature = "test-support"))]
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
        #[cfg(any(test, feature = "test-support"))]
        let result = if busy_lookup {
            // The commit happened, its outcome was lost and the lookup, or the resume, found
            // the holder busy.
            result.and(Err(crate::durability::DurabilityError::HolderBusy(
                crate::durability::HolderBusy::for_test(),
            )))
        } else {
            result
        };
        #[cfg(any(test, feature = "test-support"))]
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
            let busy = oteryn_gameplay_dispatch_core::gameplay_transport::checkout_outcome(&error);
            report_stone_move(
                "commit",
                oteryn_gameplay_dispatch_core::gameplay_transport::logout::durability_failure_kind(
                    &error,
                ),
            );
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
                oteryn_gameplay_dispatch_core::gameplay_transport::park_command(busy);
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
            oteryn_gameplay_dispatch_core::gameplay_transport::character_home_town::TELEPORT_EFFECT,
        );
        let _ = map.facts.emit_movement_effect(
            tile(destination)?,
            oteryn_gameplay_dispatch_core::gameplay_transport::character_home_town::TELEPORT_EFFECT,
        );
        Some(arrival)
    }
}
