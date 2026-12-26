//! SV15 command owner. The client requests transitions; only the current carrier's
//! committed lethal projection can open the next pit. Commands take the spell
//! lane before the gate. Polls use a short gate check after reading durable state.

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Backpack {
    source_id: u16,
}

// A malformed embedded record is a build defect.
#[allow(clippy::expect_used)]
static BACKPACK: std::sync::LazyLock<Backpack> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../content/items/cast-backpack.json"
    ))
    .expect("invalid embedded items/cast-backpack.json")
});

#[cfg(test)]
#[test]
fn loads_backpack() {
    assert!(BACKPACK.source_id > 0);
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ArenaAccess {
    entrance_floor: i16,
    entrance_x: [i32; 2],
    entrance_y: [i32; 2],
    pit_floor: i16,
    pit_radius: u32,
    reward_x: u32,
    reward_y: u32,
    summon_y: i32,
    award_category: u8,
    award: String,
}

// A malformed embedded record is a build defect.
#[allow(clippy::expect_used)]
static ARENA: std::sync::LazyLock<ArenaAccess> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../content/encounters/arenas/svargrond-access.json"
    ))
    .expect("invalid embedded encounters/arenas/svargrond-access.json")
});

#[cfg(test)]
#[test]
fn loads_arena() {
    assert!(
        ARENA.entrance_x[0] <= ARENA.entrance_x[1]
            && ARENA.entrance_y[0] <= ARENA.entrance_y[1]
            && ARENA.award.matches("{}").count() == 1
    );
}

use super::{ComposedFreshAdmission, connection::AdmittedSession};
use crate::durability::arena_match::{self as durable, MatchState, MatchTransition, donor};
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::foundation::{
    ChannelRuntimeV1, CommandId, CommandRef, ExactActorRef, GameSessionId, MovementLocalPosition,
};
use crate::map::facts::ArenaPillarProjection as PillarProjection;
use oteryn_protocol_oteryn::arena::{self as wire, ArenaAction as A, ArenaDisposition as D};
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

impl super::quest_admission::QuestSession {
    pub(super) fn publish_arena_journal(&mut self, action: A, result: &wire::ArenaResult) {
        let paid_rank = if action == A::Enter && result.disposition == D::Applied {
            result.state.active_rank
        } else {
            0
        };
        self.publish_arena_progress(paid_rank, result.state.completed_rank);
    }

    fn publish_arena_progress(&mut self, paid_rank: u8, completed_rank: u8) {
        if self
            .copy
            .as_mut()
            .is_some_and(|copy| copy.observe_arena_journal(paid_rank, completed_rank))
        {
            if let Some(version) = self.version.checked_add(1) {
                self.version = version;
            } else {
                self.copy = None;
            }
        }
    }
}

#[path = "arena_match/death_poll.rs"]
mod death_poll;
#[path = "arena_match/departure_poll.rs"]
mod departure_poll;
#[path = "arena_match/pillar.rs"]
mod pillar;
#[path = "arena_match/pit_exit.rs"]
mod pit_exit;
#[path = "arena_match/pit_reset.rs"]
mod pit_reset;
#[path = "arena_match/portal_step.rs"]
mod portal_step;
#[path = "arena_match/prize_chest.rs"]
mod prize_chest;
#[path = "arena_match/timeout_poll.rs"]
mod timeout_poll;
#[cfg(test)]
pub(in crate::gameplay_transport) use death_poll::ARENA_POLL_READ_BARRIER;
#[cfg(test)]
pub(in crate::gameplay_transport) use pit_reset::ARENA_ITEM_RESET_BARRIER;
#[cfg(test)]
pub(in crate::gameplay_transport) use portal_step::ARENA_PORTAL_COMMIT_BARRIER;

macro_rules! authority_methods {
    () => {
        fn arena_match_command(
            &self,
            _admitted: $crate::gameplay_transport::connection::AdmittedSession,
            _id: u64,
            _payload: &[u8],
        ) -> impl std::future::Future<Output = Option<Vec<u8>>> {
            async { None }
        }
    };
}
pub(super) use authority_methods;
macro_rules! composed_methods {
    () => {
        async fn arena_match_command(
            &self,
            admitted: $crate::gameplay_transport::connection::AdmittedSession,
            id: u64,
            payload: &[u8],
        ) -> Option<Vec<u8>> {
            // The command may write a lease whose answer is lost: poll again.
            self.states.arena_matches.wake_poll();
            let outcome = self.arena_match_wire(admitted, id, payload).await;
            self.states.arena_matches.wake_poll();
            outcome
        }
    };
}
pub(super) use composed_methods;

struct ArenaCaller {
    actor: ExactActorRef,
    supplied: crate::durability::item_transfer::CurrentCharacterItemFence,
    world: crate::foundation::WorldId,
    channel: crate::foundation::ChannelId,
}

struct ArenaGroundBusy;

#[derive(Default)]
pub(in crate::gameplay_transport) struct Matches {
    command: tokio::sync::Mutex<()>,
    live: Mutex<HashMap<GameSessionId, LiveMatch>>,
    victory_poll: Mutex<Option<(u64, u64)>>,
    relocation_cursor: Mutex<Option<crate::domain::CharacterId>>,
    /// The sessions of the last poll that found no lease, and when it read.
    quiet: Mutex<Option<(Vec<GameSessionId>, std::time::Instant)>>,
    #[cfg(test)]
    fixture_pit_ms: std::sync::atomic::AtomicU64,
}
impl Matches {
    /// An arena without a fight is read again after this, or at once when a
    /// session arrives or leaves or an arena command runs.
    const QUIET_POLL: std::time::Duration = std::time::Duration::from_secs(10);

