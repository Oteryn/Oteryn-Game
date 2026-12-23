//! Source-qualified transport dispatch and retries of the original familiar owner intent.
//! This child uses the existing Channel owners and registered access producer.
use super::super::super::spell_access_facts::{
    CurrentSpellAccessOwner, qualify_raw_owned_cast_facts,
};
use super::super::NativeCastDispatch;
use super::super::native_combat_cast::{CastCaller, authority_error_token};
use super::*;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use oteryn_gameplay_domain::domain::carrier_values::CarrierError;

fn familiar_spell(spell: &crate::spell::SpellDefinition) -> bool {
    matches!(&spell.execution, Execution::NativeProfile(profile)
        if profile.spell()["execution"]["native_behavior"]["key"] == "familiar_summon")
}
/// Upstream FamiliarDeath and the familiar's lifetime expiry have no commercial/config
/// benefit reads. This private producer is usable only with the actual Death receipt or a
/// due expiry of the actual timer lane; its explicit N/A mode is refused by casts and other
/// lifecycle kinds. It neither grants nor denies an unknown Premium capability.
struct EndCleanupSource {
    actor: ExactActorRef,
    session: GameSessionId,
    digest: [u8; 32],
}
impl source_registration::Registered for EndCleanupSource {}
impl CurrentFamiliarSourceOwner for EndCleanupSource {
    fn read_current(
        &self,
        binding: &CastFactsBinding,
        _: u64,
    ) -> Option<CurrentProjection<FamiliarSourceSettings>> {
        if binding.actor != self.actor
            || binding.session != self.session
            || binding.content_digest != self.digest
        {
            return None;
        }
        Some(CurrentProjection {
            binding: binding.clone(),
            authority_revision: binding.character_revision,
            valid_until_micros: u64::MAX,
            value: FamiliarSourceSettings {
                benefit_use: FamiliarBenefitUse::NotApplicableEnd,
                premium: false,
                premium_revision: 0,
                account_at_least_god: false,
                familiar_minutes: 0,
                vip: false,
                vip_reduction_minutes: 0,
                cooldown_rate: 0.0,
            },
        })
    }
}

fn matches_replayed_familiar_profile(
    binding: &[u8],
    profile: &crate::spell::native::CompiledNativeSpell,
) -> bool {
    let Ok(mut saved) = serde_json::from_slice::<serde_json::Value>(binding) else {
        return false;
    };
    let Some(object) = saved.as_object_mut() else {
        return false;
    };
    if object
        .get("source_companion_touches")
        .is_some_and(|v| !v.is_string())
    {
        return false;
    }
    object.remove("source_companion_touches");
    &saved == profile.spell()
}

/// #2199 Codex P1 4303261095: the live familiars the owner's death ends, each at its own
/// lifecycle epoch. An ordinary summon writes no familiar row (FAMILIARS0 F-I1).
fn owner_death_familiar_ends(
    owned: &[crate::foundation::CompanionSnapshot],
) -> Vec<(ExactActorRef, u64)> {
    owned
        .iter()
        .filter(|c| c.state.policy.is_familiar && c.health > 0)
        .map(|c| (c.actor, c.state.lifecycle_epoch))
        .collect()
}

