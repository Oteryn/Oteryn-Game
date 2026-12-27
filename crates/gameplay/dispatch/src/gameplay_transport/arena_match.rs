//! SV15 command owner. The client requests transitions; only the current carrier's
//! committed lethal projection can open the next pit. Commands take the spell
//! lane before the gate. Polls use a short gate check after reading durable state.

use oteryn_gameplay_dispatch_quests::gameplay_transport::arena_match::position;

use super::{ComposedFreshAdmission, connection::AdmittedSession};
use crate::durability::arena_match::{self as durable, MatchState, MatchTransition, donor};
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::foundation::{
    ChannelRuntimeV1, CommandId, CommandRef, ExactActorRef, GameSessionId, MovementLocalPosition,
};
use oteryn_protocol_oteryn::arena::{self as wire, ArenaAction as A, ArenaDisposition as D};
use std::time::Duration;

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
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::arena_match::at_entrance;
use oteryn_gameplay_dispatch_quests::gameplay_transport::arena_match::{
    ARENA, ArenaCaller, ArenaGroundBusy, arena_command_gate, credited_victory, in_pit, opponent,
};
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

pub(super) fn walkable(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    runtime: &ChannelRuntimeV1,
    at: MovementLocalPosition,
) -> bool {
    oteryn_gameplay_dispatch_quests::gameplay_transport::arena_match::walkable(
        &owner.quests(),
        runtime,
        at,
    )
}

#[cfg(test)]
pub(in crate::gameplay_transport) fn pit_exit_open(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    session: GameSessionId,
) -> bool {
    oteryn_gameplay_dispatch_quests::gameplay_transport::arena_match::pit_exit_open(
        &owner.quests(),
        session,
    )
}

#[cfg(test)]
pub(in crate::gameplay_transport) fn expire_pit(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    session: GameSessionId,
) {
    oteryn_gameplay_dispatch_quests::gameplay_transport::arena_match::expire_pit(
        &owner.quests(),
        session,
    );
}

pub(in crate::gameplay_transport) fn tick(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    runtime: &mut ChannelRuntimeV1,
) {
    oteryn_gameplay_dispatch_quests::gameplay_transport::arena_match::tick(
        &owner.quests(),
        runtime,
    );
}

impl ComposedFreshAdmission<'_, '_, '_> {
    #[cfg(test)]
    pub(in crate::gameplay_transport) fn regression_arena_pit_time(
        &self,
        millis: u64,
    ) -> Option<()> {
        self.quests().regression_arena_pit_time(millis)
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
        self.quests().publish_arena_journal(session, action, result);
    }

    async fn finish_arena_quest(
        &self,
        supplied: crate::durability::item_transfer::CurrentCharacterItemFence,
        command: CommandRef,
    ) -> Option<()> {
        self.quests().finish_arena_quest(supplied, command).await
    }

    pub(super) async fn arena_match_native(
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

    async fn restore_arena_projection(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        state: &MatchState,
        now_ms: i64,
        permit: &SpellLanePermit,
        fence: CurrentCharacterGameplayFence,
    ) -> Option<()> {
        self.quests()
            .restore_arena_projection(actor, session, state, now_ms, permit, fence)
            .await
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
        self.quests()
            .project_arena_match(actor, session, state, now_ms, permit, fence)
            .await
    }

    fn arena_pit_ready(
        &self,
        runtime: &ChannelRuntimeV1,
        rank: u8,
        pit: u8,
        session: GameSessionId,
    ) -> bool {
        self.quests().arena_pit_ready(runtime, rank, pit, session)
    }

    async fn arena_reward_request(
        &self,
        command: CommandRef,
        rank: u8,
        category: u8,
        choice: u8,
    ) -> Option<crate::durability::reward_claim_mint::RewardClaimMintRequest> {
        self.quests()
            .arena_reward_request(command, rank, category, choice)
            .await
    }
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
