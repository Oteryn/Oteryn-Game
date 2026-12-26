//! Live combat locks and their fenced readmission refresh.
use super::*;
use crate::gameplay_transport::owner_copy::{PvpCopy, PvpLocks};
use crate::gameplay_transport::{COMMAND_HOLDER_WINDOW, operation_deadline, within_operation};

pub(in crate::gameplay_transport) fn lock_mut(
    states: &mut ChannelSpellStates,
    actor: ExactActorRef,
    session: crate::foundation::GameSessionId,
) -> &mut oteryn_gameplay_combat_rules::pvp::CombatLock {
    let index = match states
        .pvp_locks
        .iter()
        .position(|(a, s, _)| *a == actor && *s == session)
    {
        Some(i) => i,
        None => {
            states.pvp_locks.push((actor, session, Default::default()));
            states.pvp_locks.len() - 1
        }
    };
    &mut states.pvp_locks[index].2
}
pub(in crate::gameplay_transport) fn record_hit(
    states: &mut ChannelSpellStates,
    actor: ExactActorRef,
    session: crate::foundation::GameSessionId,
    now: oteryn_simulation_determinism::SemanticTimeMicros,
    aggression: bool,
) {
    let lock = lock_mut(states, actor, session);
    lock.on_pvp_hit(now);
    if aggression {
        lock.on_aggression(now);
    }
    // The caller has committed the hit under the same owner guards. A spell
    // reservation can still be held during installation of the lock successor.
    if let Some(until) = lock.battle_sign_until()
        && let Some((_, _, player)) = states
            .actors
            .iter_mut()
            .find(|(a, s, _)| *a == actor && *s == session)
    {
        player.record_wheel_gift_battle(now.get(), until.get());
    }
}

/// Whether this session already carries a cached lock entry (from a PvP hit or a durable refresh).
pub(in crate::gameplay_transport) fn tracked(
    states: &ChannelSpellStates,
    actor: ExactActorRef,
    session: crate::foundation::GameSessionId,
) -> bool {
    states
        .pvp_locks
        .iter()
        .any(|(a, s, _)| *a == actor && *s == session)
}
pub(in crate::gameplay_transport) fn logout_deadline(
    states: &ChannelSpellStates,
    actor: ExactActorRef,
    session: GameSessionId,
) -> Option<oteryn_simulation_determinism::SemanticTimeMicros> {
    if states.is_dead(actor) {
        return None;
    }
    states
        .pvp_locks
        .iter()
        .find(|(a, s, _)| *a == actor && *s == session)?
        .2
        .logout_deadline()
}

