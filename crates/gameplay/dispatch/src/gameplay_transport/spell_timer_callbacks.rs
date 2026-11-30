//! Delayed source callbacks read fresh real caster owners before the due owner turn.
use super::super::ComposedFreshAdmission;
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::GameSessionState;
use crate::spell::delayed_execution::{Error, FireReport, NativeAiTimerSource, TimerPayload};
use crate::spell::ordinary_timer::OrdinaryCastBinding;
use crate::spell::{Execution, SpellBook};
#[path = "spell_strike_callbacks.rs"]
mod strikes;

#[derive(Clone)]
enum DueSource {
    Native(NativeAiTimerSource),
    Ordinary(OrdinaryCastBinding),
}
impl DueSource {
    fn caster(&self) -> crate::foundation::ExactActorRef {
        match self {
            Self::Native(s) => s.caster,
            Self::Ordinary(s) => s.caster,
        }
    }
    fn attacker(&self) -> crate::foundation::CharacterId {
        match self {
            Self::Native(s) => s.attacker,
            Self::Ordinary(s) => s.attacker,
        }
    }
    fn command(&self) -> crate::foundation::CommandRef {
        match self {
            Self::Native(s) => s.command,
            Self::Ordinary(s) => s.command,
        }
    }
    fn active(&self, book: &SpellBook, runtime: &crate::foundation::ChannelRuntimeV1) -> bool {
        match self {
            Self::Native(s) => active_profile(book, s),
            Self::Ordinary(s) => s.active(book, runtime),
        }
    }
    fn same_source(&self, other: &Self) -> bool {
        if self.caster() != other.caster()
            || self.attacker() != other.attacker()
            || self.command() != other.command()
        {
            return false;
        }
        match (self, other) {
            (Self::Native(a), Self::Native(b)) => a.spell.spell() == b.spell.spell(),
            (Self::Ordinary(a), Self::Ordinary(b)) => {
                a.source == b.source
                    && a.content_digest == b.content_digest
                    && a.parent_binding == b.parent_binding
            }
            _ => false,
        }
    }
    fn matches_payload(&self, payload: &TimerPayload) -> bool {
        let binding = payload.binding();
        if self.caster() != binding.caster
            || self.attacker() != binding.attacker
            || self.command() != binding.command
        {
            return false;
        }
        match (self, payload) {
            (
                Self::Native(source),
                TimerPayload::Strike(crate::spell::delayed_execution::SavedStrike {
                    binding: saved,
                    ..
                }),
            ) => source.spell.spell() == saved.spell.spell(),
            (Self::Native(source), TimerPayload::NativeOwnerEffect(saved)) => {
                source.spell.spell() == saved.binding.spell.spell()
            }
            (Self::Ordinary(source), TimerPayload::OrdinaryCombat(saved)) => {
                source.source == saved.binding.source
                    && source.content_digest == saved.binding.content_digest
                    && source.parent_binding == saved.binding.parent_binding
            }
            _ => false,
        }
    }
}
struct QualifiedCaster {
    source: DueSource,
    lease: u64,
    fence: crate::durability::item_transfer::CurrentCharacterItemFence,
}
fn active_profile(book: &SpellBook, source: &NativeAiTimerSource) -> bool {
    let mut index = 1u32;
    while let Some(number) = std::num::NonZeroU32::new(index) {
        let Some((spell, active)) = book.source_indexed(number) else {
            return false;
        };
        if active
            && matches!(&spell.execution,Execution::NativeProfile(profile) if profile.spell()==source.spell.spell())
        {
            return true;
        }
        let Some(next) = index.checked_add(1) else {
            return false;
        };
        index = next;
    }
    false
}
/// Constructed only from this Channel's actual committed timer lane while its
/// physical/state locks are held. No client or saved value can construct SQL authority.
struct DueEvidence<'a> {
    runtime: &'a crate::foundation::ChannelRuntimeV1,
    timer: &'a crate::spell::delayed_execution::SpellTimerOwner,
    saved: &'a crate::spell::ordinary_timer::SavedOrdinaryCombat,
    lease: u64,
    now: crate::foundation::owner_timer::SemanticTimeMicros,
    spell: crate::durability::item_mint::TypedDefinitionRef,
}
impl crate::durability::spell_item_transaction::due_read_seal::Sealed for DueEvidence<'_> {}
impl crate::durability::spell_item_transaction::CommittedSpellDueEvidence for DueEvidence<'_> {
    fn command(&self) -> crate::foundation::CommandRef {
        self.saved.binding.command
    }
    fn caster_placement_identity(&self) -> [u8; 16] {
        self.saved.binding.caster.placement_identity()
    }
    fn spell(&self) -> &crate::durability::item_mint::TypedDefinitionRef {
        &self.spell
    }
    fn content_digest(&self) -> [u8; 32] {
        self.saved.binding.content_digest
    }
    fn verify_current_retained_source(&self) -> Result<(), &'static str> {
        if !self
            .timer
            .contains_due_ordinary_source(self.runtime, self.saved, self.now)
            || !self.saved.current_target(self.runtime)
        {
            return Err("current committed timer source missing");
        }
        match self.runtime.retained_spell_batch(
            self.saved.binding.caster,
            self.saved.binding.attacker,
            self.lease,
            self.saved.binding.command,
        ) {
            Ok(Some(original)) if original.binding == self.saved.binding.parent_binding => Ok(()),
            // The bounded physical history may have evicted this original command.
            // The actual installed lane and independently verified committed SQL
            // cost receipt remain required; this branch never issues authority alone.
            Err(crate::spell::combat_batch::Error::StaleCommand) => Ok(()),
            _ => Err("original physical source history conflicts"),
        }
    }
}
fn validate_numeric_predecessor(
    runtime: &crate::foundation::ChannelRuntimeV1,
    states: &super::ChannelSpellStates,
    saved: &crate::spell::ordinary_timer::SavedOrdinaryCombat,
) -> Result<(), Error> {
    let resolved = saved.resolved.as_ref().ok_or(Error::InvalidPayload)?;
    let state = states
        .get(
            runtime,
            saved.binding.caster,
            saved.binding.command.game_session_id(),
        )
        .ok_or(Error::StaleOwner)?;
    resolved
        .magnitude
        .validate_current_with_lookup(
            runtime,
            state,
            resolved.owned.magnitude().ok_or(Error::InvalidPayload)?,
            &|actor| {
                states
                    .actors
                    .iter()
                    .find(|(exact, session, _)| {
                        *exact == actor && states.get(runtime, *exact, *session).is_some()
                    })
                    .map(|(_, _, state)| state)
            },
        )
        .map_err(|_| Error::StaleOwner)
}
fn apply_due_under_current_owners(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    runtime: &mut crate::foundation::ChannelRuntimeV1,
    states: &mut super::ChannelSpellStates,
    casters: &[QualifiedCaster],
    now: oteryn_simulation_determinism::SemanticTimeMicros,
    content: &crate::content::native_gameplay::NativeGameplayState,
    attack: &mut super::super::attack::ChannelAttackStates,
) -> Result<FireReport, Error> {
    let proofs = states
        .spell_timers
        .as_ref()
        .map(|timer| {
            timer.due_ordinary_payloads(
                crate::foundation::owner_timer::SemanticTimeMicros::from_micros(now.get()),
            )
        })
        .unwrap_or_default();
    // Stale exact targets are cancelled by the current lane below. Their visual
    // holds have no applied physical receipt and are released in this same turn.
    for saved in proofs.iter().filter(|saved| !saved.current_target(runtime)) {
        if let (Some(resolved), Some(outbox)) = (&saved.resolved, states.presentations.as_mut()) {
            outbox.release_definitely_uncommitted(&resolved.presentation);
        }
    }
    let strikes = states
        .spell_timers
        .as_ref()
        .map(|timer| {
            timer.due_strikes(
                crate::foundation::owner_timer::SemanticTimeMicros::from_micros(now.get()),
            )
        })
        .unwrap_or_default();
    for saved in strikes.iter().filter(|s| {
        runtime
            .player_control_facts(s.binding.caster, s.binding.command.game_session_id())
            .is_err()
    }) {
        if let (Some(resolved), Some(outbox)) = (&saved.resolved, states.presentations.as_mut()) {
            outbox.release_definitely_uncommitted(&resolved.presentation);
        }
    }
    let stamp = runtime.issue_owner_work().map_err(|_| Error::StaleOwner)?;
    let Some(mut timer) = states.spell_timers.take() else {
        return Ok(FireReport::default());
    };
    struct Clock(crate::foundation::owner_timer::SemanticTimeMicros);
    impl crate::foundation::owner_timer::OwnerClock for Clock {
        fn now(&self) -> crate::foundation::owner_timer::SemanticTimeMicros {
            self.0
        }
    }
    let mut context = super::owner_commit::DueCharmCommit {
        states,
        attack,
        content,
        catalogue: owner.imported_charms,
    };
    let report = timer.fire_one_due_current_with_context(
        runtime,
        &Clock(crate::foundation::owner_timer::SemanticTimeMicros::from_micros(now.get())),
        stamp,
        &mut context,
        |runtime, context, payload, occurrence, due, _| {
            let states = &*context.states;
            let binding = payload.binding();
            let current = casters
                .iter()
                .find(|c| c.source.matches_payload(payload))
                .ok_or(Error::StaleOwner)?;
            if !current.source.active(owner.spells, runtime)
                || runtime
                    .player_control_facts(binding.caster, binding.command.game_session_id())
                    .is_err()
                || states
                    .get(runtime, binding.caster, binding.command.game_session_id())
                    .is_none()
            {
                return Err(Error::StaleOwner);
            }
            let effect = match payload {
                TimerPayload::Strike(saved) => {
                    strikes::validate_numeric(runtime, states, saved)?;
                    return Ok(saved
                        .resolved
                        .as_ref()
                        .ok_or(Error::InvalidPayload)?
                        .batch
                        .clone());
                }
                TimerPayload::NativeOwnerEffect(saved) => saved.at_due(due)?,
                TimerPayload::OrdinaryCombat(saved) => {
                    let deadline = crate::foundation::owner_timer::SemanticTimeMicros::from_micros(
                        saved
                            .binding
                            .cast_at
                            .get()
                            .checked_add(saved.delay_ms.checked_mul(1000).ok_or(Error::Bounds)?)
                            .ok_or(Error::Bounds)?,
                    );
                    saved.validate(occurrence, deadline)?;
                    if due < deadline || !saved.current_target(runtime) {
                        return Err(Error::StaleOwner);
                    }
                    validate_numeric_predecessor(runtime, states, saved)?;
                    let resolved = saved.resolved.as_ref().ok_or(Error::InvalidPayload)?;
                    if resolved.batch.current_lease_generation != current.lease {
                        return Err(Error::StaleOwner);
                    }
                    states
                        .presentations
                        .as_ref()
                        .ok_or(Error::InvalidPayload)?
                        .validate_prepared(runtime, &resolved.presentation, &resolved.batch)
                        .map_err(|_| Error::StaleOwner)?;
                    return Ok(resolved.batch.clone());
                }
                _ => return Err(Error::InvalidPayload),
            };
            Ok(crate::spell::combat_batch::OwnerCombatBatch {
                caster: binding.caster,
                attacker: binding.attacker,
                current_lease_generation: current.lease,
                command: binding.command,
                occurrence: (*binding.occurrence).clone().into(),
                binding: binding.parent_binding.clone(),
                anchor: None,
                now_us: Some(
                    oteryn_simulation_determinism::SemanticTimeMicros::from_micros(due.get()),
                ),
                now_ms: due.get() / 1000,
                effects: vec![effect],
                deferred: None,
            })
        },
    );
    states.spell_timers = Some(timer);
    let report = report?;
    for receipt in &report.receipts {
        if let Some(resolved) = strikes
            .iter()
            .find(|s| s.binding.command == receipt.occurrence.command)
            .and_then(|s| s.resolved.as_ref())
        {
            states
                .presentations
                .as_mut()
                .ok_or(Error::InvalidPayload)?
                .install_preflighted((*resolved.presentation).clone(), &receipt.batch);
        }
        if let Some(resolved) = proofs
            .iter()
            .find(|saved| {
                saved.binding.command == receipt.occurrence.command
                    && saved.phase == receipt.occurrence.phase
            })
            .and_then(|saved| saved.resolved.as_ref())
        {
            states
                .presentations
                .as_mut()
                .ok_or(Error::InvalidPayload)?
                .install_preflighted((*resolved.presentation).clone(), &receipt.batch);
        }
    }
    owner.record_spell_kills_locked(
        attack,
        states,
        runtime,
        report.receipts.iter().map(|receipt| &receipt.batch),
    );
    Ok(report)
}
impl ComposedFreshAdmission<'_, '_, '_> {
    /// The one real timer lane consumes callbacks exactly once. Native and ordinary
    /// sources remain distinct; no saved timer value provides live lease authority.
    pub(in crate::gameplay_transport) async fn drain_native_ai_timers(
        &self,
    ) -> Result<FireReport, Error> {
        self.root
            .with_background_operation(self.drain_native_ai_timer_unit())
            .await
    }

    async fn drain_native_ai_timer_unit(&self) -> Result<FireReport, Error> {
        let now = self.owner_now();
        let selection = {
            let runtime = self.runtime.lock().await;
            let states = self.states.spell_states.lock().await;
            let Some(timer) = states.spell_timers.as_ref() else {
                return Ok(FireReport::default());
            };
            timer
                .next_due_payload(
                    &runtime,
                    crate::foundation::owner_timer::SemanticTimeMicros::from_micros(now.get()),
                )?
                .map(|payload| (payload.binding().command, payload.binding().attacker))
        };
        let selected = selection.map(|(command, _)| command);
        // Refresh external access before taking the Channel owner locks: refresh
        // itself reads those owners and must never recursively acquire the turn.
        let ordinary = {
            let states = self.states.spell_states.lock().await;
            states
                .spell_timers
                .as_ref()
                .map(|t| {
                    t.due_ordinary_payloads(
                        crate::foundation::owner_timer::SemanticTimeMicros::from_micros(now.get()),
                    )
                })
                .unwrap_or_default()
        };
        let delayed = {
            let states = self.states.spell_states.lock().await;
            states
                .spell_timers
                .as_ref()
                .map(|t| {
                    t.due_strikes(
                        crate::foundation::owner_timer::SemanticTimeMicros::from_micros(now.get()),
                    )
                })
                .unwrap_or_default()
        };
        let mut access = Vec::new();
        for saved in delayed
            .iter()
            .filter(|saved| Some(saved.binding.command) == selected)
        {
            access.push((
                saved.binding.caster,
                saved.binding.command.game_session_id(),
                self.refresh_spell_access(
                    saved.binding.caster,
                    saved.binding.command.game_session_id(),
                )
                .await,
            ));
        }
        for saved in ordinary
            .iter()
            .filter(|saved| Some(saved.binding.command) == selected)
        {
            if !access.iter().any(|(actor, session, _)| {
                *actor == saved.binding.caster
                    && *session == saved.binding.command.game_session_id()
            }) {
                access.push((
                    saved.binding.caster,
                    saved.binding.command.game_session_id(),
                    self.refresh_spell_access(
                        saved.binding.caster,
                        saved.binding.command.game_session_id(),
                    )
                    .await,
                ));
            }
        }
        // Lock order (§1.2): the lane before any Channel guard. Due timers stay due.
        let Some(permit) = self.spell_lane_permit().await else {
            return Ok(FireReport::default());
        };
        let permit = &permit;
        let health_names = self
            .read_native_health_names(permit)
            .await
            .map_err(|_| Error::StaleOwner)?;
        let current = if let Some((command, attacker)) = selection {
            let store = FreshAdmissionStore::from_root(self.root.clone());
            let Ok((current, _)) = store.current_session_at(command.game_session_id()).await else {
                return Ok(FireReport::default());
            };
            let character = crate::domain::CharacterId::from_bytes(*attacker.as_bytes())
                .map_err(|_| Error::StaleOwner)?;
            let character_available = self
                .root
                .read_current_character(self.character, character)
                .await
                .is_ok();
            Some((current, character, character_available))
        } else {
            None
        };
        let (mut runtime, mut states) = self.field_actors().await;
        let native_health_observations = self
            .seal_native_health_observations(&runtime, health_names)
            .map_err(|_| Error::StaleOwner)?;
        let Some(timer) = states.spell_timers.as_ref() else {
            return Ok(FireReport::default());
        };
        let at = crate::foundation::owner_timer::SemanticTimeMicros::from_micros(now.get());
        if timer
            .next_due_payload(&runtime, at)?
            .map(|payload| (payload.binding().command, payload.binding().attacker))
            != selection
        {
            return Ok(FireReport::default());
        }
        let proposals = timer
            .due_native_ai_sources(at)
            .into_iter()
            .map(DueSource::Native)
            .chain(
                timer
                    .due_ordinary_payloads(at)
                    .into_iter()
                    .map(|saved| DueSource::Ordinary(saved.binding)),
            )
            .collect::<Vec<_>>();
        let mut casters: Vec<QualifiedCaster> = Vec::new();
        for source in proposals {
            if Some(source.command()) != selected {
                continue;
            }
            if casters
                .iter()
                .any(|caster| caster.source.same_source(&source))
            {
                continue;
            }
            if !source.active(self.spells, &runtime) {
                continue;
            }
            let session = source.command().game_session_id();
            if runtime
                .player_control_facts(source.caster(), session)
                .is_err()
                || states.get(&runtime, source.caster(), session).is_none()
            {
                continue;
            }
            let Some((current, character, character_available)) = current.as_ref() else {
                continue;
            };
            let changed_strike_generation = states.spell_timers.as_ref().is_some_and(|timer| {
                timer.payloads.iter().any(|p| match &p.payload {
                    TimerPayload::Strike(saved) if saved.binding.command == source.command() => {
                        saved.binding.cast_snapshot.as_ref().is_none_or(|snapshot| {
                            snapshot.identity.session_generation
                                != current.current_connection_generation().get()
                        })
                    }
                    _ => false,
                })
            });
            if changed_strike_generation
                || !(current.session_state() == GameSessionState::Active
                    || matches!(source, DueSource::Ordinary(_))
                        && current.session_state() == GameSessionState::Reconnectable)
                || current.commit().character_id() != source.attacker()
                || current.current_runtime_scope() != runtime.binding().runtime_scope()
                || current.current_scope_generation() != runtime.binding().scope_generation()
            {
                strikes::cancel(&runtime, &mut states, source.command())?;
                continue;
            }
            if !character_available {
                return Ok(FireReport::default());
            }
            let lease = current.current_character_lease().generation();
            if lease == 0 {
                continue;
            }
            let fence = crate::durability::item_transfer::CurrentCharacterItemFence {
                character_id: *character,
                game_session_id: session,
                connection_generation: current.current_connection_generation(),
                character_lease_generation: lease,
                runtime_scope: current.current_runtime_scope(),
                scope_ownership_generation: current.current_scope_generation(),
            };
            casters.push(QualifiedCaster {
                source,
                lease,
                fence,
            });
        }
        if let Some(timer) = states.spell_timers.as_ref() {
            timer.validate_prepared_due(|payload, batch| {
                // The same fenced lane will cancel this stale exact target before use.
                if !payload.target_current(&runtime) {
                    return Ok(());
                }
                let binding = payload.binding();
                if let TimerPayload::Strike(saved) = payload {
                    strikes::validate_numeric(&runtime, &states, saved)?;
                }
                if let TimerPayload::OrdinaryCombat(saved) = payload {
                    validate_numeric_predecessor(&runtime, &states, saved)?;
                    let resolved = saved.resolved.as_ref().ok_or(Error::InvalidPayload)?;
                    states
                        .presentations
                        .as_ref()
                        .ok_or(Error::InvalidPayload)?
                        .validate_prepared(&runtime, &resolved.presentation, &resolved.batch)
                        .map_err(|_| Error::StaleOwner)?;
                }
                let current = casters
                    .iter()
                    .find(|c| c.source.matches_payload(payload))
                    .ok_or(Error::StaleOwner)?;
                if current.lease != batch.current_lease_generation
                    || !current.source.active(self.spells, &runtime)
                    || runtime
                        .player_control_facts(binding.caster, binding.command.game_session_id())
                        .is_err()
                    || states
                        .get(&runtime, binding.caster, binding.command.game_session_id())
                        .is_none()
                {
                    return Err(Error::StaleOwner);
                }
                Ok(())
            })?;
        }
        let next = states
            .spell_timers
            .as_ref()
            .ok_or(Error::StaleOwner)?
            .next_due_payload(&runtime, at)?;
        // Both numerical families pass the existing gate at this one call site.
        let room = if matches!(
            next,
            Some(TimerPayload::Strike(_) | TimerPayload::OrdinaryCombat(_))
        ) {
            Some(
                self.rooms()
                    .gate_combat_timer_continuation()
                    .ok_or(Error::StaleOwner)?,
            )
        } else {
            None
        };
        let strike = match &next {
            Some(TimerPayload::Strike(saved)) => Some(saved.clone()),
            _ => None,
        };
        if let Some(saved) = strike {
            let current = casters
                .iter()
                .find(|c| {
                    c.source
                        .matches_payload(&TimerPayload::Strike(saved.clone()))
                })
                .ok_or(Error::StaleOwner)?;
            let access = access
                .iter()
                .find(|(a, s, _)| {
                    *a == saved.binding.caster && *s == saved.binding.command.game_session_id()
                })
                .ok_or(Error::StaleOwner)?
                .2
                .clone();
            return self
                .resolve_strike_due(
                    permit,
                    (runtime, states),
                    room.ok_or(Error::StaleOwner)?,
                    &saved,
                    &current.fence,
                    &casters,
                    access.as_ref(),
                    &native_health_observations,
                )
                .await;
        }
        // Resolve only the first ordinary phase in this turn. Later phases read
        // numerical owners after earlier real combat receipts have been applied.
        let unresolved = match next {
            Some(TimerPayload::OrdinaryCombat(saved))
                if saved.current_target(&runtime)
                    && saved.binding.active(self.spells, &runtime)
                    && casters.iter().any(|c| {
                        c.source
                            .matches_payload(&TimerPayload::OrdinaryCombat(saved.clone()))
                    }) =>
            {
                Some(saved)
            }
            _ => None,
        };
        if let Some(saved) = unresolved {
            let occurrence = crate::spell::delayed_execution::SpellTimerOccurrence {
                command: saved.binding.command,
                phase: saved.phase,
            };
            let current = casters
                .iter()
                .find(|c| {
                    c.source
                        .matches_payload(&TimerPayload::OrdinaryCombat(saved.clone()))
                })
                .ok_or(Error::StaleOwner)?;
            let access = access
                .iter()
                .find(|(actor, session, _)| {
                    *actor == saved.binding.caster
                        && *session == saved.binding.command.game_session_id()
                })
                .ok_or(Error::StaleOwner)?
                .2
                .clone();
            let Ok(pass) = self.root.try_issue_semantic_pass() else {
                return Ok(FireReport::default());
            };
            let fence = &current.fence;
            let identity = &saved
                .binding
                .source
                .authored
                .as_ref()
                .ok_or(Error::StaleOwner)?
                .header
                .identity;
            let observe = |runtime: &crate::foundation::ChannelRuntimeV1,
                           states: &super::ChannelSpellStates| {
                crate::durability::spell_item_transaction::VerifiedSpellDueSource::observe(
                    &DueEvidence {
                        runtime,
                        timer: states
                            .spell_timers
                            .as_ref()
                            .ok_or(crate::durability::DurabilityError::Unavailable)?,
                        saved: &saved,
                        lease: fence.character_lease_generation,
                        now: crate::foundation::owner_timer::SemanticTimeMicros::from_micros(
                            self.owner_now().get(),
                        ),
                        spell: crate::durability::item_mint::TypedDefinitionRef {
                            family: "Spell".into(),
                            production_key: identity.key.clone(),
                            revision_ref: identity.revision.clone(),
                        },
                    },
                )
                .map_err(|_| crate::durability::DurabilityError::Unavailable)
            };
            let evidence = observe(&runtime, &states).map_err(|_| Error::StaleOwner)?;
            drop((states, runtime));
            let room = room.ok_or(Error::StaleOwner)?;
            let mut accepted = None;
            let mut context = (
                self,
                permit,
                fence,
                &saved,
                &casters,
                room,
                access,
                observe,
                evidence,
                &native_health_observations,
                &mut accepted,
            );
            pass.run_with_context(&mut context, |holder, deadline, ctx| {
                Box::pin(async move {
                    use crate::durability::{DurabilityError, spell_item_transaction as item_tx};
                    use sha2::{Digest, Sha256};
                    let (owner, permit, fence, saved, casters, room, access, observe, evidence,
                        native_health_observations, accepted) = ctx;
                    let (permit, fence, saved, casters, room) = (*permit, *fence, *saved, *casters, *room);
                    let active = owner.active_generation.ok_or(DurabilityError::Unavailable)?;
                    let content = active.native_gameplay().ok_or(DurabilityError::Unavailable)?;
                    let mut tx = item_tx::begin_spell_owner_transaction(holder, deadline).await?;
                    let due_authority = item_tx::assert_due_spell_item_read_authority_in_transaction(
                        &mut tx, permit, owner.root, owner.character, owner.holder, fence,
                        saved.binding.command, content.source_digest(), evidence,
                    ).await.map_err(|_| DurabilityError::Unavailable)?;
                    let authority = due_authority.read_authority();
                    let read = super::super::spell_access_facts::read_owned_cast_facts_in_transaction(
                        &mut tx, owner.root, owner.character, owner.holder, fence,
                        saved.binding.command, active,
                    ).await.map_err(|_| DurabilityError::Unavailable)?;
                    let talisman = if saved.resolved.is_none() {
                        Some(crate::durability::task_board::read_talisman_in_item_transaction(&mut tx, *fence).await?)
                    } else {
                        None
                    };
                    let mut actors = owner.field_actors().await;
                    let tile_reads = {
                        let objects = owner.door.try_lock().map_err(|_| DurabilityError::Unavailable)?;
                        super::native_combat_cast::CombatTileReads::capture(room, &actors.0, &objects)
                            .map_err(|_| DurabilityError::Unavailable)?
                    };
                    if !saved.binding.active(owner.spells, &actors.0) || observe(&actors.0, &actors.1)? != *evidence {
                        return Err(DurabilityError::Unavailable);
                    }
                    let mut prepared_geometry = None;
                    if talisman.is_some() {
                        let caster = actors.0.read_actor_position(saved.binding.caster).map_err(|_| DurabilityError::Unavailable)?;
                        let target = actors.0.read_actor_position(saved.target).map_err(|_| DurabilityError::Unavailable)?;
                        let source: serde_json::Value = serde_json::from_slice(&saved.binding.parent_binding)
                            .map_err(|_| DurabilityError::Unavailable)?;
                        use crate::spell::native_combat::Element;
                        let bond = match source["source_monk_chain_bond"].as_str() {
                            Some("earth") => Some(Element::Earth),
                            Some("energy") => Some(Element::Energy),
                            Some("physical") => Some(Element::Physical),
                            _ => None,
                        };
                        drop(actors);
                        let to = super::native_combat_cast::tile(target.position());
                        let path = super::native_combat_cast::ordinary_combat::read_due_chain_walk(
                            &mut tx, authority, &tile_reads, &saved.binding.source, saved.from, to, bond,
                        ).await.map_err(|_| DurabilityError::Unavailable)?;
                        let mut tiles = std::collections::BTreeMap::new();
                        for position in [super::native_combat_cast::tile(caster.position()), to] {
                            tiles.insert(position, tile_reads.read(&mut tx, authority, position)
                                .await.map_err(|_| DurabilityError::Unavailable)?);
                        }
                        actors = owner.field_actors().await;
                        if actors.0.read_actor_position(saved.binding.caster).ok() != Some(caster)
                            || actors.0.read_actor_position(saved.target).ok() != Some(target)
                        {
                            return Err(DurabilityError::Unavailable);
                        }
                        prepared_geometry = Some((source, bond, path, tiles));
                    }
                    let (mut runtime_guard, mut states_guard) = actors;
                    let objects_guard = owner.door.try_lock().map_err(|_| DurabilityError::Unavailable)?;
                    if !tile_reads.door_current(&objects_guard) {
                        return Err(DurabilityError::Unavailable);
                    }
                    let (runtime, states) = (&mut *runtime_guard, &mut *states_guard);
                    if !saved.binding.active(owner.spells, runtime) || observe(runtime, states)? != *evidence {
                        return Err(DurabilityError::Unavailable);
                    }
                    let state = states.get(runtime, saved.binding.caster, saved.binding.command.game_session_id())
                        .ok_or(DurabilityError::Unavailable)?;
                    let mut owned = super::super::spell_access_facts::qualify_owned_cast_read(
                        &read, saved.binding.command, fence, runtime, saved.binding.caster,
                        state, active, access.as_ref(), owner.owner_now().get(),
                    ).map_err(|_| DurabilityError::Unavailable)?;
                    owned.set_native_health_observations(native_health_observations.to_vec());
                    let mut prepared = if let (Some(talisman), Some((mut source, bond, path, tiles))) = (talisman, prepared_geometry) {
                        let phase_now = owner.owner_now();
                        let leech_rates = super::super::item_spell_augments::leech(
                            &owned, &saved.binding.source, state, phase_now,
                        );
                        let requests = super::prepare_ordinary_due_presentations(
                            runtime, room, &saved.binding.source, path, saved.target, bond,
                        ).map_err(|_| DurabilityError::Unavailable)?;
                        let index = (1_u32..)
                            .map_while(std::num::NonZeroU32::new)
                            .take_while(|index| content.spell_book().indexed(*index).is_some())
                            .find(|index| {
                                content.spell_book().indexed(*index)
                                    == Some(saved.binding.source.as_ref())
                            })
                            .ok_or(DurabilityError::Unavailable)?;
                        let object = source.as_object_mut().ok_or(DurabilityError::Unavailable)?;
                        object.remove("source_presentation_bytes");
                        object.insert("ordinary_due_phase".into(), saved.phase.into());
                        let binding = serde_json::to_vec(&source)
                            .map_err(|_| DurabilityError::Unavailable)?;
                        let mut batch = crate::spell::combat_batch::OwnerCombatBatch {
                            caster: saved.binding.caster,
                            attacker: saved.binding.attacker,
                            current_lease_generation: fence.character_lease_generation,
                            command: saved.binding.command,
                            occurrence: saved.binding.occurrence.clone().into(),
                            binding,
                            anchor: None,
                            now_us: Some(phase_now),
                            now_ms: phase_now.get() / 1000,
                            effects: vec![crate::spell::combat_batch::OwnerCombatEffect {
                                target: saved.target,
                                sub_ordinal: saved.sub_ordinal,
                                change: crate::spell::combat_batch::OwnerCombatChange::Damage {
                                    target_atom: runtime
                                        .creature_spell_target_atom(saved.target)
                                        .map_err(|_| DurabilityError::Unavailable)?,
                                    magnitude: 0,
                                },
                            }],
                            deferred: None,
                        };
                        // Qualify presentation capacity and source before the numerical draw.
                        let mut preview = batch.clone();
                        states
                            .presentations
                            .as_mut()
                            .ok_or(DurabilityError::Unavailable)?
                            .prepare_source_definition(
                                runtime,
                                content,
                                index,
                                &saved.binding.source,
                                &mut preview,
                                requests.clone(),
                            )
                            .map_err(|_| DurabilityError::Unavailable)?;

                        let hash = Sha256::new()
                            .chain_update(b"oteryn:ordinary-chain-due:v1")
                            .chain_update(&saved.binding.parent_binding)
                            .chain_update(saved.phase.to_be_bytes())
                            .finalize();
                        let mut bytes = [0; 16];
                        bytes.copy_from_slice(&hash[..16]);
                        let decision =
                            oteryn_simulation_determinism::DecisionOccurrenceId::from_bytes(bytes);
                        let stream =
                            oteryn_simulation_determinism::GameplayDecisionRoot::from_bytes(
                                content.source_digest(),
                            );
                        let mut ordinal = 0_u64;
                        let mut invalid_draw = false;
                        let mut draw = |minimum, maximum| match (
                            oteryn_simulation_determinism::deterministic_decision_u64(
                                &stream,
                                decision,
                                "spell.ordinary.due.draw",
                                ordinal,
                            ),
                            ordinal.checked_add(1),
                        ) {
                            (Ok(value), Some(next)) => {
                                ordinal = next;
                                crate::spell::uniform_draw(value, minimum, maximum)
                            }
                            _ => {
                                invalid_draw = true;
                                minimum
                            }
                        };
                        let (mut effect, mut magnitude) = super::prepare_ordinary_due_from_owners(
                            authority,
                            runtime,
                            states,
                            &tiles,
                            content,
                            owner.imported_charms,
                            &owned,
                            &saved.binding.source,
                            saved.target,
                            saved.step,
                            bond,
                            saved.binding.command,
                            &saved.binding.occurrence,
                            phase_now,
                            &mut draw,
                        )
                        .map_err(|_| DurabilityError::Unavailable)?;
                        if invalid_draw {
                            return Err(DurabilityError::Unavailable);
                        }
                        effect.sub_ordinal = saved.sub_ordinal;
                        batch.effects = vec![effect];
                        let mut leech = super::super::item_spell_augments::leech_projection::capture(
                            runtime, states, owner.imported_charms, &batch,
                            leech_rates,
                            Some(&magnitude), &stream, decision,
                        ).map_err(|_| DurabilityError::Unavailable)?;
                        let bounty_leech = crate::gameplay_transport::task_board::bounty_talisman::apply_spell_bonuses_with_leech(
                            runtime, &mut batch, &talisman, &stream, decision, &mut leech, (states, Some(&mut magnitude)),
                        ).ok_or(DurabilityError::Unavailable)?;
                        let presentation = states
                            .presentations
                            .as_mut()
                            .ok_or(DurabilityError::Unavailable)?
                            .prepare_source_definition(
                                runtime,
                                content,
                                index,
                                &saved.binding.source,
                                &mut batch,
                                requests,
                            )
                            .map_err(|_| DurabilityError::Unavailable)?;
                        Some(crate::spell::ordinary_timer::ResolvedOrdinaryCombat {
                            augments: crate::spell::delayed_execution::DueSpellAugments {
                                leech, candidates: Vec::new(), talisman:talisman.clone(), children:Default::default(),
                            },
                            batch,
                            bounty_leech,
                            presentation: std::sync::Arc::new(presentation),
                            magnitude: std::sync::Arc::new(magnitude),
                            owned: owned.clone(),
                        })
                    } else {
                        None
                    };
                    if let Some(resolved) = &saved.resolved {
                        if resolved.owned.binding() != owned.binding()
                            || resolved.owned.durable_build() != owned.durable_build()
                            || resolved.owned.equipment() != owned.equipment()
                            || resolved.owned.magnitude() != owned.magnitude()
                        {
                            return Err(DurabilityError::Unavailable);
                        }
                        let state = states
                            .get(
                                runtime,
                                saved.binding.caster,
                                saved.binding.command.game_session_id(),
                            )
                            .ok_or(DurabilityError::Unavailable)?;
                        resolved
                            .magnitude
                            .validate_current_with_lookup(
                                runtime,
                                state,
                                owned.magnitude().ok_or(DurabilityError::Unavailable)?,
                                &|actor| {
                                    states
                                        .actors
                                        .iter()
                                        .find(|(exact, session, _)| {
                                            *exact == actor
                                                && states.get(runtime, *exact, *session).is_some()
                                        })
                                        .map(|(_, _, state)| state)
                                },
                            )
                            .map_err(|_| DurabilityError::Unavailable)?;
                    }
                    drop(objects_guard);
                    if let Some(resolved) = &mut prepared {
                        let caster_position = runtime.read_actor_position(saved.binding.caster).map_err(|_| DurabilityError::Unavailable)?;
                        let candidates = super::native_combat_cast::capture_due_candidates(runtime, &resolved.batch)
                            .map_err(|_| DurabilityError::Unavailable)?;
                        drop((runtime_guard, states_guard));
                        resolved.augments.candidates = super::native_combat_cast::read_due_candidates(
                            &mut tx, authority, &tile_reads, &candidates,
                        ).await.map_err(|_| DurabilityError::Unavailable)?;
                        (runtime_guard, states_guard) = owner.field_actors().await;
                        let objects = owner.door.try_lock().map_err(|_| DurabilityError::Unavailable)?;
                        if !tile_reads.door_current(&objects)
                            || runtime_guard.read_actor_position(saved.binding.caster).ok() != Some(caster_position)
                            || observe(&runtime_guard, &states_guard)? != *evidence
                            || super::native_combat_cast::capture_due_candidates(&runtime_guard, &resolved.batch)
                                .map_err(|_| DurabilityError::Unavailable)? != candidates
                        {
                            return Err(DurabilityError::Unavailable);
                        }
                        let current = states_guard.get(&runtime_guard, saved.binding.caster, saved.binding.command.game_session_id())
                            .ok_or(DurabilityError::Unavailable)?;
                        resolved.magnitude.validate_current_with_lookup(
                            &runtime_guard, current, owned.magnitude().ok_or(DurabilityError::Unavailable)?,
                            &|actor| states_guard.actors.iter()
                                .find(|(a, s, _)| *a == actor && states_guard.get(&runtime_guard, *a, *s).is_some())
                                .map(|(_, _, state)| state),
                        ).map_err(|_| DurabilityError::Unavailable)?;
                    }
                    let (runtime, states) = (&mut *runtime_guard, &mut *states_guard);
                    // Defer with the original due payload if the combat owner is busy.
                    let Ok(mut attack) = owner.states.attack.try_lock() else {
                        **accepted = Some(FireReport::default());
                        return Ok(());
                    };
                    if let Some(resolved) = prepared {
                        states
                            .presentations
                            .as_mut()
                            .ok_or(DurabilityError::Unavailable)?
                            .hold_prepared_before_sql(runtime, &resolved.presentation, &resolved.batch)
                            .map_err(|_| DurabilityError::Unavailable)?;
                        states
                            .spell_timers
                            .as_mut()
                            .ok_or(DurabilityError::Unavailable)?
                            .retain_ordinary_numeric(runtime, occurrence, resolved)
                            .map_err(|_| DurabilityError::Unavailable)?;
                    }
                    **accepted = Some(
                        apply_due_under_current_owners(
                            owner, runtime, states, casters, owner.owner_now(), content, &mut attack,
                        )
                        .map_err(|_| DurabilityError::Unavailable)?,
                    );
                    drop((attack, states_guard, runtime_guard));
                    tx.rollback()
                        .await
                        .map_err(|_| DurabilityError::Unavailable)?;
                    Ok(())
                })
            })
            .await
            .map_err(|_| Error::StaleOwner)?;
            return accepted.ok_or(Error::StaleOwner);
        }
        let Ok(mut attack) = self.states.attack.try_lock() else {
            return Ok(FireReport::default());
        };
        apply_due_under_current_owners(
            self,
            &mut runtime,
            &mut states,
            &casters,
            self.owner_now(),
            self.active_generation
                .and_then(|active| active.native_gameplay())
                .ok_or(Error::StaleOwner)?,
            &mut attack,
        )
    }
}

#[cfg(test)]
#[path = "spell_timer_callbacks_tests.rs"]
mod tests;