    pub(in crate::gameplay_transport) fn wake_poll(&self) {
        if let Ok(mut quiet) = self.quiet.lock() {
            *quiet = None;
        }
    }

    /// Whether the last poll still answers for these sessions.
    fn poll_is_quiet(&self, positioned: &[GameSessionId]) -> bool {
        self.live.lock().is_ok_and(|live| live.is_empty())
            && self.quiet.lock().is_ok_and(|quiet| {
                quiet.as_ref().is_some_and(|(sessions, read)| {
                    sessions == positioned && read.elapsed() < Self::QUIET_POLL
                })
            })
    }
    fn pit_millis(&self) -> i64 {
        #[cfg(test)]
        {
            let fixture = self
                .fixture_pit_ms
                .load(std::sync::atomic::Ordering::Relaxed);
            if let Ok(millis) = i64::try_from(fixture)
                && (1..=i64::from(donor::PIT_SECONDS) * 1000).contains(&millis)
            {
                return millis;
            }
        }
        i64::from(donor::PIT_SECONDS) * 1000
    }
}

#[derive(Clone)]
struct LiveMatch {
    actor: ExactActorRef,
    opponent: Option<ExactActorRef>,
    state: MatchState,
    deadline: Instant,
}

fn position(point: (i32, i32, i16)) -> MovementLocalPosition {
    MovementLocalPosition {
        x: point.0,
        y: point.1,
        floor: point.2,
    }
}
fn center(pit: u8) -> Option<MovementLocalPosition> {
    let (x, y) = *donor::CENTERS.get(usize::from(pit.checked_sub(1)?))?;
    Some(position((x, y, ARENA.pit_floor)))
}
fn opponent(rank: u8, pit: u8) -> Option<String> {
    Some(format!(
        "oteryn:creature.{}",
        donor::OPPONENTS
            .get(usize::from(rank.checked_sub(1)?))?
            .get(usize::from(pit.checked_sub(1)?))?
    ))
}
#[cfg(test)]
pub(super) fn entrance_minimum() -> MovementLocalPosition {
    MovementLocalPosition {
        x: ARENA.entrance_x[0],
        y: ARENA.entrance_y[0],
        floor: ARENA.entrance_floor,
    }
}

pub(super) fn at_entrance(at: MovementLocalPosition) -> bool {
    at.floor == ARENA.entrance_floor
        && (ARENA.entrance_x[0]..=ARENA.entrance_x[1]).contains(&at.x)
        && (ARENA.entrance_y[0]..=ARENA.entrance_y[1]).contains(&at.y)
}
fn in_pit(at: MovementLocalPosition, pit: u8) -> bool {
    center(pit).is_some_and(|c| {
        at.floor == c.floor
            && at.x.abs_diff(c.x) <= ARENA.pit_radius
            && at.y.abs_diff(c.y) <= ARENA.pit_radius
    })
}
pub(super) fn walkable(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    runtime: &ChannelRuntimeV1,
    at: MovementLocalPosition,
) -> bool {
    use crate::content::{CollisionClass, LogicalCell};
    let cell = LogicalCell {
        x: at.x,
        y: at.y,
        z: i32::from(at.floor),
    };
    let cells = owner.movement_cells();
    cells.scope().generation_digest == runtime.content_pin().server_artifact_digest()
        && cells.index().lookup(cells.scope(), cell) == Ok(CollisionClass::Walkable)
        && (at != position(donor::KICK)
            || owner
                .bundle_map()
                .is_none_or(|map| bundle_landing_clear(owner, runtime, map, at)))
        && owner
            .door
            .try_lock()
            .is_ok_and(|doors| !doors.blocking_cells().contains(&cell))
}

fn bundle_landing_clear(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    runtime: &ChannelRuntimeV1,
    map: &crate::map::boot::BundleMap,
    at: MovementLocalPosition,
) -> bool {
    use crate::map::{overlay::TilePos, view::MapFacts};
    use oteryn_protocol_oteryn::world_map::MapDefinition;

    if map.overlay.runtime_scope() != runtime.binding().runtime_scope() {
        return false;
    }
    let (Ok(x), Ok(y), Some(floor)) = (
        u16::try_from(at.x),
        u16::try_from(at.y),
        i8::try_from(at.floor).ok().and_then(i8::checked_neg),
    ) else {
        return false;
    };
    // Movement callback items sit above the bundle's collision index.
    map.facts
        .movement_items(TilePos { x, y, floor })
        .iter()
        .all(|entry| {
            let MapDefinition::Item(reference) = entry.facts.definition else {
                return false;
            };
            let policy = super::item_ref_admission::pinned_index(runtime, owner.active_generation)
                .and_then(|index| index.definition_at(reference))
                .and_then(|(key, revision)| {
                    owner
                        .active_generation?
                        .native_gameplay()?
                        .item_policy(key, revision)
                });
            policy.is_some_and(|policy| policy.record().attributes.blocks_movement == Some(false))
        })
}

fn admits(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    runtime: &ChannelRuntimeV1,
    at: MovementLocalPosition,
) -> bool {
    walkable(owner, runtime, at) && runtime.native_summon_cell_free(at)
}

