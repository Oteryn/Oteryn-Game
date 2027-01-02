//! Part of `gameplay_transport::grizzly_boss::cleanup`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::durability::character_progression::CharacterProgressionError;
use crate::durability::quest_state::grizzly_boss::{GrizzlyBossEntry, GrizzlyBossEntryState};
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::foundation::{ExactActorRef, GameSessionId};
use crate::gameplay_transport::grizzly_boss::room;
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use crate::monster_owner_cycle::respawn_job::RespawnExit;
use oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::AdmissionRefusal;

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    /// The already running boss cadence sweeps at most the thirty qualified room visits.
    /// The database clock decides expiry; owner replacement also returns abandoned visits.
    pub async fn grizzly_boss_pass(&self) -> Result<bool, RespawnExit> {
        let Some(permit) = self.host.optional_spell_lane_permit().await else {
            return Ok(false);
        };
        let start = self.background_start("grizzly-phase", 2);
        let mut complete = true;
        for index in (start..2).chain(0..start) {
            complete &= self
                .background_turn("grizzly-phase", index + 1, async {
                    if index == 0 {
                        self.grizzly_return_units(&permit).await
                    } else {
                        self.grizzly_entry_units(&permit).await
                    }
                })
                .await?;
        }
        Ok(complete)
    }

    pub async fn grizzly_return_units(
        &self,
        permit: &SpellLanePermit,
    ) -> Result<bool, RespawnExit> {
        let mut retries = self
            .states
            .grizzly_boss
            .returns
            .lock()
            .map(|entries| {
                entries
                    .iter()
                    .map(|(session, (actor, entry))| (*session, *actor, entry.clone()))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let mut complete = true;
        retries.sort_by_key(|(session, _, _)| *session.as_bytes());
        let start = self.background_start("grizzly-returns", retries.len());
        let count = retries.len();
        for index in (start..count).chain(0..start) {
            let (session, actor, entry) = &retries[index];
            // A prior expiry COMMIT may have succeeded without its response. The
            // remembered predecessor is only a retry obligation, never return authority.
            let reconciled = self
                .background_unit("grizzly-returns", index + 1, async {
                    match self
                        .root
                        .pending_grizzly_boss_entry(self.character, entry.character_id)
                        .await
                    {
                        Ok(Some(current)) if current.cause == entry.cause => {
                            current.state == GrizzlyBossEntryState::ReturnPending
                                && self
                                    .return_grizzly_visit(permit, *actor, *session, &current)
                                    .await
                        }
                        Ok(_) => true,
                        Err(_) => false,
                    }
                })
                .await;
            if reconciled && let Ok(mut entries) = self.states.grizzly_boss.returns.lock() {
                entries.remove(session);
            } else if !reconciled {
                complete = false;
            }
        }
        Ok(complete)
    }

    pub async fn grizzly_entry_units(&self, permit: &SpellLanePermit) -> Result<bool, RespawnExit> {
        let binding = {
            let runtime = self.runtime.lock().await;
            runtime.owner_fence().map_err(|_| RespawnExit::StaleOwner)?;
            runtime.binding()
        };
        let Some(channel_id) = binding.channel_id() else {
            return Err(RespawnExit::StaleOwner);
        };
        let mut complete = true;
        let page = self
            .root
            .with_background_operation(async {
                let mut entries = match self
                    .root
                    .active_grizzly_boss_entries(
                        self.character,
                        self.holder,
                        binding.world_id(),
                        channel_id,
                        binding.scope_generation(),
                    )
                    .await
                {
                    Ok(entries) => entries,
                    Err(CharacterProgressionError::AuthorityRejected) => {
                        return Err(RespawnExit::StaleOwner);
                    }
                    Err(_) => return Ok(None),
                };
                let start = self.background_start("grizzly-entries", entries.len());
                entries.rotate_left(start);
                if !entries.is_empty()
                    && let Ok(mut cursors) = self.states.background_cursors.lock()
                {
                    cursors.insert("grizzly-entries", start + 1);
                }
                let first_complete = if let Some(entry) = entries.first() {
                    self.retire_due_grizzly_visit(permit, entry, binding.scope_generation())
                        .await?
                } else {
                    true
                };
                Ok(Some((entries, first_complete)))
            })
            .await?;
        let Some((entries, first_complete)) = page else {
            return Ok(false);
        };
        complete &= first_complete;
        for entry in entries.iter().skip(1) {
            complete &= self
                .root
                .with_background_operation(self.retire_due_grizzly_visit(
                    permit,
                    entry,
                    binding.scope_generation(),
                ))
                .await?;
        }
        Ok(complete)
    }

    pub async fn retire_due_grizzly_visit(
        &self,
        permit: &SpellLanePermit,
        entry: &GrizzlyBossEntry,
        generation: crate::foundation::ScopeOwnershipGeneration,
    ) -> Result<bool, RespawnExit> {
        let timed = entry.expired || entry.scope_generation != generation;
        if !timed
            && (self.grizzly_visit_is_pending(entry) || self.grizzly_room_occupied(entry).await?)
        {
            return Ok(true);
        }
        self.retire_grizzly_visit(permit, entry, timed).await
    }

    pub fn remember_grizzly_session(&self, session: GameSessionId) -> bool {
        self.states
            .grizzly_boss
            .checked
            .lock()
            .is_ok_and(|mut checked| {
                checked.insert(session);
                true
            })
    }

    /// Retain before asking the database to expire a visit: an unknown COMMIT must
    /// remain recoverable even when the ACTIVE-only timer query no longer returns it.
    pub fn remember_grizzly_return(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        entry: &GrizzlyBossEntry,
    ) {
        if let Ok(mut entries) = self.states.grizzly_boss.returns.lock() {
            entries.insert(session, (actor, entry.clone()));
        }
        if let Ok(mut checked) = self.states.grizzly_boss.checked.lock() {
            checked.remove(&session);
        }
    }

    pub async fn return_grizzly_visit(
        &self,
        permit: &SpellLanePermit,
        actor: ExactActorRef,
        session: GameSessionId,
        entry: &GrizzlyBossEntry,
    ) -> bool {
        let Ok(Some(fence)) = self.current_quest_fence(session).await else {
            return false;
        };
        if fence.character_id != entry.character_id {
            return false;
        }
        let Some(room) = room(entry.boss_id) else {
            return false;
        };
        let Some(map) = self.bundle_map() else {
            return false;
        };
        let optional_pvp = match self
            .host
            .special_movement_policy(permit, actor, session)
            .await
        {
            Ok(policy) => policy,
            Err(busy) => {
                oteryn_gameplay_dispatch_core::gameplay_transport::flag_busy(busy);
                return false;
            }
        };
        let mut runtime = self.runtime.lock().await;
        let mut states = self.states.spell_states.lock().await;
        if !runtime
            .bound_attacker_lease(actor, session)
            .is_ok_and(|lease| {
                lease.character_id().as_bytes() == fence.character_id.as_bytes()
                    && lease.generation() == fence.character_lease_generation
            })
            || runtime.owner_fence().is_err()
            || states.is_dead(actor)
            || !states.spell_idle(&runtime, actor, session)
        {
            return false;
        }
        let Ok(position) = runtime.read_actor_position(actor) else {
            return false;
        };
        if runtime.binding().world_id() == entry.world_id
            && room.contains(position.position())
            && !self.grizzly_return(
                &mut runtime,
                &mut states,
                map,
                actor,
                session,
                entry.exit,
                optional_pvp,
            )
        {
            return false;
        }
        drop(states);
        drop(runtime);
        // Persist through the existing LastPosition owner in the same transaction that
        // closes this return obligation, so an immediate restart cannot restore the room.
        let Some(position) = self.host.final_last_position(session, actor).await else {
            return false;
        };
        let closed = self
            .root
            .close_grizzly_boss_entry(self.character, self.holder, fence, entry.cause, position)
            .await;
        let acknowledged = match closed {
            Ok(true) => true,
            Ok(false) => self
                .root
                .pending_grizzly_boss_entry(self.character, fence.character_id)
                .await
                .is_ok_and(|pending| pending.is_none()),
            Err(_) => false,
        };
        if acknowledged {
            if let Ok(mut entries) = self.states.grizzly_boss.returns.lock() {
                entries.remove(&session);
            }
            self.states.chat.push_quest_feedback(
                session,
                "Your boss room time has ended. Report the encounter to Grizzly Adams.",
            );
            true
        } else {
            false
        }
    }
}

pub async fn retry_grizzly_lookup(
    root: &crate::durability::DurabilityRoot,
    mut acquire: impl AsyncFnMut() -> Option<SpellLanePermit>,
    mut lookup: impl AsyncFnMut() -> Result<Option<GrizzlyBossEntry>, CharacterProgressionError>,
) -> Result<Option<GrizzlyBossEntry>, AdmissionRefusal> {
    // This runs while a connection resumes, before it has any state to fall back on.
    AdmissionRetryBudget::for_initial_read(root)
        .retry_unavailable(async || {
            let Some(_lookup_permit) = acquire().await else {
                // Nothing was read: a lane that stayed busy is asked again within the window.
                return Err(AdmissionRefusal::Unavailable);
            };
            lookup().await.map_err(
                oteryn_gameplay_dispatch_core::gameplay_transport::post_entry_progression_refusal,
            )
        })
        .await
}

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    /// Checked at fresh admission/resume and before input, through the existing callback
    /// reconciliation hook. A remembered negative read is only a session-local optimization.
    pub async fn reconcile_grizzly_boss(&self, session: GameSessionId) -> bool {
        let pending = match self.states.grizzly_boss.pending.lock() {
            Ok(pending) => pending.get(&session).cloned(),
            Err(_) => return false,
        };
        if let Some(pending) = pending {
            let Some(permit) = self.host.optional_spell_lane_permit().await else {
                return false;
            };
            if !self.execute_grizzly_boss(&permit, &pending).await {
                return false;
            }
        }
        if self
            .states
            .grizzly_boss
            .checked
            .lock()
            .is_ok_and(|checked| checked.contains(&session))
        {
            return true;
        }
        // Serialize this cold-start lookup with the other connections' owner
        // work before borrowing Root; a busy cohort must queue, not starve a
        // peer's bounded callback-recovery read.
        let entry = match retry_grizzly_lookup(
            self.root,
            async || self.host.optional_spell_lane_permit().await,
            async || {
                self.root
                    .pending_grizzly_boss_entry_for_session(self.character, session)
                    .await
            },
        )
        .await
        {
            Ok(entry) => entry,
            Err(_) => return false,
        };
        if let Some(mut entry) = entry {
            let (actor, binding) = {
                let runtime = self.runtime.lock().await;
                let Ok(census) = runtime.positioned_actor_census() else {
                    return false;
                };
                let Some((actor, _, _)) = census
                    .into_iter()
                    .find(|(_, _, current)| *current == Some(session))
                else {
                    return false;
                };
                (actor, runtime.binding())
            };
            if entry.state == GrizzlyBossEntryState::Active
                && (entry.expired || entry.scope_generation != binding.scope_generation())
                && entry.world_id == binding.world_id()
                && Some(entry.channel_id) == binding.channel_id()
            {
                if !matches!(self.grizzly_boss_pass().await, Ok(true)) {
                    return false;
                }
                let current = match self
                    .root
                    .pending_grizzly_boss_entry(self.character, entry.character_id)
                    .await
                {
                    Ok(Some(current)) => current,
                    Ok(None) => return self.remember_grizzly_session(session),
                    Err(_) => return false,
                };
                entry = current;
            }
            if entry.state == GrizzlyBossEntryState::ReturnPending {
                let Some(permit) = self.host.optional_spell_lane_permit().await else {
                    return false;
                };
                if !self
                    .return_grizzly_visit(&permit, actor, session, &entry)
                    .await
                {
                    return false;
                }
            }
        }
        self.remember_grizzly_session(session)
    }
}

