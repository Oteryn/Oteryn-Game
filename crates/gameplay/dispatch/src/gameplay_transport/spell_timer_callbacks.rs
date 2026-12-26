//! Delayed source callbacks read fresh real caster owners before the due owner turn.
use super::super::ComposedFreshAdmission;
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::GameSessionState;
use crate::spell::delayed_execution::{Error, FireReport, TimerPayload};
use oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::spell_timer_callbacks::{
    DueEvidence, DueSource, QualifiedCaster, apply_due_under_current_owners,
    validate_numeric_predecessor,
};
#[path = "spell_strike_callbacks.rs"]
mod strikes;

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
        let selected = {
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
                .map(|payload| payload.binding().command)
        };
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
        let Some(permit) = self.optional_spell_lane_permit().await else {
            return Ok(FireReport::default());
        };
        let permit = &permit;
        let health_names = self
            .read_native_health_names(permit)
            .await
            .map_err(|_| Error::StaleOwner)?;
        let mut runtime = self.runtime.lock().await;
        let native_health_observations = self
            .seal_native_health_observations(&runtime, health_names)
            .map_err(|_| Error::StaleOwner)?;
        let mut states = self.states.spell_states.lock().await;
        let Some(timer) = states.spell_timers.as_ref() else {
            return Ok(FireReport::default());
        };
        let at = crate::foundation::owner_timer::SemanticTimeMicros::from_micros(now.get());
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
        let store = FreshAdmissionStore::from_root(self.root.clone());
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
            let Ok((current, _)) = store.current_session_at(session).await else {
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
            let character = crate::domain::CharacterId::from_bytes(*source.attacker().as_bytes())
                .map_err(|_| Error::StaleOwner)?;
            if self
                .root
                .read_current_character(self.character, character)
                .await
                .is_err()
            {
                continue;
            }
            let lease = current.current_character_lease().generation();
            if lease == 0 {
                continue;
            }
            let fence = crate::durability::item_transfer::CurrentCharacterItemFence {
                character_id: character,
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
            let report = self
                .resolve_strike_due(
                    permit,
                    &mut runtime,
                    &mut states,
                    room.ok_or(Error::StaleOwner)?,
                    &saved,
                    &current.fence,
                    &casters,
                    access.as_ref(),
                    &native_health_observations,
                )
                .await?;
            self.record_spell_kills(
                &mut runtime,
                &states,
                report.receipts.iter().map(|r| &r.batch),
            )
            .await;
            return Ok(report);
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
            let objects = self.door.lock().await;
            let pass = (match self.root.checkout_semantic_pass().checkout_outcome() {
                crate::durability::CheckoutOutcome::Acquired(pass) => Ok(pass),
                crate::durability::CheckoutOutcome::Busy(busy) => {
                    crate::gameplay_transport::flag_busy(busy);
                    Err(Error::StaleOwner)
                }
                crate::durability::CheckoutOutcome::Failed(error) => {
                    crate::gameplay_transport::report_checkout_failure(&error);
                    Err(Error::StaleOwner)
                }
            })?;
            let mut accepted = None;
            let mut context = (
                self,
                &mut *runtime,
                &mut *states,
                &*objects,
                access,
                &saved,
                &current.fence,
                &casters,
                room.ok_or(Error::StaleOwner)?,
                &mut accepted,
                &native_health_observations,
            );
            pass.run_with_context(&mut context, move |holder, deadline, ctx| {
                Box::pin(async move {
                    use crate::durability::{DurabilityError, spell_item_transaction as item_tx};
                    use sha2::{Digest, Sha256};
                    let (
                        owner,
                        runtime,
                        states,
                        objects,
                        access,
                        saved,
                        fence,
                        casters,
                        room,
                        accepted,
                        native_health_observations,
                    ) = ctx;
                    let active = owner
                        .active_generation
                        .ok_or(DurabilityError::Unavailable)?;
                    let content = active
                        .native_gameplay()
                        .ok_or(DurabilityError::Unavailable)?;
                    if !saved.binding.active(owner.spells, runtime)
                        || !saved.current_target(runtime)
                    {
                        return Err(DurabilityError::Unavailable);
                    }
                    let mut tx = item_tx::begin_spell_owner_transaction(holder, deadline).await?;
                    let identity = &saved
                        .binding
                        .source
                        .authored
                        .as_ref()
                        .ok_or(DurabilityError::Unavailable)?
                        .header
                        .identity;
                    let evidence = DueEvidence {
                        runtime,
                        timer: states
                            .spell_timers
                            .as_ref()
                            .ok_or(DurabilityError::Unavailable)?,
                        saved,
                        lease: fence.character_lease_generation,
                        now: crate::foundation::owner_timer::SemanticTimeMicros::from_micros(
                            owner.owner_now().get(),
                        ),
                        spell: crate::durability::item_mint::TypedDefinitionRef {
                            family: "Spell".into(),
                            production_key: identity.key.clone(),
                            revision_ref: identity.revision.clone(),
                        },
                    };
                    let due_authority =
                        item_tx::assert_due_spell_item_read_authority_in_transaction(
                            &mut tx,
                            permit,
                            owner.root,
                            owner.character,
                            owner.holder,
                            fence,
                            saved.binding.command,
                            content.source_digest(),
                            &evidence,
                        )
                        .await
                        .map_err(|_| DurabilityError::Unavailable)?;
                    let authority = due_authority.read_authority();
                    let state = states
                        .get(
                            runtime,
                            saved.binding.caster,
                            saved.binding.command.game_session_id(),
                        )
                        .ok_or(DurabilityError::Unavailable)?;
                    let mut owned =
                        super::super::spell_access_facts::load_owned_cast_facts_in_transaction(
                            &mut tx,
                            owner.root,
                            owner.character,
                            owner.holder,
                            fence,
                            saved.binding.command,
                            runtime,
                            saved.binding.caster,
                            state,
                            active,
                            access.as_ref(),
                            owner.owner_now().get(),
                        )
                        .await
                        .map_err(|_| DurabilityError::Unavailable)?;
                    owned.set_native_health_observations(native_health_observations.to_vec());
                    if saved.resolved.is_none() {
                        let phase_now = owner.owner_now();
                        let leech_rates = super::super::item_spell_augments::leech(
                            &owned, &saved.binding.source, state, phase_now,
                            super::super::item_spell_augments::world_event_leech(runtime),
                        );
                        let mut source: serde_json::Value =
                            serde_json::from_slice(&saved.binding.parent_binding)
                                .map_err(|_| DurabilityError::Unavailable)?;
                        use crate::spell::native_combat::Element;
                        let bond = match source["source_monk_chain_bond"].as_str() {
                            Some("earth") => Some(Element::Earth),
                            Some("energy") => Some(Element::Energy),
                            Some("physical") => Some(Element::Physical),
                            _ => None,
                        };
                        let requests = super::prepare_ordinary_due_presentations(
                            &mut tx,
                            authority,
                            runtime,
                            room,
                            objects,
                            &saved.binding.source,
                            saved.from,
                            saved.target,
                            bond,
                        )
                        .await
                        .map_err(|_| DurabilityError::Unavailable)?;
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
                            &mut tx,
                            authority,
                            runtime,
                            states,
                            room,
                            objects,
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
                        .await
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
                        let candidates = super::native_combat_cast::due_candidates(
                            &mut tx, authority, runtime, room, objects, &batch,
                        ).await.map_err(|_| DurabilityError::Unavailable)?;
                        let talisman = crate::durability::task_board::read_talisman_in_item_transaction(&mut tx, **fence).await?;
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
                        states
                            .presentations
                            .as_mut()
                            .ok_or(DurabilityError::Unavailable)?
                            .hold_prepared_before_sql(runtime, &presentation, &batch)
                            .map_err(|_| DurabilityError::Unavailable)?;
                        let resolved = crate::spell::ordinary_timer::ResolvedOrdinaryCombat {
                            augments: crate::spell::delayed_execution::DueSpellAugments {
                                leech, candidates, talisman:talisman.clone(), children:Default::default(),
                            },
                            batch,
                            bounty_leech,
                            presentation: std::sync::Arc::new(presentation),
                            magnitude: std::sync::Arc::new(magnitude),
                            owned: owned.clone(),
                        };
                        // Retain before the committing await. An ambiguous SQL outcome never
                        // permits a second draw; each retry still qualifies live owners above.
                        states
                            .spell_timers
                            .as_mut()
                            .ok_or(DurabilityError::Unavailable)?
                            .retain_ordinary_numeric(runtime, occurrence, resolved)
                            .map_err(|_| DurabilityError::Unavailable)?;
                    }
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
                    // Apply physical HP and publish its actual receipt before releasing
                    // the SQL authority locks. No awaited gap can rebase the source proof.
                    let mut attack = owner.states.attack.try_lock().map_err(|_| DurabilityError::Unavailable)?;
                    **accepted = Some(
                        apply_due_under_current_owners(
                            runtime,
                            states, &mut attack,
                            owner.spells,
                            casters,
                            owner.owner_now(),
                            content,
                            owner.imported_charms,
                        )
                        .map_err(|_| DurabilityError::Unavailable)?,
                    );
                    tx.rollback()
                        .await
                        .map_err(|_| DurabilityError::Unavailable)?;
                    Ok(())
                })
            })
            .await
            .map_err(|_| Error::StaleOwner)?;
            if let Some(report) = accepted {
                self.record_spell_kills(
                    &mut runtime,
                    &states,
                    report.receipts.iter().map(|r| &r.batch),
                )
                .await;
                return Ok(report);
            }
        }
        let report = apply_due_under_current_owners(
            &mut runtime,
            &mut states,
            &mut *self
                .states
                .attack
                .try_lock()
                .map_err(|_| Error::StaleOwner)?,
            self.spells,
            &casters,
            self.owner_now(),
            self.active_generation
                .and_then(|active| active.native_gameplay())
                .ok_or(Error::StaleOwner)?,
            self.imported_charms,
        )?;
        self.record_spell_kills(
            &mut runtime,
            &states,
            report.receipts.iter().map(|r| &r.batch),
        )
        .await;
        Ok(report)
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "spell_timer_callbacks_tests.rs"]
mod tests;