fn credited_victory(
    runtime: &mut ChannelRuntimeV1,
    opponent: ExactActorRef,
    character: &[u8; 16],
) -> Option<crate::foundation::CreatureDeathOccurrenceKey> {
    let death = runtime.borrow_combat_death();
    let (key, _) = death.projected_death(opponent).ok()?;
    death
        .top_damage_character(opponent)
        .ok()?
        .filter(|winner| winner.as_bytes() == character)
        .map(|_| key)
}

#[cfg(test)]
pub(in crate::gameplay_transport) fn pit_exit_open(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    session: GameSessionId,
) -> bool {
    owner.states.arena_matches.live.lock().is_ok_and(|matches| {
        matches
            .get(&session)
            .is_some_and(|live| live.state.phase == 2)
    })
}

#[cfg(test)]
pub(in crate::gameplay_transport) fn expire_pit(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    session: GameSessionId,
) {
    if let Ok(mut matches) = owner.states.arena_matches.live.lock()
        && let Some(live) = matches.get_mut(&session)
    {
        live.deadline = Instant::now();
    }
}

/// Registered on the existing creature-owner cadence. A silent player cannot keep
/// a pit beyond the donor deadline; logout/death/relocation release its opponent.
pub(in crate::gameplay_transport) fn tick(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    runtime: &mut ChannelRuntimeV1,
) {
    if runtime.owner_fence().is_err() {
        return;
    }
    let Ok(mut matches) = owner.states.arena_matches.live.lock() else {
        return;
    };
    matches.retain(|session, live| {
        let present = runtime.player_control_facts(live.actor, *session).is_ok();
        let inside = runtime
            .read_actor_position(live.actor)
            .is_ok_and(|p| in_pit(p.position(), live.state.pit));
        let expired = Instant::now() >= live.deadline;
        let dead = owner
            .states
            .spell_states
            .try_lock()
            .is_ok_and(|states| states.is_dead(live.actor));
        if present && inside && !expired && !dead {
            // The fenced death owner persists phase 2 before publishing it here.
            // Promoting a pending phase 1 would make its next durable poll skip it.
            if live.state.phase == 2 {
                let _ = pillar::project(owner, &live.state, PillarProjection::Victory);
            }
            return true;
        }
        // Retain the run until its fenced native departure reset settles. A
        // failed database pass must not discard the only retry owner.
        if present && !inside && !expired && !dead {
            return true;
        }
        if let Some(opponent) = live.opponent.take() {
            let _ = runtime.remove_arena_opponent(opponent);
        }
        let awaiting_reset = present && expired && !dead;
        if awaiting_reset && inside {
            let kick = position(donor::KICK);
            if !walkable(owner, runtime, kick)
                || !runtime.read_actor_position(live.actor).is_ok_and(|before| {
                    runtime
                        .relocate_arena_player(live.actor, *session, before, kick)
                        .is_ok()
                })
            {
                // Retry from the same deadline and actor on the next native tick.
                return true;
            }
        }
        let _ = pillar::project(owner, &live.state, PillarProjection::Release);
        awaiting_reset
    });
}