#[cfg(test)]
#[tokio::test(start_paused = true)]
async fn fresh_grizzly_lookup_queues_on_holder_refusal() -> Result<(), Box<dyn std::error::Error>> {
    use crate::durability::CheckoutOutcome;
    use crate::durability::DurabilityError;
    use crate::durability::DurabilityRoot;
    use crate::durability::spell_owner_commit::SpellLane;
    use crate::foundation::ChannelId;
    use crate::foundation::WorldId;
    use oteryn_gameplay_dispatch_core::gameplay_transport::connection::join_stage;
    use std::cell::Cell;
    use std::future::Future;
    use std::future::poll_fn;
    use std::task::Poll;
    use std::time::Duration;
    use tokio::time::Instant;

    let root = DurabilityRoot::connect_test_runtime("postgres://oteryn@127.0.0.1:1/unused")?;
    let identity = |seed| {
        [
            seed, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, seed,
        ]
    };
    let lane = SpellLane::new(
        WorldId::decode(&identity(1)).map_err(|error| format!("{error:?}"))?,
        ChannelId::decode(&identity(2)).map_err(|error| format!("{error:?}"))?,
    );
    let peer = lane.try_acquire_unparked().ok_or("test lane is not idle")?;
    let lookup_attempts = Cell::new(0);
    let mut admission = std::pin::pin!(join_stage(
        Some(Instant::now() + Duration::from_secs(3)),
        retry_grizzly_lookup(
            &root,
            async || lane.acquire().await.ok(),
            async || {
                assert!(crate::durability::holder_wait_forbidden());
                lookup_attempts.set(lookup_attempts.get() + 1);
                if lookup_attempts.get() == 1 {
                    assert!(matches!(
                        root.checkout_semantic_pass().checkout_outcome(),
                        CheckoutOutcome::Busy(_)
                    ));
                    Err(DurabilityError::RootNotReady.into())
                } else {
                    Ok(None)
                }
            }
        ),
    ));
    let blocked_by_peer = poll_fn(|context| Poll::Ready(admission.as_mut().poll(context))).await;
    assert!(
        blocked_by_peer.is_pending(),
        "lookup must queue behind the peer on the spell lane"
    );
    assert_eq!(lookup_attempts.get(), 0);
    drop(peer);
    let first = poll_fn(|context| Poll::Ready(admission.as_mut().poll(context))).await;
    assert_eq!(
        lookup_attempts.get(),
        1,
        "the permit was acquired and the lookup ran"
    );
    assert!(
        matches!(first, Poll::Pending),
        "busy lookup refused instead of retrying: {:?}",
        first.map(|stage| stage.map(|lookup| lookup.map(|entry| entry.is_some())))
    );
    assert!(
        root.has_holder_waiter(),
        "the lookup must join the holder FIFO"
    );
    assert!(
        lane.try_acquire_unparked().is_some(),
        "holder wait must not reserve the spell lane"
    );
    assert!(matches!(admission.await, Some(Ok(None))));
    assert_eq!(lookup_attempts.get(), 2);
    Ok(())
}