impl ComposedFreshAdmission<'_, '_, '_> {
    /// Periodic real owner issuer of familiar ends: deaths, then due lifetime expiries
    /// (#2199 Codex P2 4302737307). Each one commits through the fenced lifecycle writer
    /// before its familiar is removed.
    pub(in crate::gameplay_transport) async fn drain_familiar_deaths<
        A: CurrentSpellAccessOwner + Sync,
    >(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        access: &A,
    ) -> Result<usize, ()> {
        let deaths = self.drain_dead_familiars(actor, session, access).await;
        let expiries = self
            .drain_due_familiar_expiries(actor, session, access)
            .await;
        Ok(deaths? + expiries?)
    }
    /// #2199 Codex P1 4303261095 (FAMILIARS0 §7: owner dies, removed, 0): before the owner's
    /// respawn, end each live familiar of this session for the owner's death `occurrence`
    /// through the fenced lifecycle writer (remaining 0, row closed) and despawn it only after
    /// that commit. `Err` is a failed or unknown write: the familiar stays present and the
    /// caller keeps the owner dead, so the next cadence tick resumes the retained original.
    /// Another familiar write already in flight settles on its own path and does not hold
    /// the respawn.
    pub(in crate::gameplay_transport) async fn end_familiars_at_owner_death(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        occurrence: crate::durability::character_death::PlayerDeathOccurrence,
    ) -> Result<usize, ()> {
        use crate::spell::companion_lifecycle::FamiliarLifecycleOrigin;
        let ends = {
            let runtime = self.runtime.lock().await;
            let states = self.states.spell_states.lock().await;
            let retained = states
                .pending_familiar_lifecycle
                .iter()
                .find(|p| p.actor == actor && p.session == session);
            match retained.map(|p| p.familiar.binding().origin()) {
                Some(FamiliarLifecycleOrigin::OwnerDeath {
                    occurrence: retained_occurrence,
                    creature,
                    lifecycle_epoch,
                }) if *retained_occurrence == occurrence => vec![(*creature, *lifecycle_epoch)],
                Some(_) => return Ok(0),
                None if states.has_pending_familiar(actor, session) => return Ok(0),
                None => owner_death_familiar_ends(
                    &runtime.owned_companions(actor, session).map_err(|_| ())?,
                ),
            }
        };
        let mut completed = 0;
        for (creature, lifecycle_epoch) in ends {
            if self
                .dispatch_familiar_owner_event(
                    actor,
                    session,
                    FamiliarOwnerEvent::OwnerDeath {
                        occurrence,
                        creature,
                        lifecycle_epoch,
                    },
                    &super::super::super::spell_access_facts::UnavailableAccessOwner,
                )
                .await?
                .is_some()
            {
                completed += 1;
            }
        }
        Ok(completed)
    }
    /// #2199 Codex P2 4302737307: the owner-cadence end of a familiar whose lifetime the
    /// actual timer lane found due. The lane never despawns it; this writes the closed row
    /// (remaining 0, as a death) through the fenced lifecycle writer and despawns only after
    /// that commit. A failed write leaves the familiar present and the lane payload kept,
    /// so the next cadence tick retries; an unknown outcome resumes the retained original.
    async fn drain_due_familiar_expiries<A: CurrentSpellAccessOwner + Sync>(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        access: &A,
    ) -> Result<usize, ()> {
        use crate::spell::companion_lifecycle::FamiliarLifecycleOrigin;
        let now = self.owner_now();
        let expiries = {
            let runtime = self.runtime.lock().await;
            let states = self.states.spell_states.lock().await;
            if states
                .pending_familiars
                .iter()
                .any(|v| v.is_for(actor, session))
                || states
                    .pending_familiar_logouts
                    .iter()
                    .any(|v| v.actor == actor && v.session == session)
            {
                return Err(());
            }
            let retained = states
                .pending_familiar_lifecycle
                .iter()
                .find(|p| p.actor == actor && p.session == session);
            match retained.map(|p| p.familiar.binding().origin()) {
                Some(FamiliarLifecycleOrigin::Expiry {
                    creature,
                    lifecycle_epoch,
                }) => vec![(*creature, *lifecycle_epoch)],
                Some(_) => return Err(()),
                None => states
                    .spell_timers
                    .as_ref()
                    .map(|timers| {
                        timers.due_familiar_expiries(
                            actor,
                            session,
                            crate::foundation::owner_timer::SemanticTimeMicros::from_micros(
                                now.get(),
                            ),
                        )
                    })
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|(creature, epoch)| {
                        runtime.companion_snapshot(*creature).is_ok_and(|live| {
                            live.state.master
                                == Some(crate::foundation::CompanionMaster { actor, session })
                                && live.state.policy.is_familiar
                                && live.state.lifecycle_epoch == *epoch
                        })
                    })
                    .collect(),
            }
        };
        let mut completed = 0;
        for (creature, lifecycle_epoch) in expiries {
            let Some(_) = self
                .dispatch_familiar_owner_event(
                    actor,
                    session,
                    FamiliarOwnerEvent::Expiry {
                        creature,
                        lifecycle_epoch,
                    },
                    access,
                )
                .await?
            else {
                return Err(());
            };
            completed += 1;
        }
        Ok(completed)
    }
    /// The current physical health-zero slot yields an opaque Combat lethal receipt, then
    /// the actual Combat projection; immutable source history is still independently
    /// current-qualified by the lifecycle writer.
    async fn drain_dead_familiars<A: CurrentSpellAccessOwner + Sync>(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        access: &A,
    ) -> Result<usize, ()> {
        let deaths = {
            let runtime = self.runtime.lock().await;
            let states = self.states.spell_states.lock().await;
            if states.has_pending_familiar(actor, session) {
                return Err(());
            }
            runtime
                .dead_owned_familiars(actor, session)
                .map_err(|_| ())?
        };
        let mut completed = 0;
        for dead in deaths {
            let projection = {
                let mut runtime = self.runtime.lock().await;
                let snapshot = runtime
                    .companion_snapshot_including_dead(dead)
                    .map_err(|_| ())?;
                if snapshot.health != 0
                    || snapshot.state.master
                        != Some(crate::foundation::CompanionMaster { actor, session })
                    || !snapshot.state.policy.is_familiar
                {
                    return Err(());
                }
                runtime
                    .assert_actor_spell_unreserved(dead)
                    .map_err(|_| ())?;
                let mut combat = runtime.borrow_combat_death();
                let lethal = combat.committed_lethal_receipt(dead).map_err(|_| ())?;
                combat
                    .project_committed_lethal(lethal)
                    .map_err(|_| ())?
                    .clone()
            };
            let Some(_) = self
                .dispatch_familiar_owner_event(
                    actor,
                    session,
                    FamiliarOwnerEvent::Death(&projection),
                    access,
                )
                .await?
            else {
                return Err(());
            };
            completed += 1;
        }
        Ok(completed)
    }
    /// The selected source family owns its terminal disposition. Unknown durable outcomes
    /// never produce a terminal wire rejection while the original intent remains retained.
    pub(in crate::gameplay_transport) async fn cast_native_familiar<
        A: CurrentSpellAccessOwner + Sync,
    >(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        command_id: u64,
        intent: &SpellCastIntent,
        access: &A,
        caller: CastCaller,
    ) -> NativeCastDispatch {
        let Some((spell, active_spell)) = self.spells.source_indexed(intent.spell) else {
            return NativeCastDispatch::NotApplicable;
        };
        if !familiar_spell(spell) {
            return NativeCastDispatch::NotApplicable;
        }
        self.cast_native_familiar_inner(
            actor,
            session,
            command_id,
            intent,
            access,
            active_spell,
            caller,
            None,
        )
        .await
    }

    /// Takes the lane first (§1.2) unless a resolver already holds it and passes it in.
    #[allow(clippy::too_many_arguments)]
    async fn cast_native_familiar_inner<A: CurrentSpellAccessOwner + Sync>(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        command_id: u64,
        intent: &SpellCastIntent,
        access: &A,
        active_spell: bool,
        caller: CastCaller,
        lane: Option<&mut SpellLanePermit>,
    ) -> NativeCastDispatch {
        let mut acquired;
        let permit = match lane {
            Some(permit) => permit,
            None => {
                acquired = match self.cast_spell_lane_permit().await {
                    Ok(permit) => permit,
                    Err(error) => {
                        let error = error.into();
                        let (Some(content), Ok(command)) = (
                            self.active_generation
                                .and_then(|active| active.native_gameplay()),
                            CommandId::new(command_id),
                        ) else {
                            return caller
                                .keep_pending("familiar_lane", authority_error_token(&error));
                        };
                        return self
                            .settle_unreached_cast(
                                caller,
                                "familiar_lane",
                                &error,
                                actor,
                                CommandRef::new(session, command),
                                content,
                            )
                            .await;
                    }
                };
                &mut acquired
            }
        };
        let result = self
            .dispatch_familiar_inner(
                permit,
                actor,
                session,
                command_id,
                intent,
                access,
                active_spell,
            )
            .await;
        if self
            .states
            .spell_states
            .lock()
            .await
            .pending_familiars
            .iter()
            .any(|p| p.is_for(actor, session))
        {
            return caller.keep_pending("familiar_pass", "original_unsettled");
        }
        if let Some(outcome) = result {
            return NativeCastDispatch::Outcome(outcome);
        }
        // The pass ended without an answer, possibly before it looked for a committed cast of
        // this command. Only a command with no committed or uncertain original is refused.
        // An actor that left its slot, or serves another session, has no original to settle.
        let stale = matches!(
            self.runtime
                .lock()
                .await
                .player_control_facts(actor, session),
            Err(CarrierError::StaleActorGeneration | CarrierError::PlayerReservationMismatch)
        );
        if caller == CastCaller::Foreground
            && !stale
            && let Some(content) = self
                .active_generation
                .and_then(|active| active.native_gameplay())
            && let Ok(command) = CommandId::new(command_id)
        {
            return self
                .refuse_unstarted_native_cast(
                    "familiar_pass",
                    actor,
                    CommandRef::new(session, command),
                    content,
                )
                .await;
        }
        NativeCastDispatch::Outcome(SpellCastOutcome::rejected())
    }

    /// Resumes a parked familiar attempt on its own retained retry path under the held lane
    /// (§1.6), like `resolve_parked_native`. The caller moved the attempt into the caster's
    /// marker.
    pub(in crate::gameplay_transport) async fn resolve_parked_familiar(
        &self,
        permit: &mut SpellLanePermit,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> &'static str {
        let original = super::super::PendingSpellMarker::take_original(
            &mut self.states.spell_states.lock().await.pending_familiars,
            actor,
            session,
        );
        let Some((command, intent)) = original else {
            return "consumed";
        };
        let access = self.refresh_spell_access(actor, session).await;
        let active_spell = self
            .spells
            .source_indexed(intent.spell)
            .is_some_and(|(_, active)| active);
        let dispatch = self
            .cast_native_familiar_inner(
                actor,
                session,
                command,
                &intent,
                &*access,
                active_spell,
                CastCaller::Reconcile,
                Some(permit),
            )
            .await;
        let leftover = {
            let mut states = self.states.spell_states.lock().await;
            super::super::PendingSpellMarker::take_attempt(
                &mut states.pending_familiars,
                actor,
                session,
            )
        };
        if let Some(attempt) = leftover {
            permit
                .open_commit_window(attempt, UnresolvedSpellCommit::park_familiar)
                .park();
        }
        super::super::native_combat_cast::dispatch_outcome_token(&dispatch)
    }

    /// Must run before control-loss commits or detaches the current player owner. Retrying
    /// uses the private original command, target and aim; neither a new wire intent nor a
    /// regenerated occurrence can replace an uncertain paid cast.
    pub(in crate::gameplay_transport) async fn reconcile_pending_familiar_for_control_loss<
        A: CurrentSpellAccessOwner + Sync,
    >(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        access: &A,
    ) -> Option<NativeCastDispatch> {
        let original = {
            let states = self.states.spell_states.lock().await;
            states
                .pending_familiars
                .iter()
                .find(|p| p.is_for(actor, session))
                .map(|p| (p.command.command_id().get(), p.intent))
        };
        if let Some((command, intent)) = original {
            return Some(
                self.cast_native_familiar(
                    actor,
                    session,
                    command,
                    &intent,
                    access,
                    CastCaller::Reconcile,
                )
                .await,
            );
        }
        let original = {
            let states = self.states.spell_states.lock().await;
            states
                .pending_familiar_lifecycle
                .iter()
                .find(|p| p.actor == actor && p.session == session)
                .cloned()
        }?;
        match self
            .reconcile_original_familiar_lifecycle(original, access)
            .await
        {
            Ok(_) => {
                let runtime = self.runtime.lock().await;
                let states = self.states.spell_states.lock().await;
                Some(NativeCastDispatch::Outcome(SpellCastOutcome {
                    refusal_detail: None,
                    disposition: SpellCastDisposition::Cast,
                    vitals: super::super::observe_vitals(&runtime, &states, actor, session),
                }))
            }
            Err(()) => {
                let states = self.states.spell_states.lock().await;
                if states.has_pending_familiar(actor, session) {
                    Some(NativeCastDispatch::Pending)
                } else {
                    Some(NativeCastDispatch::Outcome(SpellCastOutcome::rejected()))
                }
            }
        }
    }

    /// Resume the already sealed owner event without reconstructing an admission, XP
    /// or lethal receipt from historical IDs. Its frozen source origin remains original.
    async fn reconcile_original_familiar_lifecycle<A: CurrentSpellAccessOwner + Sync>(
        &self,
        original: PreparedFamiliarLifecycle,
        access: &A,
    ) -> Result<crate::spell::companion_lifecycle::LifecycleFamiliarApplyReceipt, ()> {
        let actor = original.actor;
        let session = original.session;
        let content = self
            .active_generation
            .and_then(|a| a.native_gameplay())
            .ok_or(())?;
        if original.settings.value.benefit_use == FamiliarBenefitUse::NotApplicableEnd {
            let owned = self
                .read_familiar_lifecycle_inputs(
                    actor,
                    session,
                    content,
                    &super::super::super::spell_access_facts::UnavailableAccessOwner,
                )
                .await?;
            let source = EndCleanupSource {
                actor,
                session,
                digest: content.source_digest(),
            };
            let mut runtime = self.runtime.lock().await;
            let mut states = self.states.spell_states.lock().await;
            return self
                .finish_familiar_lifecycle(
                    &mut runtime,
                    &mut states,
                    original,
                    owned.binding(),
                    &source,
                    &mut FamiliarFinishProgress::default(),
                )
                .await
                .map_err(|_| ());
        }
        let config = content.familiar_config().ok_or(())?;
        let (spell, true) = self.spells.source_indexed(original.spell_index).ok_or(())? else {
            return Err(());
        };
        if !familiar_spell(spell) {
            return Err(());
        }
        let owned = self
            .read_familiar_lifecycle_inputs(actor, session, content, access)
            .await?;
        let fence =
            crate::gameplay_transport::character_gameplay_fence::current(self, session, false)
                .await
                .ok_or(())?;
        let group = {
            let runtime = self.runtime.lock().await;
            if !current_owner(&runtime, &fence, actor, session) {
                return Err(());
            }
            self.root
                .initialize_familiar_group(self.character, self.holder, fence)
                .await
                .map_err(|_| ())?
        };
        let administrative = PersistedFamiliarGroupOwner::from_observed(group);
        let source = FamiliarSourceAdapter {
            config,
            premium: access,
            administrative: &administrative,
        };
        let mut runtime = self.runtime.lock().await;
        let mut states = self.states.spell_states.lock().await;
        let retained = states
            .pending_familiar_lifecycle
            .iter()
            .find(|p| p.actor == actor && p.session == session)
            .ok_or(())?;
        if retained.familiar.binding() != original.familiar.binding()
            || retained.before != original.before
            || runtime.content_pin().server_artifact_digest() != content.source_digest()
        {
            return Err(());
        }
        self.finish_familiar_lifecycle(
            &mut runtime,
            &mut states,
            original,
            owned.binding(),
            &source,
            &mut FamiliarFinishProgress::default(),
        )
        .await
        .map_err(|_| ())
    }

    #[allow(clippy::too_many_arguments)]
    async fn dispatch_familiar_inner<A: CurrentSpellAccessOwner + Sync>(
        &self,
        permit: &mut SpellLanePermit,
        actor: ExactActorRef,
        session: GameSessionId,
        command_id: u64,
        intent: &SpellCastIntent,
        access: &A,
        active_spell: bool,
    ) -> Option<SpellCastOutcome> {
        if !active_spell
            || command_id == 0
            || intent.target != SpellTarget::None
            || intent.aim_at_target
        {
            return Some(SpellCastOutcome::rejected());
        }
        {
            let states = self.states.spell_states.lock().await;
            if states.pending_familiars.iter().any(|p| {
                p.is_for(actor, session)
                    && (p.command.command_id().get() != command_id || p.intent != *intent)
            }) {
                return None;
            }
            // An unrelated uncertain source transaction may not be overtaken by a new cast.
            if states.has_pending_familiar(actor, session)
                && !states
                    .pending_familiars
                    .iter()
                    .any(|p| p.is_for(actor, session))
            {
                return None;
            }
        }
        let active = self.active_generation?;
        let content = active.native_gameplay()?;
        let config = content.familiar_config()?;
        if config.source_digest() != content.source_digest() {
            return None;
        }
        let fence =
            crate::gameplay_transport::character_gameplay_fence::current(self, session, false)
                .await?;
        let command = CommandRef::new(session, CommandId::new(command_id).ok()?);
        // Complete already-installed replay using the real physical owner ledger. No new
        // cost, familiar allocation or eligibility evaluation follows an exact replay.
        {
            let mut runtime = self.runtime.lock().await;
            let mut states = self.states.spell_states.lock().await;
            if !current_owner(&runtime, &fence, actor, session)
                || runtime.content_pin().server_artifact_digest() != content.source_digest()
            {
                return None;
            }
            let attacker =
                crate::foundation::CharacterId::decode(fence.character_id.as_bytes()).ok()?;
            if let Some(batch) = runtime
                .retained_spell_batch(actor, attacker, fence.character_lease_generation, command)
                .ok()?
            {
                let (spell, _) = self.spells.source_indexed(intent.spell)?;
                let Execution::NativeProfile(profile) = &spell.execution else {
                    return None;
                };
                // Familiar casts accept only target=None/aim=false above. Their original
                // ledger binds the complete exact profile rather than legacy spell IDs.
                // The genuine original ledger retains the full qualified source touch
                // list. Replay compares source identity and accepts no new touch request.
                if !matches_replayed_familiar_profile(&batch.binding, profile) {
                    return Some(SpellCastOutcome::rejected());
                }
                let staged = runtime.stage_spell_batch(&batch).ok()?;
                if staged.will_apply() {
                    return None;
                }
                super::super::commit_owner_batch(&mut runtime, &mut states, staged, None).ok()?;
                return Some(SpellCastOutcome {
                    refusal_detail: None,
                    disposition: SpellCastDisposition::Cast,
                    vitals: super::super::observe_vitals(&runtime, &states, actor, session),
                });
            }
        }
        let item_fence = CurrentCharacterItemFence {
            character_id: fence.character_id,
            game_session_id: session,
            connection_generation: fence.connection_generation,
            character_lease_generation: fence.character_lease_generation,
            runtime_scope: fence.runtime_scope,
            scope_ownership_generation: fence.scope_ownership_generation,
        };
        let raw = self
            .root
            .read_cast_durable_facts(
                self.character,
                self.holder,
                &item_fence,
                command,
                content.source_digest(),
            )
            .await
            .ok()?;
        let owned = {
            let runtime = self.runtime.lock().await;
            let states = self.states.spell_states.lock().await;
            if !current_owner(&runtime, &fence, actor, session) {
                return None;
            }
            let state = states.get(&runtime, actor, session)?;
            let retry_access = FamiliarRetryAccess {
                owner: access,
                original_retained: states.pending_familiars.iter().any(|p| {
                    p.is_for(actor, session)
                        && p.command.command_id().get() == command_id
                        && p.intent == *intent
                }),
            };
            qualify_raw_owned_cast_facts(
                &raw,
                command,
                &item_fence,
                &runtime,
                actor,
                state,
                active,
                &retry_access,
                self.owner_now().get(),
            )
            .ok()?
        };
        // Administrative state has an explicit source bootstrap and current SQL fence.
        // Missing Premium/learning evidence remains unavailable in the registered adapter.
        let group = {
            let runtime = self.runtime.lock().await;
            if !current_owner(&runtime, &fence, actor, session) {
                return None;
            }
            self.root
                .initialize_familiar_group(self.character, self.holder, fence)
                .await
                .ok()?
        };
        let administrative = PersistedFamiliarGroupOwner::from_observed(group);
        let source = FamiliarSourceAdapter {
            config,
            premium: access,
            administrative: &administrative,
        };
        self.cast_durable_familiar(
            permit, actor, session, command_id, intent, content, &owned, &source,
        )
        .await
    }

    /// Advance and Death callers supply the real committed XP or lethal owner receipt; an
    /// Expiry caller, a due expiry of the actual timer lane.
    /// No client event, synthetic cast command or guessed commercial permission is accepted.
    pub(in crate::gameplay_transport) async fn dispatch_familiar_owner_event<
        A: CurrentSpellAccessOwner + Sync,
    >(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        event: FamiliarOwnerEvent<'_>,
        access: &A,
    ) -> Result<Option<crate::spell::companion_lifecycle::LifecycleFamiliarApplyReceipt>, ()> {
        let Some(content) = self.active_generation.and_then(|a| a.native_gameplay()) else {
            return Ok(None);
        };
        if matches!(
            event,
            FamiliarOwnerEvent::Death(_)
                | FamiliarOwnerEvent::Expiry { .. }
                | FamiliarOwnerEvent::OwnerDeath { .. }
        ) {
            let owned = self
                .read_familiar_lifecycle_inputs(
                    actor,
                    session,
                    content,
                    &super::super::super::spell_access_facts::UnavailableAccessOwner,
                )
                .await?;
            let vocation =
                crate::spell::Vocation::from_key(owned.durable_build().vocation()).ok_or(())?;
            let Some(index) = self.active_familiar_index(base_familiar_vocation(vocation)) else {
                return Ok(None);
            };
            let source = EndCleanupSource {
                actor,
                session,
                digest: content.source_digest(),
            };
            return self
                .apply_familiar_owner_event(
                    actor, session, index, event, content, &owned, &source, None,
                )
                .await
                .map(Some)
                .map_err(|_| ());
        }
        let config = content.familiar_config().ok_or(())?;
        let owned = self
            .read_familiar_lifecycle_inputs(actor, session, content, access)
            .await?;
        let vocation =
            crate::spell::Vocation::from_key(owned.durable_build().vocation()).ok_or(())?;
        let Some(index) = self.active_familiar_index(base_familiar_vocation(vocation)) else {
            return Ok(None);
        };
        let fence =
            crate::gameplay_transport::character_gameplay_fence::current(self, session, false)
                .await
                .ok_or(())?;
        let group = {
            let runtime = self.runtime.lock().await;
            if !current_owner(&runtime, &fence, actor, session) {
                return Err(());
            }
            self.root
                .initialize_familiar_group(self.character, self.holder, fence)
                .await
                .map_err(|_| ())?
        };
        let administrative = PersistedFamiliarGroupOwner::from_observed(group);
        let source = FamiliarSourceAdapter {
            config,
            premium: access,
            administrative: &administrative,
        };
        self.apply_familiar_owner_event(
            actor, session, index, event, content, &owned, &source, None,
        )
        .await
        .map(Some)
        .map_err(|_| ())
    }

    /// #2199 Codex P2 4302041461: the owner-cadence return of a familiar this session's Login
    /// stored because no tile was free. Each due attempt first checks for a free tile under
    /// the held owner, then replays the source Login recreation through the fenced lifecycle
    /// writer with the stored remaining lifetime: it creates only from the waiting row of this
    /// lifecycle at its epoch, never doubles a present familiar and restores no cooldown
    /// again. A failed attempt leaves the row waiting (an unknown outcome resumes the retained
    /// original) and retries after a backoff; the next Login still returns it.
    pub(in crate::gameplay_transport) async fn retry_waiting_familiar_return<
        A: CurrentSpellAccessOwner + Sync,
    >(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        access: &A,
    ) -> Result<bool, ()> {
        use crate::spell::companion_lifecycle::{
            FamiliarLifecycleOrigin, familiar_return_admissible,
            familiar_return_placement_available, familiar_return_within_summon_cap,
        };
        let now = self.owner_now().get();
        {
            let runtime = self.runtime.lock().await;
            let mut states = self.states.spell_states.lock().await;
            prune_familiar_returns(&runtime, &mut states);
            let Some(index) = states
                .spell_timers
                .as_ref()
                .and_then(|t| t.familiar_return_due(actor, session, now))
            else {
                return Ok(false);
            };
            let retained = states.pending_familiar_lifecycle.iter().any(|p| {
                p.actor == actor
                    && p.session == session
                    && matches!(
                        p.familiar.binding().origin(),
                        FamiliarLifecycleOrigin::Return { .. }
                    )
            });
            if !retained {
                let Some((spell, true)) = self.spells.source_indexed(index) else {
                    return Ok(false);
                };
                let Execution::NativeProfile(profile) = &spell.execution else {
                    return Ok(false);
                };
                // #2199 Codex P1 4302326065: a full owned-summon census keeps it waiting.
                if states.has_pending_familiar(actor, session)
                    || !runtime
                        .owned_companions(actor, session)
                        .is_ok_and(|owned| familiar_return_within_summon_cap(owned.len()))
                    || !familiar_return_placement_available(
                        &runtime,
                        self.movement_cells(),
                        profile,
                        actor,
                    )
                {
                    return Ok(false);
                }
            }
        }
        let result = self
            .dispatch_familiar_owner_event(actor, session, FamiliarOwnerEvent::Return, access)
            .await;
        let returned = matches!(&result, Ok(Some(receipt)) if receipt.creature().is_some());
        // A row no longer waiting for this lifecycle (returned, replaced or ended) ends the
        // retry; any other failure keeps it for the backoff.
        let waiting = !returned
            && match crate::gameplay_transport::character_gameplay_fence::current(
                self, session, false,
            )
            .await
            {
                Some(fence) => {
                    let writer =
                        crate::durability::character_familiar::FamiliarLifecycleWriter::from_fence(
                            &fence,
                        );
                    match (
                        writer,
                        self.root
                            .read_character_familiar_state(self.character, fence.character_id)
                            .await,
                    ) {
                        (Ok(writer), Ok(loaded)) => familiar_return_admissible(
                            loaded.state(),
                            loaded.checkpoint_committed_at_ms(),
                            &writer,
                            loaded.state().lifecycle_epoch,
                        ),
                        _ => true,
                    }
                }
                None => true,
            };
        {
            let _runtime = self.runtime.lock().await;
            let mut states = self.states.spell_states.lock().await;
            let retained = states
                .pending_familiar_lifecycle
                .iter()
                .any(|p| p.actor == actor && p.session == session);
            if let Some(timers) = states.spell_timers.as_mut() {
                if !waiting && !retained {
                    timers.clear_familiar_return(actor, session);
                } else if let Some(index) = timers.familiar_return_due(actor, session, now) {
                    let _ = timers.schedule_familiar_return(
                        actor,
                        session,
                        index,
                        now.saturating_add(FAMILIAR_RETURN_RETRY_MICROS),
                    );
                }
            }
        }
        result.map(|_| returned)
    }
}