impl ComposedFreshAdmission<'_, '_, '_> {
    /// Exercise real database expiry quickly; production always uses donor600s.
    #[cfg(test)]
    pub(in crate::gameplay_transport) fn regression_arena_pit_time(
        &self,
        millis: u64,
    ) -> Option<()> {
        if millis == 0
            || millis > (u64::from(donor::PIT_SECONDS) * 1000)
            || !self.states.arena_matches.live.lock().ok()?.is_empty()
        {
            return None;
        }
        self.states
            .arena_matches
            .fixture_pit_ms
            .store(millis, std::sync::atomic::Ordering::Relaxed);
        Some(())
    }
    pub(in crate::gameplay_transport) async fn arena_match_wire(
        &self,
        admitted: AdmittedSession,
        id: u64,
        payload: &[u8],
    ) -> Option<Vec<u8>> {
        let action = wire::decode_match_request(payload).ok()?;
        if let A::Drome(action) = action {
            return self.drome_command(admitted, id, action, payload).await;
        }
        let actor = admitted.runtime_actor?;
        let supplied = admitted.item_fence?;
        let command = CommandRef::new(admitted.game_session_id, CommandId::new(id).ok()?);
        if !admitted
            .continuity
            .selected_capabilities
            .contains(wire::CAPABILITY_ARENA_V1)
            || supplied.game_session_id != admitted.game_session_id
            || supplied.connection_generation.get() != admitted.continuity.connection_generation
        {
            return None;
        }
        let bytes = self
            .arena_match_native(
                ArenaCaller {
                    actor,
                    supplied,
                    world: admitted.world_id,
                    channel: admitted.channel_id,
                },
                command.into(),
                action,
                payload,
                None,
                None,
            )
            .await?;
        let result = wire::decode_match_result(&bytes).ok()?;
        self.publish_arena_journal(admitted.game_session_id, action, &result);
        if result.state.completed_rank == 3
            && result.state.claimed_masks.iter().all(|mask| mask & 8 != 0)
        {
            self.finish_arena_quest(supplied, command).await?;
        }
        Some(bytes)
    }

    fn publish_arena_journal(&self, session: GameSessionId, action: A, result: &wire::ArenaResult) {
        if let Ok(mut sessions) = self.states.quest_sessions.lock()
            && let Some(entry) = sessions.get_mut(&session)
        {
            entry.publish_arena_journal(action, result);
        }
    }

    fn recover_arena_journal(&self, session: GameSessionId, state: &MatchState) {
        if let Ok(mut sessions) = self.states.quest_sessions.lock()
            && let Some(entry) = sessions.get_mut(&session)
        {
            entry.publish_arena_progress(state.rank, state.completed);
        }
    }

    async fn finish_arena_quest(
        &self,
        supplied: crate::durability::item_transfer::CurrentCharacterItemFence,
        command: CommandRef,
    ) -> Option<()> {
        use crate::durability::quest_state::QuestTransitionOutcome;
        use oteryn_gameplay_quests::quest::{QuestRefusal, arena_completion};
        let fence = self
            .current_quest_fence(command.game_session_id())
            .await
            .ok()??;
        if fence.item_fence() != supplied {
            return None;
        }
        let copy = self
            .root
            .read_character_quest_state(self.character, fence.character_id)
            .await
            .ok()?;
        if copy
            .states()
            .get(arena_completion::QUEST)
            .is_some_and(|state| state.completed)
        {
            return Some(());
        }
        let catalogue = self.quest_catalogue.as_ref()?;
        let mut slot = self.revision_sequencer.acquire(fence.character_id).await;
        let outcome = slot
            .commit_arena_quest_completion(
                self.root,
                self.character,
                self.holder,
                fence,
                command,
                std::sync::Arc::clone(catalogue),
                &self.premium_coordinator,
            )
            .await
            .ok()?;
        drop(slot);
        match outcome {
            QuestTransitionOutcome::Committed(_) | QuestTransitionOutcome::AlreadyCommitted(_) => {
                self.refresh_quest_session(command.game_session_id(), false)
                    .await;
                Some(())
            }
            // Earned trophies remain claimed while a required current admission is absent.
            QuestTransitionOutcome::Refused(QuestRefusal::StageMismatch) => Some(()),
            _ => None,
        }
    }

    async fn arena_match_native(
        &self,
        caller: ArenaCaller,
        cause: durable::MatchCause,
        action: A,
        payload: &[u8],
        expected: Option<crate::foundation::MovementPositionSnapshot>,
        native_permit: Option<&SpellLanePermit>,
    ) -> Option<Vec<u8>> {
        let actor = caller.actor;
        let supplied = caller.supplied;
        let command = cause.command();
        let session = command.game_session_id();
        // Native STEP already holds the spell lane. Arena metadata and pending
        // combat settlement serialize on the same Character revision slot.
        if matches!(cause, durable::MatchCause::Command(_))
            && !matches!(
                self.drain_kill_rewards(session).await,
                super::kill_reward::DrainOutcome::Drained
            )
        {
            return None;
        }
        let owned_permit;
        let permit = if let Some(permit) = native_permit {
            permit
        } else {
            owned_permit = self.optional_spell_lane_permit().await?;
            &owned_permit
        };
        drop(
            arena_command_gate(
                &self.states.arena_matches.command,
                matches!(cause, durable::MatchCause::Step { .. }),
            )
            .await?,
        );
        let mut fence = self.current_quest_fence(session).await.ok()??;
        if fence.item_fence() != supplied {
            return None;
        }
        let mut slot = self.revision_sequencer.acquire(fence.character_id).await;
        fence.expected_character_revision = slot.cursor(self.root, self.character).await.ok()?;
        {
            let mut runtime = self.runtime.lock().await;
            let binding = runtime.binding();
            if binding.world_id() != caller.world
                || binding.channel_id() != Some(caller.channel)
                || binding.runtime_scope() != fence.runtime_scope
                || binding.scope_generation() != fence.scope_ownership_generation
                || runtime.owner_fence().is_err()
                || runtime
                    .player_control_facts(actor, session)
                    .ok()?
                    .control_loss
                    .is_some()
                || !runtime
                    .bound_attacker_lease(actor, session)
                    .is_ok_and(|lease| {
                        lease.character_id().as_bytes() == fence.character_id.as_bytes()
                            && lease.generation() == fence.character_lease_generation
                    })
            {
                return None;
            }
            tick(self, &mut runtime);
            if let Some(expected) = expected
                && (runtime.read_actor_position(actor) != Ok(expected)
                    || !pit_exit::owns_exit(self, actor, session, expected.position()))
            {
                return None;
            }
        }
        let read = self
            .root
            .read_arena_match(self.character, self.holder, fence, cause, payload)
            .await
            .ok()?;
        if let Some(replay) = read.replay {
            return Some(replay);
        }
        // A current Leave can cancel a pending destination without adopting the old run.
        let may_leave_pending = read.relocation_pending && !read.dead && matches!(action, A::Leave);
        if !read.dead
            && read.pit_owned
            && (read.state.rank == 0
                || (read.state.session == *session.as_bytes()
                    && read.state.scope_generation == fence.scope_ownership_generation.get()))
            && self
                .project_arena_match(actor, session, &read.state, read.now_ms, permit, fence)
                .await?
                .is_err()
        {
            if matches!(cause, durable::MatchCause::Step { .. }) {
                return None;
            }
            if !may_leave_pending {
                return wire::encode_match_result(&wire::ArenaResult {
                    disposition: D::Busy,
                    state: read.state.wire(read.now_ms, read.masks),
                })
                .ok();
            }
        }
        let before = read.state;
        let mut victory = None;
        let mut after = before.clone();
        let mut disposition = D::Applied;
        let live = self
            .states
            .arena_matches
            .live
            .lock()
            .ok()?
            .get(&session)
            .cloned();
        let stale = after.rank > 0
            && !may_leave_pending
            && (after.session != *session.as_bytes()
                || after.scope_generation != fence.scope_ownership_generation.get()
                || (read.dead && matches!(after.phase, 1 | 2))
                || (!read.pit_owned && matches!(after.phase, 1 | 2)));
        let expired = matches!(after.phase, 1 | 2) && after.deadline_ms <= read.now_ms;
        if stale && read.relocation_pending && !read.dead {
            disposition = D::Busy;
        } else if stale || expired {
            after = after.idle();
            disposition = if expired { D::TimedOut } else { D::WrongState };
        } else if after.phase == 1
            && let Some(current) = &live
            && let Some(opponent) = current.opponent
        {
            let mut runtime = self.runtime.lock().await;
            victory = credited_victory(&mut runtime, opponent, fence.character_id.as_bytes());
            if victory.is_some() {
                after.phase = 2;
            }
        }
        let mut change = None;
        let mut spawn = None;
        if !expired && !stale {
            match action {
                A::Drome(_) => return None,
                A::Status => {}
                A::Enter if self.runtime.lock().await.is_tibiadrome(actor) => {
                    disposition = D::WrongState;
                }
                A::Enter if after.rank == 0 && after.completed < 3 => {
                    let rank = after.completed + 1;
                    let runtime = self.runtime.lock().await;
                    let at = runtime.read_actor_position(actor).ok()?.position();
                    if !at_entrance(at) {
                        disposition = D::WrongState;
                    } else if !self.arena_pit_ready(&runtime, rank, 1, session) {
                        disposition = D::Busy;
                    } else {
                        after = MatchState {
                            completed: after.completed,
                            entry_revision: fence
                                .expected_character_revision
                                .get()
                                .checked_add(1)?,
                            rank,
                            pit: 1,
                            phase: 1,
                            deadline_ms: read.now_ms + self.states.arena_matches.pit_millis(),
                            session: *session.as_bytes(),
                            scope_generation: fence.scope_ownership_generation.get(),
                            run: durable::identity(command, b"run"),
                        };
                        spawn = Some((rank, 1));
                    }
                }
                A::Enter if after.completed == 3 && after.rank == 0 => {
                    disposition = D::AllChallengesCompleted
                }
                A::Advance if after.phase == 2 => {
                    let runtime = self.runtime.lock().await;
                    if !runtime
                        .read_actor_position(actor)
                        .is_ok_and(|p| in_pit(p.position(), after.pit))
                    {
                        disposition = D::WrongState;
                    } else if usize::from(after.pit) == donor::CENTERS.len()
                        && !walkable(self, &runtime, position(donor::REWARD_ROOM))
                    {
                        disposition = D::ContentUnavailable;
                    } else if usize::from(after.pit) == donor::CENTERS.len() {
                        after.completed = after.rank;
                        after.phase = 3;
                        after.pit = 0;
                        after.deadline_ms = 0;
                    } else if self.arena_pit_ready(&runtime, after.rank, after.pit + 1, session) {
                        after.pit += 1;
                        after.phase = 1;
                        after.deadline_ms = read.now_ms + self.states.arena_matches.pit_millis();
                        spawn = Some((after.rank, after.pit));
                    } else {
                        disposition = D::Busy;
                    }
                }
                A::Leave if after.rank > 0 => {
                    let runtime = self.runtime.lock().await;
                    if walkable(self, &runtime, position(donor::KICK)) {
                        after = after.idle();
                    } else {
                        disposition = D::ContentUnavailable;
                    }
                }
                A::ClaimReward {
                    rank,
                    category,
                    choice,
                } => {
                    let runtime = self.runtime.lock().await;
                    let at = runtime.read_actor_position(actor).ok()?.position();
                    let room = position(donor::REWARD_ROOM);
                    // The prize chests stand one floor below the landing of the winner
                    // (Crystal data-global/startup/tables/chest.lua:2308-2420).
                    if after.phase != 3
                        || !(room.floor..=room.floor + 1).contains(&at.floor)
                        || at.x.abs_diff(room.x) > ARENA.reward_x
                        || at.y.abs_diff(room.y) > ARENA.reward_y
                    {
                        disposition = D::WrongState;
                    } else {
                        drop(runtime);
                        if let Some(request) = self
                            .arena_reward_request(command, rank, category, choice)
                            .await
                        {
                            let native = self.active_generation?.native_gameplay()?;
                            let result = self
                                .root
                                .claim_arena_reward(
                                    self.character,
                                    self.holder,
                                    fence,
                                    request,
                                    rank,
                                    category,
                                    choice,
                                    payload.to_vec(),
                                    &super::item_ref_admission::NativeItemWeights(native)
                                        .with_suspended_imbuements(self, None),
                                )
                                .await;
                            return match result {
                                Ok(bytes) => Some(bytes),
                                Err(error) => {
                                    super::operator_event(&format!(
                                        "arena_reward_failed reason={error:?}"
                                    ));
                                    None
                                }
                            };
                        } else {
                            disposition = D::ContentUnavailable;
                        }
                    }
                }
                _ => disposition = D::WrongState,
            }
        }
        if spawn.is_some() && before.rank == 0 {
            let bag = self
                .root
                .read_character_backpack(self.character, fence.character_id)
                .await
                .ok()?;
            let runtime = self.runtime.lock().await;
            change = super::charm_progression::fee_change(
                self,
                &runtime,
                bag.as_ref(),
                [
                    durable::identity(command, b"change-platinum"),
                    durable::identity(command, b"change-gold"),
                ],
            );
            if change.is_none() {
                after = before.clone();
                disposition = D::ContentUnavailable;
            }
        }
        let response = slot
            .commit_arena_match(
                self.root,
                self.character,
                self.holder,
                fence,
                MatchTransition {
                    cause,
                    native_origin: None,
                    payload: payload.to_vec(),
                    before: before.clone(),
                    after: after.clone(),
                    disposition,
                    change,
                    victory,
                    achievement: (after.completed > before.completed).then(|| {
                        use crate::durability::account_achievement::{
                            AchievementGrantRequest, AchievementSourceEvent,
                        };
                        let key = donor::ACHIEVEMENTS[usize::from(after.completed - 1)];
                        AchievementGrantRequest {
                            achievement_key: key.into(),
                            catalogue: self.achievements.lookup(key),
                            source: AchievementSourceEvent {
                                kind: "oteryn:svargrond-arena".into(),
                                event_id: before.run.to_vec(),
                            },
                        }
                    }),
                },
            )
            .await;
        let bytes = match response {
            Ok(bytes) => bytes,
            Err(error) => {
                super::operator_event(&format!("arena_match_failed reason={error:?}"));
                return None;
            }
        };
        let result = wire::decode_match_result(&bytes).ok()?;
        // The fallback StepIn has no wire caller to publish its result. Publish
        // before relocation acknowledgement removes the match from recovery.
        if matches!(cause, durable::MatchCause::Step { .. }) {
            self.publish_arena_journal(session, action, &result);
        }
        // The fee owner can refuse the proposed entry atomically. Project only
        // the state it committed, never the unpaid proposal.
        after.reconcile_arena_refusal(&before, result.disposition, &result.state);
        if result.disposition != D::Applied
            && !matches!(result.disposition, D::TimedOut)
            && after == before
        {
            return Some(bytes);
        }
        // The committed reply survives a failed projection. The poll retries its relocation.
        if self
            .restore_arena_projection(actor, session, &after, read.now_ms, permit, fence)
            .await
            .is_some()
            && after != before
            && after.phase != 2
        {
            let _ = self
                .root
                .acknowledge_arena_relocation(self.character, self.holder, fence, &after)
                .await;
        }
        Some(bytes)
    }

    fn arena_poll_current(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        fence: CurrentCharacterGameplayFence,
    ) -> bool {
        let Ok(_gate) = self.states.arena_matches.command.try_lock() else {
            return false;
        };
        current_arena_actor(runtime, actor, fence)
            && self
                .states
                .spell_states
                .try_lock()
                .is_ok_and(|states| !states.is_dead(actor))
    }

    async fn restore_arena_projection(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        state: &MatchState,
        now_ms: i64,
        permit: &SpellLanePermit,
        fence: CurrentCharacterGameplayFence,
    ) -> Option<()> {
        self.project_arena_match(actor, session, state, now_ms, permit, fence)
            .await?
            .ok()
    }

    async fn project_arena_match(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        state: &MatchState,
        now_ms: i64,
        permit: &SpellLanePermit,
        fence: CurrentCharacterGameplayFence,
    ) -> Option<Result<(), ArenaGroundBusy>> {
        let existing = self
            .states
            .arena_matches
            .live
            .lock()
            .ok()?
            .get(&session)
            .cloned();
        let reusable = existing.as_ref().is_some_and(|live| {
            live.actor == actor
                && live.state == *state
                && state.projection_remaining_ms(now_ms).is_some()
        });
        let mut runtime = self.runtime.lock().await;
        if !current_arena_actor(&runtime, actor, fence)
            || self
                .states
                .spell_states
                .try_lock()
                .is_ok_and(|states| states.is_dead(actor))
        {
            return None;
        }
        if reusable {
            let projection = if state.phase == 2 {
                PillarProjection::Victory
            } else {
                PillarProjection::Fighting
            };
            let _ = pillar::project(self, state, projection);
            return Some(Ok(()));
        }
        if let Some(remaining_ms) = state.projection_remaining_ms(now_ms) {
            let destination = center(state.pit)?;
            if !walkable(self, &runtime, destination) {
                return None;
            }
            if state.phase == 2 {
                if let Some(old) = &existing
                    && (old.state.pit != state.pit || old.state.run != state.run)
                {
                    let _ = pillar::project(self, &old.state, PillarProjection::Release);
                }
                let _ = pillar::project(self, state, PillarProjection::Victory);
                // Crystal svargrond_arena.lua:285-313: waiting at the victory
                // portal still owns the original kick timer, including recovery.
                if let Some(opponent) = existing.and_then(|old| old.opponent) {
                    let _ = runtime.remove_arena_opponent(opponent);
                }
                self.states.arena_matches.live.lock().ok()?.insert(
                    session,
                    LiveMatch {
                        actor,
                        opponent: None,
                        state: state.clone(),
                        deadline: Instant::now() + Duration::from_millis(remaining_ms),
                    },
                );
                return Some(Ok(()));
            }
            let current = runtime.read_actor_position(actor).ok()?;
            let at = current.position();
            if !at_entrance(at)
                && !(1..=u8::try_from(donor::CENTERS.len()).ok()?).any(|pit| in_pit(at, pit))
            {
                return None;
            }
            drop(runtime);
            match pit_reset::reset_items(self, actor, session, permit, fence, state).await? {
                durable::ArenaPitResetOutcome::Applied => {}
                durable::ArenaPitResetOutcome::Refused => return None,
                durable::ArenaPitResetOutcome::GroundBusy => return Some(Err(ArenaGroundBusy)),
            }
            let mut runtime = self.runtime.lock().await;
            if let Some(old) = &existing
                && (old.state.pit != state.pit || old.state.run != state.run)
            {
                let _ = pillar::project(self, &old.state, PillarProjection::Release);
            }
            if !current_arena_actor(&runtime, actor, fence)
                || runtime.read_actor_position(actor) != Ok(current)
                || self.states.spell_states.try_lock().ok()?.is_dead(actor)
            {
                return None;
            }
            let _ = pillar::project(self, state, PillarProjection::Fighting);
            pit_reset::reset_monsters(&mut runtime, actor, session, state)?;
            let mut summon = destination;
            summon.y += ARENA.summon_y;
            let key = opponent(state.rank, state.pit)?;
            let target = runtime
                .spawn_arena_opponent(&key, summon, |runtime, at| Some(admits(self, runtime, at)))
                .ok()?;
            let before = runtime.read_actor_position(actor).ok()?;
            if before.position() != destination
                && runtime
                    .relocate_arena_player(actor, session, before, destination)
                    .is_err()
            {
                let _ = runtime.remove_arena_opponent(target);
                return None;
            }
            if let Some(old) = existing.as_ref()
                && let Some(opponent) = old.opponent
            {
                let _ = runtime.remove_arena_opponent(opponent);
            }
            self.states.arena_matches.live.lock().ok()?.insert(
                session,
                LiveMatch {
                    actor,
                    opponent: Some(target),
                    state: state.clone(),
                    deadline: Instant::now() + Duration::from_millis(remaining_ms),
                },
            );
        } else if state.phase == 3 || state.rank == 0 {
            let before = runtime.read_actor_position(actor).ok()?;
            let current = before.position();
            let reward_room = position(donor::REWARD_ROOM);
            let needs_relocation = (1..=u8::try_from(donor::CENTERS.len()).ok()?)
                .any(|pit| in_pit(current, pit))
                || (state.rank == 0
                    && current.floor == reward_room.floor
                    && current.x.abs_diff(reward_room.x) <= ARENA.reward_x
                    && current.y.abs_diff(reward_room.y) <= ARENA.reward_y);
            let destination = if state.phase == 3 {
                reward_room
            } else {
                position(donor::KICK)
            };
            let relocated = !needs_relocation
                || (walkable(self, &runtime, destination)
                    && runtime
                        .relocate_arena_player(actor, session, before, destination)
                        .is_ok());

            // A durable timeout can settle while the landing is blocked. Keep
            // the live owner until the pending kick can be projected.
            if state.phase != 3 && !relocated {
                return None;
            }
            if let Some(old) = self.states.arena_matches.live.lock().ok()?.remove(&session) {
                let _ = pillar::project(self, &old.state, PillarProjection::Release);
                if let Some(opponent) = old.opponent {
                    let _ = runtime.remove_arena_opponent(opponent);
                }
            }
            if !relocated {
                return None;
            }
        }
        Some(Ok(()))
    }

    fn arena_pit_ready(
        &self,
        runtime: &ChannelRuntimeV1,
        rank: u8,
        pit: u8,
        session: GameSessionId,
    ) -> bool {
        let Some(key) = opponent(rank, pit) else {
            return false;
        };
        if runtime.companion_policy(&key).is_err()
            || !walkable(self, runtime, position(donor::KICK))
            || !walkable(self, runtime, position(donor::REWARD_ROOM))
        {
            return false;
        }
        let Some(at) = center(pit) else {
            return false;
        };
        // Crystal svargrond_arena.lua:193-205,249-256: native spectator
        // occupancy includes players not present in this process's match registry.
        let layout = match oteryn_gameplay_quests::quest::barbarian_arena::Pit::new(pit) {
            Some(pit) => pit.layout(),
            None => return false,
        };
        let Ok(occupants) = runtime.positioned_actor_census() else {
            return false;
        };
        if layout.occupied_by_other(
            &session,
            occupants.into_iter().filter_map(|(_, at, player)| {
                let at = at.position();
                player.map(|player| (player, [at.x, at.y, -i32::from(at.floor)]))
            }),
        ) {
            return false;
        }
        let mut summon = at;
        summon.y += ARENA.summon_y;
        admits(self, runtime, at)
            && admits(self, runtime, summon)
            && self.states.arena_matches.live.lock().is_ok_and(|matches| {
                !matches
                    .iter()
                    .any(|(other, live)| *other != session && live.state.pit == pit)
            })
    }

    async fn arena_reward_request(
        &self,
        command: CommandRef,
        rank: u8,
        category: u8,
        choice: u8,
    ) -> Option<crate::durability::reward_claim_mint::RewardClaimMintRequest> {
        use crate::durability::item_mint::TypedDefinitionRef;
        use crate::durability::reward_claim_mint::{
            RewardClaimMintContent, RewardClaimMintRequest,
        };
        let native = self.active_generation?.native_gameplay()?;
        let index = native.item_index()?;
        let facts = |source: u16| {
            let key = format!("oteryn:item.tibia.i{source}");
            super::item_ref_admission::generation_item_facts(
                native,
                &TypedDefinitionRef {
                    family: "Item".into(),
                    revision_ref: index.revision(&key)?.into(),
                    production_key: key,
                },
            )
            .ok()
        };
        let reward = donor::reward(rank, category, choice)?;
        let fence = self
            .current_quest_fence(command.game_session_id())
            .await
            .ok()??;
        let bag = self
            .root
            .read_character_backpack(self.character, fence.character_id)
            .await
            .ok()?;
        let backpack = match bag {
            Some(bag) => {
                super::item_ref_admission::generation_item_facts(native, &bag.backpack.definition)
                    .ok()?
            }
            None => facts(BACKPACK.source_id)?,
        };
        let root_text = if category == ARENA.award_category {
            let name = self
                .root
                .read_character_chat_name(self.character, fence.character_id)
                .await
                .ok()??;
            Some(ARENA.award.replace("{}", name.as_str()))
        } else {
            None
        };
        let mut contents = Vec::new();
        for (source, quantity) in reward.contents {
            contents.push(RewardClaimMintContent {
                fluid_subtype: None,
                item: facts(source)?,
                quantity,
                key_number: None,
                text: None,
                charges_remaining: None,
            });
        }
        let pin = format!(
            "sha256:{}",
            native
                .source_digest()
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        );
        Some(RewardClaimMintRequest {
            cooldown_hours: None,
            backpack_outputs: false,
            additional_items: Vec::new(),
            command,
            claim: TypedDefinitionRef {
                family: "RewardClaim".into(),
                production_key: donor::claim_key(rank, category),
                revision_ref: pin.clone(),
            },
            source_placement: format!("oteryn:svargrond-arena/reward/{rank}/{category}"),
            item: facts(reward.root)?,
            quantity: 1,
            contents,
            root_text,
            root_fluid_subtype: None,
            root_charges_remaining: None,
            backpack,
            content_revision: pin,
            ruleset_revision: crate::interaction_chest_use::entry_chest::RULESET_REVISION.into(),
            sim_revision: crate::interaction_chest_use::entry_chest::SIM_REVISION.into(),
            achievement: None,
            quest_transition: None,
            key_number: None,
        })
    }
}

