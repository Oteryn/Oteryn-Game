use super::*;
use crate::gameplay_transport::{AdmissionRetryBudget, connection::AdmissionRefusal};
use crate::monster_owner_cycle::respawn_job::RespawnExit;

async fn retry_grizzly_lookup(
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
            lookup()
                .await
                .map_err(crate::gameplay_transport::post_entry_progression_refusal)
        })
        .await
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn grizzly_boss_pass(
        &self,
    ) -> Result<bool, RespawnExit> {
        self.quests().grizzly_boss_pass().await
    }

    /// Checked at fresh admission/resume and before input, through the existing callback
    /// reconciliation hook. A remembered negative read is only a session-local optimization.
    pub(in crate::gameplay_transport) async fn reconcile_grizzly_boss(
        &self,
        session: GameSessionId,
    ) -> bool {
        let pending = match self.states.grizzly_boss.pending.lock() {
            Ok(pending) => pending.get(&session).cloned(),
            Err(_) => return false,
        };
        if let Some(pending) = pending {
            let Some(permit) = self.optional_spell_lane_permit().await else {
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
            async || self.optional_spell_lane_permit().await,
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
                let Some(permit) = self.optional_spell_lane_permit().await else {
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

    fn remember_grizzly_session(&self, session: GameSessionId) -> bool {
        self.quests().remember_grizzly_session(session)
    }

    #[cfg(test)]
    pub(in crate::gameplay_transport) fn remember_grizzly_return(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        entry: &GrizzlyBossEntry,
    ) {
        self.quests().remember_grizzly_return(actor, session, entry);
    }

    pub(super) async fn return_grizzly_visit(
        &self,
        permit: &SpellLanePermit,
        actor: ExactActorRef,
        session: GameSessionId,
        entry: &GrizzlyBossEntry,
    ) -> bool {
        self.quests()
            .return_grizzly_visit(permit, actor, session, entry)
            .await
    }
}

#[cfg(test)]
#[tokio::test(start_paused = true)]
async fn fresh_grizzly_lookup_queues_on_holder_refusal() -> Result<(), Box<dyn std::error::Error>> {
    use crate::durability::{
        CheckoutOutcome, DurabilityError, DurabilityRoot, spell_owner_commit::SpellLane,
    };
    use crate::foundation::{ChannelId, WorldId};
    use crate::gameplay_transport::connection::join_stage;
    use std::{
        cell::Cell,
        future::{Future, poll_fn},
        task::Poll,
        time::Duration,
    };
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
    use crate::durability::{DurabilityRoot, spell_owner_commit::SpellLane};
    use crate::foundation::{ChannelId, WorldId};
    use crate::gameplay_transport::connection::join_stage;
    use std::{cell::Cell, time::Duration};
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
