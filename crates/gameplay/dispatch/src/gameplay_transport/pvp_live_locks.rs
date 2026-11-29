//! Live combat locks and their fenced readmission refresh.
use super::*;
use crate::durability::{DurabilityError, character_progression::CharacterProgressionError};

pub(in crate::gameplay_transport) enum PvpRefreshFailure {
    Durability(DurabilityError),
    RuntimeBinding,
}

impl PvpRefreshFailure {
    pub(in crate::gameplay_transport) fn kind(&self) -> &'static str {
        match self {
            Self::Durability(error) => super::super::logout::durability_failure_kind(error),
            Self::RuntimeBinding => "runtime_binding",
        }
    }
}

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
        self.refresh_pvp_locks_checked(actor, session, generation)
            .await
            .is_ok()
    }

    pub(in crate::gameplay_transport) async fn refresh_pvp_locks_checked(
        &self,
        actor: ExactActorRef,
        session: crate::foundation::GameSessionId,
        generation: Option<u64>,
    ) -> Result<(), PvpRefreshFailure> {
        // NODEBOOT-1: both reads go through the shared holder that background passes also
        // take, so a busy holder is retried briefly instead of refusing the command.
        let budget =
            crate::gameplay_transport::AdmissionRetryBudget::for_foreground_command(self.root)
                .map_err(PvpRefreshFailure::Durability)?;
        let (fence, stored, house_scope) = budget
            .retry_durability("pvp_refresh", async || {
                let fence = self
                    .current_quest_fence_durable(session)
                    .await?
                    .ok_or(DurabilityError::CommitRejected)?;
                // Activities also use Instance scopes. Only a native House
                // actor may select the named-House custody reader.
                let house_scope = self
                    .runtime
                    .lock()
                    .await
                    .house_actor_state(actor, session)
                    .is_ok();
                let stored = if house_scope {
                    self.root
                        .read_house_pvp_state(self.character, self.holder, fence, self.channel_id)
                        .await
                } else {
                    self.root
                        .read_pvp_state(self.character, self.holder, fence)
                        .await
                }
                .map_err(|error| match error {
                    CharacterProgressionError::Unavailable(error) => error,
                    _ => DurabilityError::CommitRejected,
                })?;
                Ok((fence, stored, house_scope))
            })
            .await
            .map_err(PvpRefreshFailure::Durability)?;
        // Every durable read is complete; retain no foreground demand while
        // waiting for the runtime and cached-lock publication below.
        drop(budget);
        let runtime = self.runtime.lock().await;
        if house_scope {
            let Ok(house) = runtime.house_actor_state(actor, session) else {
                return Err(PvpRefreshFailure::RuntimeBinding);
            };
            if fence.game_session_id != session
                || house.scope != fence.runtime_scope
                || house.generation != fence.scope_ownership_generation
                || house.lease.character_id().as_bytes() != fence.character_id.as_bytes()
                || house.lease.generation() != fence.character_lease_generation
            {
                return Err(PvpRefreshFailure::RuntimeBinding);
            }
        } else if runtime.player_control_facts(actor, session).is_err() {
            return Err(PvpRefreshFailure::RuntimeBinding);
        }
        let mut states = self.states.spell_states.lock().await;
        if generation.is_some_and(|generation| {
            generation != fence.connection_generation.get()
                || !states.current_cooldown_transport(actor, session, generation)
        }) {
            return Err(PvpRefreshFailure::RuntimeBinding);
        }
        states.pvp_locks.retain(|(a, s, _)| {
            runtime.player_control_facts(*a, *s).is_ok()
                || runtime.house_player_control_facts(*a, *s).is_ok()
        });
        lock_mut(&mut states, actor, session);
        if let Some(stored) = stored {
            let now = self.owner_now().get();
            let deadline = |left: crate::durability::pvp_state::PvpRemainingMicros| {
                (left.get() > 0).then(|| {
                    oteryn_simulation_determinism::SemanticTimeMicros::from_micros(
                        now.saturating_add(left.get()),
                    )
                })
            };
            lock_mut(&mut states, actor, session).restore(
                deadline(stored.readmission_remaining.logout),
                deadline(stored.readmission_remaining.pz),
                deadline(stored.readmission_remaining.kill),
            );
        }
        Ok(())
    }
}
pub(in crate::gameplay_transport) struct PvpBlocker<'a> {
    pub inner: &'a dyn crate::map::floor::CellBlocker,
    pub cells: &'a crate::content::NativeEntryMovementCells,
    pub blocked: bool,
}
impl crate::map::floor::CellBlocker for PvpBlocker<'_> {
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