fn current_arena_actor(
    runtime: &ChannelRuntimeV1,
    actor: ExactActorRef,
    fence: CurrentCharacterGameplayFence,
) -> bool {
    runtime.owner_fence().is_ok()
        && runtime.binding().runtime_scope() == fence.runtime_scope
        && runtime.binding().scope_generation() == fence.scope_ownership_generation
        && runtime
            .player_control_facts(actor, fence.game_session_id)
            .is_ok_and(|facts| facts.control_loss.is_none())
        && runtime
            .bound_attacker_lease(actor, fence.game_session_id)
            .is_ok_and(|lease| {
                lease.character_id().as_bytes() == fence.character_id.as_bytes()
                    && lease.generation() == fence.character_lease_generation
            })
}

async fn arena_command_gate(
    gate: &tokio::sync::Mutex<()>,
    native_step: bool,
) -> Option<tokio::sync::MutexGuard<'_, ()>> {
    // Native STEP already owns the spell lane and must not queue for the gate.
    if native_step {
        gate.try_lock().ok()
    } else {
        Some(gate.lock().await)
    }
}

#[cfg(test)]
#[tokio::test]
async fn review7_native_step_does_not_wait_for_arena_command_gate() {
    use std::future::Future;
    use std::task::{Context, Poll, Waker};
    let gate = tokio::sync::Mutex::new(());
    let held = gate.lock().await;
    {
        let mut step = std::pin::pin!(arena_command_gate(&gate, true));
        assert!(matches!(
            step.as_mut().poll(&mut Context::from_waker(Waker::noop())),
            Poll::Ready(None)
        ));
    }
    drop(held);
    assert!(arena_command_gate(&gate, true).await.is_some());
    assert!(arena_command_gate(&gate, false).await.is_some());
}