#[cfg(test)]
#[tokio::test(start_paused = true)]
async fn fresh_grizzly_lookup_asks_a_busy_lane_again() -> Result<(), Box<dyn std::error::Error>> {
    use crate::durability::DurabilityRoot;
    use crate::durability::spell_owner_commit::SpellLane;
    use crate::foundation::ChannelId;
    use crate::foundation::WorldId;
    use oteryn_gameplay_dispatch_core::gameplay_transport::connection::join_stage;
    use std::cell::Cell;
    use std::time::Duration;
    use tokio::time::Instant;

    let root = DurabilityRoot::connect_test_runtime("postgres://oteryn@127.0.0.1:1/unused")?;
    let identity = |seed| {
        [
            seed, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, seed,
        ]
    };
    let lane = SpellLane::new(
        WorldId::decode(&identity(1)).map_err(|error| format!("{error:?}"))?,
        ChannelId::decode(&identity(2)).map_err(|error| format!("{error:?}"))?,
    );
    for free_from in [Some(2), None] {
        let asked = Cell::new(0_u32);
        let started = Instant::now();
        let window = Duration::from_secs(3);
        let answer = join_stage(
            Some(started + window),
            retry_grizzly_lookup(
                &root,
                async || {
                    asked.set(asked.get() + 1);
                    if free_from.is_some_and(|free_from| asked.get() >= free_from) {
                        lane.acquire().await.ok()
                    } else {
                        None
                    }
                },
                async || Ok(None),
            ),
        )
        .await;
        assert!(asked.get() > 1, "a busy lane is asked again in the window");
        assert_eq!(matches!(answer, Some(Ok(None))), free_from.is_some());
        assert!(
            started.elapsed() < window * 2,
            "a lane that stays busy ends with the window"
        );
    }
    Ok(())
}
