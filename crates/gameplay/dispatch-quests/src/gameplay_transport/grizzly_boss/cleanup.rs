//! Part of `gameplay_transport::grizzly_boss::cleanup`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::durability::character_progression::CharacterProgressionError;
use crate::durability::quest_state::grizzly_boss::{GrizzlyBossEntry, GrizzlyBossEntryState};
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::foundation::{ExactActorRef, GameSessionId};
use crate::gameplay_transport::grizzly_boss::room;
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use crate::monster_owner_cycle::respawn_job::RespawnExit;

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