/// Backoff between failed returns of one stored familiar, so an unavailable owner or store is
/// not re-read on every 1000 ms cadence tick.
const FAMILIAR_RETURN_RETRY_MICROS: u64 = 10_000_000;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    #![allow(clippy::expect_used, clippy::unwrap_used)]
    use super::*;

    fn profile(name: &str) -> crate::spell::native::CompiledNativeSpell {
        let catalog: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../tools/content-schema/spell-authoring/samples/native-spell-profiles.json"
        ))
        .expect("canonical source-qualified catalog");
        let row = catalog["profiles"]
            .as_array()
            .expect("profiles")
            .iter()
            .find(|v| v["name"] == name)
            .expect("source profile");
        crate::spell::native::spell_from_bundle(
            &serde_json::json!({"spell":row["spell"]}),
            &row["dependencies"],
        )
        .expect("canonical profile qualifies")
    }

    #[test]
    fn exact_installed_familiar_replay_cannot_substitute_source_profile_or_extra_binding() {
        let knight = profile("Knight familiar");
        let druid = profile("Druid familiar");
        let mut value = knight.spell().clone();
        value.as_object_mut().expect("spell object").insert(
            "source_companion_touches".into(),
            serde_json::json!("actual-owner-touch-seal-fixture"),
        );
        let bytes = serde_json::to_vec(&value).expect("ledger binding");
        assert!(matches_replayed_familiar_profile(&bytes, &knight));
        assert!(!matches_replayed_familiar_profile(&bytes, &druid));
        value["source_companion_touches"] = serde_json::json!([]);
        assert!(!matches_replayed_familiar_profile(
            &serde_json::to_vec(&value).unwrap(),
            &knight
        ));
        value["source_companion_touches"] = serde_json::json!("actual-owner-touch-seal-fixture");
        value["unexpected_source"] = serde_json::json!(true);
        assert!(!matches_replayed_familiar_profile(
            &serde_json::to_vec(&value).unwrap(),
            &knight
        ));
        assert!(!matches_replayed_familiar_profile(b"[]", &knight));
        assert!(!matches_replayed_familiar_profile(b"invalid json", &knight));
    }

    #[test]
    fn source_death_cleanup_does_not_read_commercial_benefits_but_requires_matching_owner_and_creature()
     {
        use oteryn_gameplay_spell_rules::native_companions::{
            CompanionFacts, CompanionPlan, FamiliarAction, FamiliarFacts, plan,
        };
        let source = profile("Knight familiar");
        let params = &source.spell()["execution"]["native_behavior"]["parameters"];
        // Explicit N/A representations for source inputs the Death branch never reads;
        // this pure case grants no Premium or live actor capability.
        let mut facts = FamiliarFacts {
            event: FamiliarEvent::FamiliarDeath,
            vocation: "knight".into(),
            premium: false,
            level: 0,
            account_at_least_god: false,
            owned_summons: 0,
            spawn_room: false,
            chosen_look: 0,
            has_vocation_look: false,
            owner_current_speed: 0,
            familiar_base_speed: 0,
            familiar_minutes: 0,
            vip: false,
            vip_reduction_minutes: 0,
            cooldown_rate: 0.0,
            now_unix: 1000,
            saved_expiry_unix: 2000,
            last_logout_unix: 0,
            owner_present: true,
            creature_present: true,
            creature_name: "Knight familiar".into(),
            matching_summon_ids: Vec::new(),
            dx: 0,
            dy: 0,
            dz: 0,
            owner_tile_is_teleport: false,
        };
        let expected = CompanionPlan::Familiar(vec![
            FamiliarAction::StoreExpiry(1000),
            FamiliarAction::CancelAndResetWarnings,
        ]);
        assert_eq!(
            plan(params, &CompanionFacts::Familiar(facts.clone())).unwrap(),
            expected
        );
        facts.premium = true;
        facts.level = 1000;
        facts.account_at_least_god = true;
        facts.vip = true;
        facts.familiar_minutes = 30;
        facts.cooldown_rate = 1.0;
        assert_eq!(
            plan(params, &CompanionFacts::Familiar(facts.clone())).unwrap(),
            expected
        );
        facts.owner_present = false;
        assert_eq!(
            plan(params, &CompanionFacts::Familiar(facts.clone())).unwrap(),
            CompanionPlan::Familiar(Vec::new())
        );
        facts.owner_present = true;
        facts.creature_name = "Unrelated creature".into();
        assert_eq!(
            plan(params, &CompanionFacts::Familiar(facts)).unwrap(),
            CompanionPlan::Familiar(Vec::new())
        );
    }
}
