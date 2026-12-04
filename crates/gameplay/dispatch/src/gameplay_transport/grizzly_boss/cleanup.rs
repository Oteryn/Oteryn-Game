use super::*;
use crate::gameplay_transport::{AdmissionRetryBudget, connection::AdmissionRefusal};
use crate::monster_owner_cycle::respawn_job::RespawnExit;

impl ComposedFreshAdmission<'_, '_, '_> {
    /// The already running boss cadence sweeps at most the thirty qualified room visits.
    /// The database clock decides expiry; owner replacement also returns abandoned visits.
    pub(in crate::gameplay_transport) async fn grizzly_boss_pass(
        &self,
    ) -> Result<bool, RespawnExit> {
        let Some(permit) = self.spell_lane_permit().await else {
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

    async fn grizzly_return_units(&self, permit: &SpellLanePermit) -> Result<bool, RespawnExit> {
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

    async fn grizzly_entry_units(&self, permit: &SpellLanePermit) -> Result<bool, RespawnExit> {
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

    async fn retire_due_grizzly_visit(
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

    /// Checked at fresh admission/resume and before input, through the existing callback
    /// reconciliation hook. A remembered negative read is only a session-local optimization.
    pub(in crate::gameplay_transport) async fn reconcile_grizzly_boss(
        &self,
        session: GameSessionId,
    ) -> bool {
        let pending = match self.states.grizzly_boss.pending.lock() {
            Ok(pending) => pending.get(&session).cloned(),
            Err(_) => {
                crate::gameplay_transport::operator_event("DBG-seam grizzly pending_lock");
                return false;
            }
        };
        if let Some(pending) = pending {
            let Some(permit) = self.spell_lane_permit().await else {
                {
                    crate::gameplay_transport::operator_event(
                        "DBG-seam fn=reconcile_grizzly_boss line=168",
                    );
                    return false;
                }
            };
            if !self.execute_grizzly_boss(&permit, &pending).await {
                {
                    crate::gameplay_transport::operator_event(
                        "DBG-seam fn=reconcile_grizzly_boss line=171",
                    );
                    return false;
                }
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
        let Some(lookup_permit) = self.spell_lane_permit().await else {
            {
                crate::gameplay_transport::operator_event(
                    "DBG-seam fn=reconcile_grizzly_boss line=187",
                );
                return false;
            }
        };
        // Concurrent sessions share the non-blocking holder. Its being busy is
        // not evidence of an unresolved visit; retry only that transient failure.
        let entry = match AdmissionRetryBudget::for_command(self.root)
            .retry_unavailable(async || {
                self.root
                    .pending_grizzly_boss_entry_for_session(self.character, session)
                    .await
                    .map_err(|error| {
                        crate::gameplay_transport::operator_event(&format!(
                            "DBG-seam grizzly raw_err={error:?}"
                        ));
                        match error {
                            CharacterProgressionError::Unavailable(
                                crate::durability::DurabilityError::RootUnavailable,
                            ) => AdmissionRefusal::Unavailable,
                            _ => AdmissionRefusal::Rejected,
                        }
                    })
            })
            .await
        {
            Ok(entry) => entry,
            Err(e) => {
                crate::gameplay_transport::operator_event(&format!(
                    "DBG-seam grizzly lookup_err={e:?}"
                ));
                return false;
            }
        };
        // Expiry and return reconciliation below acquire their own lane permits.
        drop(lookup_permit);
        if let Some(mut entry) = entry {
            let (actor, binding) = {
                let runtime = self.runtime.lock().await;
                let Ok(census) = runtime.positioned_actor_census() else {
                    {
                        crate::gameplay_transport::operator_event(
                            "DBG-seam fn=reconcile_grizzly_boss line=214",
                        );
                        return false;
                    }
                };
                let Some((actor, _, _)) = census
                    .into_iter()
                    .find(|(_, _, current)| *current == Some(session))
                else {
                    {
                        crate::gameplay_transport::operator_event(
                            "DBG-seam fn=reconcile_grizzly_boss line=220",
                        );
                        return false;
                    }
                };
                (actor, runtime.binding())
            };
            if entry.state == GrizzlyBossEntryState::Active
                && (entry.expired || entry.scope_generation != binding.scope_generation())
                && entry.world_id == binding.world_id()
                && Some(entry.channel_id) == binding.channel_id()
            {
                if !matches!(self.grizzly_boss_pass().await, Ok(true)) {
                    {
                        crate::gameplay_transport::operator_event(
                            "DBG-seam fn=reconcile_grizzly_boss line=230",
                        );
                        return false;
                    }
                }
                let current = match self
                    .root
                    .pending_grizzly_boss_entry(self.character, entry.character_id)
                    .await
                {
                    Ok(Some(current)) => current,
                    Ok(None) => return self.remember_grizzly_session(session),
                    Err(_) => {
                        crate::gameplay_transport::operator_event("DBG-seam grizzly current_err");
                        return false;
                    }
                };
                entry = current;
            }
            if entry.state == GrizzlyBossEntryState::ReturnPending {
                let Some(permit) = self.spell_lane_permit().await else {
                    {
                        crate::gameplay_transport::operator_event(
                            "DBG-seam fn=reconcile_grizzly_boss line=245",
                        );
                        return false;
                    }
                };
                if !self
                    .return_grizzly_visit(&permit, actor, session, &entry)
                    .await
                {
                    {
                        crate::gameplay_transport::operator_event(
                            "DBG-seam fn=reconcile_grizzly_boss line=251",
                        );
                        return false;
                    }
                }
            }
        }
        self.remember_grizzly_session(session)
    }

    fn remember_grizzly_session(&self, session: GameSessionId) -> bool {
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
    pub(in crate::gameplay_transport) fn remember_grizzly_return(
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

    pub(super) async fn return_grizzly_visit(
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
        let optional_pvp = match self.special_movement_policy(permit, actor, session).await {
            Ok(policy) => policy,
            Err(busy) => {
                crate::gameplay_transport::flag_busy(busy);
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
        let Some(position) = self.final_last_position(session, actor).await else {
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
