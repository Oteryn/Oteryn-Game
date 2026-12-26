//! Server-owned eligible-time sampling. The spell lane serializes equipment moves,
//! checkpoints and release; no client command or capability advances these clocks.
use super::task_board::host::ClockCheckpointError;
use super::task_board::host::ComposedFreshAdmission;
use super::task_board::host::Part;
use super::task_board::host::Unsaved;
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::durability::imbuement::{
    ImbuementCheckpoint, ImbuementCheckpointOutcome, ImbuementElapsed,
};
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId};
use oteryn_gameplay_dispatch_core::gameplay_transport::imbuement_clock::ImbuementCheckpointFailure;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::imbuement_clock::{
    FightSource, ImbuementAvailability, ImbuementClock, ImbuementClocks, LiveImbuements,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::LiveWeightOwner;

impl<'a> LiveWeightOwner<'a> for ComposedFreshAdmission<'a, '_, '_> {
    fn live_premium(
        &self,
    ) -> Option<&'a super::spell_premium_coordinator::SpellPremiumCoordinator> {
        self.premium_coordinator
    }

    fn live_imbuements(&self, session: Option<GameSessionId>) -> ImbuementAvailability {
        self.imbuement_availability(session)
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn imbuement_availability(
        &self,
        session: Option<GameSessionId>,
    ) -> ImbuementAvailability {
        let origin = self.clock_origin;
        #[cfg(test)]
        let test_time = self.states.test_owner_time.clone();
        ImbuementAvailability {
            clocks: self.states.timed_items.imbuement_clock_handle(),
            session,
            now: Box::new(move || {
                super::task_board::host::owner_time(
                    origin,
                    #[cfg(test)]
                    &test_time,
                )
                .get()
            }),
        }
    }

    pub(super) fn equipment_move_imbuement_debits(
        &self,
        session: GameSessionId,
        removed: &[[u8; 16]],
    ) -> Vec<ImbuementElapsed> {
        let mut clocks = self.states.timed_items.imbuement_clocks();
        clocks.get_mut(&session).map_or_else(Vec::new, |clock| {
            clock.move_debits(self.owner_now().get(), removed)
        })
    }

    pub(super) fn commit_moved_imbuements(&self, session: GameSessionId, removed: &[[u8; 16]]) {
        if removed.is_empty() {
            return;
        }
        let timed = &self.states.timed_items;
        if let Some(clock) = timed.imbuement_clocks().get_mut(&session) {
            clock.retire_moved_worn(removed);
            clock.revision = timed.next_imbuement_revision();
        }
    }

    /// Prove the staged read still belongs to the same actor, scope, lease and transport.
    pub(super) fn imbuement_fence_scope(
        states: &super::task_board::host::ChannelSpellStates,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        fence: CurrentCharacterItemFence,
    ) -> Option<bool> {
        runtime.owner_fence().ok()?;
        let session = fence.game_session_id;
        let (scope, generation, lease, house) =
            if let Ok(state) = runtime.house_actor_state(actor, session) {
                (state.scope, state.generation, state.lease, true)
            } else {
                // Checkpointing also serves the physically retained reconnect-grace actor.
                let (held_session, lease) = runtime.present_player_lease(actor).ok()?;
                if held_session != session {
                    return None;
                }
                let binding = runtime.binding();
                (
                    binding.runtime_scope(),
                    binding.scope_generation(),
                    lease,
                    false,
                )
            };
        if scope != fence.runtime_scope
            || generation != fence.scope_ownership_generation
            || lease.character_id().as_bytes() != fence.character_id.as_bytes()
            || lease.generation() != fence.character_lease_generation
        {
            return None;
        }
        states
            .current_cooldown_transport(actor, session, fence.connection_generation.get())
            .then_some(house)
    }

    #[cfg(test)]
    pub(super) async fn checkpoint_imbuement_equipment(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        fence: CurrentCharacterGameplayFence,
    ) -> bool {
        self.checkpoint_imbuement_equipment_with_snapshot(actor, session, fence)
            .await
            .is_ok()
    }

    /// Called under the spell lane. A write failure provides a fenced worn sample for
    /// fallback projection. Without a sample, the installed effects are kept.
    pub(super) async fn checkpoint_imbuement_equipment_with_snapshot(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        fence: CurrentCharacterGameplayFence,
    ) -> Result<(), ImbuementCheckpointFailure> {
        'sample: loop {
            if fence.game_session_id != session {
                return Err((ClockCheckpointError::rejected("imbuement session"), None));
            }
            let item_fence = fence.item_fence();
            let timed = &self.states.timed_items;
            let (house, revision) = {
                let (runtime, states) = self.runtime_with_spell_states().await;
                let Some(house) = Self::imbuement_fence_scope(&states, &runtime, actor, item_fence)
                else {
                    return Err((ClockCheckpointError::rejected("imbuement fence"), None));
                };
                let revision = timed
                    .imbuement_clocks()
                    .get(&session)
                    .map(|clock| clock.revision);
                (house, revision)
            };
            let house_origin = house.then(|| *self.channel_id.as_bytes());
            let read_worn = async {
                match house_origin {
                    Some(origin) => {
                        self.root
                            .read_house_worn_imbuements(self.character, self.holder, fence, origin)
                            .await
                    }
                    None => {
                        self.root
                            .read_worn_imbuements(self.character, self.holder, fence)
                            .await
                    }
                }
            };
            #[cfg(test)]
            let observed = if FAIL_NEXT_WORN_IMBUEMENT_READ
                .try_with(|fail| fail.replace(false))
                .unwrap_or(false)
            {
                Err(crate::durability::DurabilityError::Unavailable)
            } else {
                read_worn.await
            };
            #[cfg(not(test))]
            let observed = read_worn.await;
            let (worn, read_error) = match observed {
                Ok(worn) => (Some(worn), None),
                Err(error) => (None, Some(error)),
            };
            let stage = |clock: &mut ImbuementClock| {
                clock
                    .stage_checkpoint(
                        session,
                        self.holder.fact().registration_revision(),
                        fence.connection_generation.get(),
                        self.owner_now().get(),
                    )
                    .map_err(|()| (ClockCheckpointError::rejected("imbuement debit"), None))
            };
            let (mut pending, mut revision) = {
                let (runtime, states) = self.runtime_with_spell_states().await;
                if Self::imbuement_fence_scope(&states, &runtime, actor, item_fence) != Some(house)
                {
                    return Err((
                        ClockCheckpointError::rejected("imbuement sample fence"),
                        None,
                    ));
                }
                let mut clocks = timed.imbuement_clocks();
                if clocks.get(&session).map(|clock| clock.revision) != revision {
                    continue;
                }
                let now = self.owner_now().get();
                let revision = timed.next_imbuement_revision();
                let clock = clocks
                    .entry(session)
                    .or_insert_with(|| ImbuementClock::new(now, revision));
                clock.observe(now, worn);
                clock.revision = revision;
                (stage(clock)?, revision)
            };
            // At most the original batch and one batch of independently accrued use.
            // Further use during either write belongs to the next owner pass.
            let mut attempts = 0;
            while let Some(request) = pending {
                // Imbued items are worn, and no action in memory touches an imbued item.
                let writing = self
                    .states
                    .server_item_write(session, Part::Worn, Unsaved::Overtake);
                let write = self
                    .root
                    .checkpoint_imbuements_in_scope(
                        self.character,
                        self.holder,
                        fence,
                        request.clone(),
                        house_origin,
                    )
                    .await;
                let (runtime, states) = self.runtime_with_spell_states().await;
                if Self::imbuement_fence_scope(&states, &runtime, actor, item_fence) != Some(house)
                {
                    return match write {
                        Ok(_) => Err((
                            ClockCheckpointError::rejected("imbuement write fence"),
                            None,
                        )),
                        Err(error) => Err((error.into(), None)),
                    };
                }
                let mut clocks = timed.imbuement_clocks();
                let Some(clock) = clocks
                    .get_mut(&session)
                    .filter(|clock| clock.revision == revision)
                else {
                    continue 'sample;
                };
                let now = self.owner_now().get();
                match write {
                    Ok(ImbuementCheckpointOutcome::Committed) => {
                        if let Some(writing) = writing {
                            writing.imbuements_debited(&request.changes);
                        }
                        clock.confirm(now, &request);
                    }
                    Ok(ImbuementCheckpointOutcome::StaleWorn(worn)) => {
                        clock.discard_stale_receipt(now, worn);
                    }
                    Err(error) => {
                        clock.fail_write(now);
                        return Err((error.into(), clock.fallback_worn()));
                    }
                }
                revision = timed.next_imbuement_revision();
                clock.revision = revision;
                attempts += 1;
                pending = if attempts == 1 { stage(clock)? } else { None };
            }
            if let Some(error) = read_error {
                return Err((ClockCheckpointError::WornImbuementRead(error), None));
            }
            {
                let clocks = timed.imbuement_clocks();
                let Some(clock) = clocks
                    .get(&session)
                    .filter(|clock| clock.revision == revision)
                else {
                    continue 'sample;
                };
                if !clock.refresh_equipment {
                    return Ok(());
                }
            }
            let refreshed = self
                .refresh_clock_equipment_effects(
                    actor,
                    session,
                    fence.item_fence(),
                    house_origin.is_some(),
                )
                .await
                .and_then(|installed| {
                    (installed || house_origin.is_some())
                        .then_some(())
                        .ok_or_else(|| ClockCheckpointError::rejected("imbuement effects install"))
                });
            // A committed delete has already removed the occurrence from live
            // reads. Publish the same confirmed worn rows if the refresh failed.
            let clocks = timed.imbuement_clocks();
            return ImbuementClock::finish_refresh(
                refreshed,
                clocks
                    .get(&session)
                    .filter(|clock| clock.revision == revision),
            );
        }
    }
}

#[cfg(test)]
tokio::task_local! {
    pub(super) static FAIL_NEXT_WORN_IMBUEMENT_READ: std::cell::Cell<bool>;
}

#[cfg(test)]
impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn seed_pending_imbuement_for_test(
        &self,
        session: GameSessionId,
        pending: ImbuementCheckpoint,
    ) {
        let timed = &self.states.timed_items;
        let mut clocks = timed.imbuement_clocks();
        let mut clock = ImbuementClock::new(0, timed.next_imbuement_revision());
        clock.pending = Some(pending);
        clock.fail_write(0);
        clocks.insert(session, clock);
    }
}