pub(in crate::gameplay_transport) fn publish_imbuement_fight(
    states: &ChannelSpellStates,
    actor: ExactActorRef,
    session: GameSessionId,
    now: oteryn_simulation_determinism::SemanticTimeMicros,
) {
    let until = logout_deadline(states, actor, session);
    if let Some((_, _, state)) = states
        .actors
        .iter()
        .find(|(a, s, _)| *a == actor && *s == session)
    {
        state.record_timed_equipment_pvp_fight(now.get(), until.map_or(0, |until| until.get()));
    }
}
pub(in crate::gameplay_transport) fn logout_blocked(
    states: &ChannelSpellStates,
    actor: ExactActorRef,
    session: crate::foundation::GameSessionId,
    now: oteryn_simulation_determinism::SemanticTimeMicros,
) -> bool {
    !states.is_dead(actor)
        && states
            .pvp_locks
            .iter()
            .any(|(a, s, l)| *a == actor && *s == session && l.blocks_logout(now, None))
}
pub(in crate::gameplay_transport) fn pz_blocked(
    states: &ChannelSpellStates,
    actor: ExactActorRef,
    session: crate::foundation::GameSessionId,
    now: oteryn_simulation_determinism::SemanticTimeMicros,
) -> bool {
    states
        .pvp_locks
        .iter()
        .any(|(a, s, l)| *a == actor && *s == session && l.blocks_pz_entry(now))
}
impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn refresh_pvp_locks(
        &self,
        actor: ExactActorRef,
        session: crate::foundation::GameSessionId,
    ) -> bool {
        self.refresh_pvp_locks_for_transport(actor, session, None)
            .await
    }

    pub(in crate::gameplay_transport) async fn refresh_pvp_locks_for_transport(
        &self,
        actor: ExactActorRef,
        session: crate::foundation::GameSessionId,
        generation: Option<u64>,
    ) -> bool {
        self.refresh_pvp_locks_result(actor, session, generation)
            .await
            .is_ok()
    }

    pub(in crate::gameplay_transport) async fn refresh_pvp_locks_result(
        &self,
        actor: ExactActorRef,
        session: crate::foundation::GameSessionId,
        generation: Option<u64>,
    ) -> Result<(), crate::durability::DurabilityError> {
        let deadline = operation_deadline(COMMAND_HOLDER_WINDOW);
        self.refresh_pvp_locks_with_deadlines(actor, session, generation, deadline, deadline)
            .await
    }

    /// The step's refresh: the channel's copy while it is proven, otherwise the stored row.
    pub(in crate::gameplay_transport) async fn refresh_pvp_locks_for_step(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        generation: u64,
    ) -> Result<(), crate::durability::DurabilityError> {
        // A copy of an earlier connection is read again, never refused.
        if let Some(copy) = self
            .states
            .owner_copies
            .pvp(session)
            .filter(|copy| copy.fence.connection_generation.get() == generation)
        {
            return self
                .apply_pvp_locks(actor, session, false, Some(generation), generation, copy)
                .await;
        }
        self.refresh_pvp_locks_result(actor, session, Some(generation))
            .await
    }

    /// The refresh of a USE that moves its actor, such as a ladder: the channel's copy while it
    /// is proven, like a step, otherwise the stored row. A House actor has no channel copy.
    pub(in crate::gameplay_transport) async fn refresh_pvp_locks_for_use(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> bool {
        self.apply_copied_pvp_locks(actor, session).await
            || self.refresh_pvp_locks(actor, session).await
    }

    /// Applies the channel's copy while it is proven and read under the current connection.
    async fn apply_copied_pvp_locks(&self, actor: ExactActorRef, session: GameSessionId) -> bool {
        let generation = {
            let runtime = self.runtime.lock().await;
            if runtime.house_actor_state(actor, session).is_ok() {
                return false;
            }
            let states = self.states.spell_states.lock().await;
            states.cooldown_transport_generation(actor, session)
        };
        let Some(copy) = self
            .states
            .owner_copies
            .pvp(session)
            .filter(|copy| copy.fence.connection_generation.get() == generation)
        else {
            return false;
        };
        self.apply_pvp_locks(actor, session, false, Some(generation), generation, copy)
            .await
            .is_ok()
    }

    /// The refresh of a logout: the channel's copy while it is proven, otherwise the stored row.
    pub(in crate::gameplay_transport) async fn refresh_pvp_locks_for_logout(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Result<(), crate::durability::DurabilityError> {
        if self.apply_copied_pvp_locks(actor, session).await {
            return Ok(());
        }
        let now = tokio::time::Instant::now();
        let deadline = operation_deadline(crate::durability::ROOT_RECOVERY_WINDOW);
        // The read keeps its place for the holder through the logout's own window: passes that
        // waited before it must not refuse the logout. It leaves one command window each to the
        // terminal release and to the settlement that lifts its fence, so that checkout
        // exhaustion returns its holder error before the logout watchdog can cancel the read
        // and classify the outcome as unknown.
        let retry_deadline = deadline
            .checked_sub(COMMAND_HOLDER_WINDOW * 2)
            .filter(|at| *at > now)
            .unwrap_or_else(|| deadline.min(now + COMMAND_HOLDER_WINDOW));
        self.refresh_pvp_locks_with_deadlines(actor, session, None, deadline, retry_deadline)
            .await
    }

    async fn refresh_pvp_locks_with_deadlines(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        generation: Option<u64>,
        deadline: tokio::time::Instant,
        retry_deadline: tokio::time::Instant,
    ) -> Result<(), crate::durability::DurabilityError> {
        within_operation(
            deadline,
            self.refresh_pvp_locks_until(actor, session, generation, retry_deadline),
        )
        .await
        .map_err(|_| crate::durability::DurabilityError::RootPassDeadlineExceeded)?
    }

    async fn refresh_pvp_locks_until(
        &self,
        actor: ExactActorRef,
        session: crate::foundation::GameSessionId,
        generation: Option<u64>,
        retry_deadline: tokio::time::Instant,
    ) -> Result<(), crate::durability::DurabilityError> {
        use crate::durability::character_progression::CharacterProgressionError;
        // Activities also use Instance scopes. Only a native House actor may
        // select the named-House custody reader. Never hold its runtime lock
        // while waiting for the durability holder.
        let (house_scope, predecessor_generation) = {
            let runtime = self.runtime.lock().await;
            let states = self.states.spell_states.lock().await;
            (
                runtime.house_actor_state(actor, session).is_ok(),
                states.cooldown_transport_generation(actor, session),
            )
        };
        let mut budget =
            crate::gameplay_transport::AdmissionRetryBudget::for_foreground_command(self.root)?;
        budget.deadline = budget.deadline.min(retry_deadline);
        let copies = &self.states.owner_copies;
        let (note, fence, stored) = loop {
            let note = copies.note(session);
            let (fence, stored) = budget
                .retry_durability("pvp_refresh", async || {
                    self.root
                        .read_session_pvp_state(
                            self.character,
                            self.holder,
                            session,
                            house_scope.then_some(self.channel_id),
                        )
                        .await
                        .map_err(|error| match error {
                            CharacterProgressionError::Unavailable(error) => error,
                            _ => refresh_refused("stored_state"),
                        })
                })
                .await?
                .ok_or_else(|| refresh_refused("session_not_current"))?;
            // A write during the read makes its value old; the operation deadline bounds this.
            if copies.unmoved(note) {
                break (note, fence, stored);
            }
        };
        drop(budget);
        let now = self.owner_now();
        let deadline = |left: crate::durability::pvp_state::PvpRemainingMicros| {
            (left.get() > 0).then(|| {
                oteryn_simulation_determinism::SemanticTimeMicros::from_micros(
                    now.get().saturating_add(left.get()),
                )
            })
        };
        let copy = PvpCopy {
            fence,
            locks: stored.map(|stored| PvpLocks {
                logout: deadline(stored.readmission_remaining.logout),
                pz: deadline(stored.readmission_remaining.pz),
                kill: deadline(stored.readmission_remaining.kill),
                revision: stored.revision,
            }),
        };
        self.apply_pvp_locks(
            actor,
            session,
            house_scope,
            generation,
            predecessor_generation,
            copy,
        )
        .await?;
        if !house_scope {
            copies.install_pvp(note, copy);
        }
        Ok(())
    }

    /// Installs stored deadlines while the actor still holds the authority they were read
    /// under. A running lock is never shortened.
    async fn apply_pvp_locks(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        house_scope: bool,
        generation: Option<u64>,
        predecessor_generation: u64,
        PvpCopy { fence, locks }: PvpCopy,
    ) -> Result<(), crate::durability::DurabilityError> {
        let runtime = self.runtime.lock().await;
        if house_scope {
            let Ok(house) = runtime.house_actor_state(actor, session) else {
                return Err(refresh_refused("house_actor"));
            };
            if fence.game_session_id != session
                || house.scope != fence.runtime_scope
                || house.generation != fence.scope_ownership_generation
                || house.lease.character_id().as_bytes() != fence.character_id.as_bytes()
                || house.lease.generation() != fence.character_lease_generation
            {
                return Err(refresh_refused("house_fence"));
            }
        } else {
            let lease = runtime
                .bound_attacker_lease(actor, session)
                .map_err(|_| refresh_refused("character_lease"))?;
            let binding = runtime.binding();
            if runtime.player_control_facts(actor, session).is_err()
                || binding.runtime_scope() != fence.runtime_scope
                || binding.scope_generation() != fence.scope_ownership_generation
                || lease.character_id().as_bytes() != fence.character_id.as_bytes()
                || lease.generation() != fence.character_lease_generation
            {
                return Err(refresh_refused("channel_fence"));
            }
        }
        let mut states = self.states.spell_states.lock().await;
        if generation.is_some_and(|generation| generation != predecessor_generation)
            || predecessor_generation != fence.connection_generation.get()
            || !states.current_cooldown_transport(actor, session, predecessor_generation)
        {
            return Err(refresh_refused("connection_generation"));
        }
        states.pvp_locks.retain(|(a, s, _)| {
            runtime.player_control_facts(*a, *s).is_ok()
                || runtime.house_player_control_facts(*a, *s).is_ok()
        });
        let first_read = !tracked(&states, actor, session);
        lock_mut(&mut states, actor, session);
        if let Some(locks) = locks {
            let now = self.owner_now().get();
            // A copied deadline that has passed is unset, as the stored row would report it.
            let running = |until: Option<oteryn_simulation_determinism::SemanticTimeMicros>| {
                until.filter(|until| until.get() > now)
            };
            let lock = lock_mut(&mut states, actor, session);
            lock.restore(
                running(locks.logout),
                running(locks.pz),
                running(locks.kill),
            );
            if first_read
                && !house_scope
                && let Some(until) = lock.battle_sign_until()
                && let Some(player) = states.get_mut(&runtime, actor, session)
            {
                player.record_wheel_gift_battle(now, until.get());
            }
            publish_imbuement_fight(
                &states,
                actor,
                session,
                oteryn_simulation_determinism::SemanticTimeMicros::from_micros(now),
            );
        }
        Ok(())
    }
}

/// Names the check that refused a combat-lock refresh; every caller sees one shared refusal.
fn refresh_refused(stage: &'static str) -> crate::durability::DurabilityError {
    crate::gameplay_transport::operator_event(&format!("event=pvp_refresh_refused stage={stage}"));
    crate::durability::DurabilityError::CommitRejected
}

pub(in crate::gameplay_transport) struct PvpBlocker<'a> {
    pub inner: &'a dyn crate::map::floor::CellBlocker,
    pub cells: &'a crate::content::NativeEntryMovementCells,
    pub blocked: bool,
}
impl crate::map::floor::CellBlocker for PvpBlocker<'_> {
    fn permits_house_door(&self, cell: crate::content::LogicalCell) -> bool {
        self.inner.permits_house_door(cell)
    }

    fn releases_static_blocker(&self, cell: crate::content::LogicalCell) -> bool {
        self.inner.releases_static_blocker(cell)
    }

    fn admits_door_entry(&self, requirement: crate::map::door::DoorEntryRequirement) -> bool {
        self.inner.admits_door_entry(requirement)
    }

    fn blocks(&self, cell: crate::content::LogicalCell) -> bool {
        self.inner.blocks(cell)
            || (self.blocked
                && self
                    .cells
                    .spell_tiles()
                    .lookup(self.cells.scope(), cell)
                    .map_or(true, |t| t.flags().protection_zone))
    }
}