#[cfg(test)]
#[test]
fn arena_polls_never_hold_the_command_gate_across_an_await() -> std::io::Result<()> {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/gameplay_transport/arena_match");
    for file in std::fs::read_dir(path)? {
        let file = file?;
        if file.file_name().to_string_lossy().ends_with("_poll.rs") {
            let source = std::fs::read_to_string(file.path())?;
            // Polls must call the synchronous fence check. A guard must never
            // enter a poll future, so future durability reads are covered too.
            let tokens: String = source.chars().filter(|c| !c.is_whitespace()).collect();
            assert!(
                !tokens.contains("arena_matches.command")
                    && !tokens.contains("arena_command_gate("),
                "{} acquires the arena command gate directly",
                file.path().display()
            );
        }
    }
    Ok(())
}

#[cfg(test)]
#[test]
fn arena_fallback_publishes_committed_journal_before_relocation_ack() -> Result<(), &'static str> {
    let source = include_str!("arena_match.rs");
    let (_, native) = source
        .split_once("async fn arena_match_native(")
        .ok_or("shared arena handler")?;
    let (native, _) = native
        .split_once("fn arena_poll_current(")
        .ok_or("end of shared arena handler")?;
    let (commit, _) = native
        .split_once(".acknowledge_arena_relocation(")
        .ok_or("arena relocation acknowledgement")?;
    let (_, committed) = commit
        .split_once("wire::decode_match_result(&bytes).ok()?;")
        .ok_or("committed arena result")?;
    assert!(committed.contains("self.publish_arena_journal(session, action, &result);"));
    Ok(())
}
