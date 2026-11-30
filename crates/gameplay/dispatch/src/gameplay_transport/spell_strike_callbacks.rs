//! Due strikes use the same committed-cost SQL reader and physical combat owner as chains.
use super::*;
use crate::durability::spell_item_transaction as item_tx;
use crate::foundation::ChannelRuntimeV1;
use crate::spell::delayed_execution::SavedStrike;

pub(super) fn validate_numeric(
    runtime: &ChannelRuntimeV1,
    states: &super::super::ChannelSpellStates,
    saved: &SavedStrike,
) -> Result<(), Error> {
    let resolved = saved.resolved.as_ref().ok_or(Error::InvalidPayload)?;
    validate_resolved_numeric(runtime, states, saved, resolved)?;
    states
        .presentations
        .as_ref()
        .ok_or(Error::InvalidPayload)?
        .validate_prepared(runtime, &resolved.presentation, &resolved.batch)
        .map_err(|_| Error::StaleOwner)
}

fn validate_resolved_numeric(
    runtime: &ChannelRuntimeV1,
    states: &super::super::ChannelSpellStates,
    saved: &SavedStrike,
    resolved: &crate::spell::delayed_execution::ResolvedStrike,
) -> Result<(), Error> {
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
                    .find(|(a, s, _)| *a == actor && states.get(runtime, *a, *s).is_some())
                    .map(|(_, _, s)| s)
            },
        )
        .map_err(|_| Error::StaleOwner)
}

/// Retiring a callback also retires its uncommitted presentation reservation.
pub(super) fn cancel(
    runtime: &ChannelRuntimeV1,
    states: &mut super::super::ChannelSpellStates,
    command: crate::foundation::CommandRef,
) -> Result<(), Error> {
    let Some(timer) = states.spell_timers.as_mut() else {
        return Ok(());
    };
    let mut found = false;
    let presentations: Vec<_> = timer
        .payloads
        .iter()
        .filter_map(|p| match &p.payload {
            TimerPayload::Strike(saved) if saved.binding.command == command => {
                found = true;
                saved.resolved.as_ref().map(|r| r.presentation.clone())
            }
            _ => None,
        })
        .collect();
    if !found {
        return Ok(());
    }
    timer.cancel_strike(runtime, command)?;
    if let Some(outbox) = states.presentations.as_mut() {
        for presentation in presentations {
            outbox.release_definitely_uncommitted(&presentation);
        }
    }
    Ok(())
}

struct StrikeEvidence<'a> {
    runtime: &'a ChannelRuntimeV1,
    timer: &'a crate::spell::delayed_execution::SpellTimerOwner,
    saved: &'a SavedStrike,
    now: crate::foundation::owner_timer::SemanticTimeMicros,
    lease: u64,
    spell: crate::durability::item_mint::TypedDefinitionRef,
}
impl item_tx::due_read_seal::Sealed for StrikeEvidence<'_> {}
impl item_tx::CommittedSpellDueEvidence for StrikeEvidence<'_> {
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
        self.runtime.content_pin().server_artifact_digest()
    }
    fn verify_current_retained_source(&self) -> Result<(), &'static str> {
        if !self
            .timer
            .contains_due_strike(self.runtime, self.saved, self.now)
        {
            return Err("committed strike missing");
        }
        match self.runtime.retained_spell_batch(
            self.saved.binding.caster,
            self.saved.binding.attacker,
            self.lease,
            self.saved.binding.command,
        ) {
            Ok(Some(receipt)) if receipt.binding == self.saved.binding.parent_binding => Ok(()),
            Err(crate::spell::combat_batch::Error::StaleCommand) => Ok(()),
            _ => Err("strike source receipt conflicts"),
        }
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    #[allow(
        clippy::too_many_arguments,
        reason = "one locked due turn and its fresh canonical caster fence"
    )]
    pub(super) async fn resolve_strike_due(
        &self,
        permit: &crate::durability::spell_owner_commit::SpellLanePermit,
        actors: super::super::player_field::FieldActorGuards<'_>,
        room: &crate::content::QualifiedNativeEntryRoom,
        saved: &SavedStrike,
        fence: &crate::durability::item_transfer::CurrentCharacterItemFence,
        casters: &[QualifiedCaster],
        access: &(impl crate::gameplay_transport::spell_access_facts::CurrentSpellAccessOwner + Sync),
        native_health_observations: &[oteryn_gameplay_entities::NativeHealthChangeObservation],
    ) -> Result<FireReport, Error> {
        use crate::durability::DurabilityError;
        let Ok(pass) = self.root.try_issue_semantic_pass() else {
            return Ok(FireReport::default());
        };
        let profile = saved.binding.spell.spell();
        let observe = |runtime: &ChannelRuntimeV1, states: &super::super::ChannelSpellStates| {
            item_tx::VerifiedSpellDueSource::observe(&StrikeEvidence {
                runtime,
                timer: states
                    .spell_timers
                    .as_ref()
                    .ok_or(DurabilityError::Unavailable)?,
                saved,
                now: crate::foundation::owner_timer::SemanticTimeMicros::from_micros(
                    self.owner_now().get(),
                ),
                lease: fence.character_lease_generation,
                spell: crate::durability::item_mint::TypedDefinitionRef {
                    family: "Spell".into(),
                    production_key: profile["identity"]["key"]
                        .as_str()
                        .ok_or(DurabilityError::Unavailable)?
                        .into(),
                    revision_ref: profile["identity"]["revision"]
                        .as_str()
                        .ok_or(DurabilityError::Unavailable)?
                        .into(),
                },
            })
            .map_err(|_| DurabilityError::Unavailable)
        };
        let evidence = observe(&actors.0, &actors.1).map_err(|_| Error::StaleOwner)?;
        drop(actors);
        let mut accepted = None;
        let mut context = (
            self,
            permit,
            room,
            saved,
            fence,
            casters,
            access,
            native_health_observations,
            observe,
            evidence,
            &mut accepted,
        );
        pass.run_with_context(&mut context, |holder, deadline, ctx| Box::pin(async move {
            let (owner, permit, room, saved, fence, casters, access, native_health_observations, observe, evidence, accepted) = ctx;
            let (permit, room, saved, fence, casters, access) = (*permit, *room, *saved, *fence, *casters, *access);
            let active = owner.active_generation.ok_or(DurabilityError::Unavailable)?;
            let content = active.native_gameplay().ok_or(DurabilityError::Unavailable)?;
            let mut tx = item_tx::begin_spell_owner_transaction(holder, deadline).await?;
            let authority = item_tx::assert_due_spell_item_read_authority_in_transaction(&mut tx, permit,
                owner.root, owner.character, owner.holder, fence, saved.binding.command, content.source_digest(), evidence)
                .await.map_err(|_|DurabilityError::Unavailable)?;
            let read = crate::gameplay_transport::spell_access_facts::read_owned_cast_facts_in_transaction(
                &mut tx, owner.root, owner.character, owner.holder, fence, saved.binding.command, active,
            ).await.map_err(|_| DurabilityError::Unavailable)?;
            let talisman = if saved.resolved.is_none() {
                Some(crate::durability::task_board::read_talisman_in_item_transaction(&mut tx, *fence).await?)
            } else {
                None
            };
            use super::super::native_combat_cast::{self, CombatTileReads};
            let mut actors = owner.field_actors().await;
            let tile_reads = {
                let objects = owner.door.try_lock().map_err(|_| DurabilityError::Unavailable)?;
                CombatTileReads::capture(room, &actors.0, &objects).map_err(|_| DurabilityError::Unavailable)?
            };
            if observe(&actors.0, &actors.1)? != *evidence {
                return Err(DurabilityError::Unavailable);
            }
            let mut tiles = std::collections::BTreeMap::new();
            if talisman.is_some() {
                let positions = native_combat_cast::strike_tile_positions(&actors.0, &actors.1, owner.spells, saved, owner.owner_now())
                    .map_err(|_| DurabilityError::Unavailable)?;
                drop(actors);
                for position in positions {
                    tiles.insert(position, tile_reads.read(&mut tx, authority.read_authority(), position)
                        .await.map_err(|_| DurabilityError::Unavailable)?);
                }
                actors = owner.field_actors().await;
            }
            let (mut runtime_guard, mut states_guard) = actors;
            {
                let objects = owner.door.try_lock().map_err(|_| DurabilityError::Unavailable)?;
                if !tile_reads.door_current(&objects) {
                    return Err(DurabilityError::Unavailable);
                }
            }
            let (runtime, states) = (&mut *runtime_guard, &mut *states_guard);
            if observe(runtime, states)? != *evidence {
                return Err(DurabilityError::Unavailable);
            }
            let state = states.get(runtime, saved.binding.caster, saved.binding.command.game_session_id()).ok_or(DurabilityError::Unavailable)?;
            let mut owned = crate::gameplay_transport::spell_access_facts::qualify_owned_cast_read(
                &read, saved.binding.command, fence, runtime, saved.binding.caster,
                state, active, access, owner.owner_now().get(),
            ).map_err(|_| DurabilityError::Unavailable)?;
            owned.set_native_health_observations(native_health_observations.to_vec());
            let mut prepared = if let Some(resolved) = &saved.resolved {
                if resolved.owned.binding() != owned.binding() || resolved.owned.durable_build() != owned.durable_build()
                    || resolved.owned.equipment() != owned.equipment() || resolved.owned.magnitude() != owned.magnitude() {
                    return Err(DurabilityError::Unavailable);
                }
                validate_numeric(runtime, states, saved).map_err(|_|DurabilityError::Unavailable)?;
                None
            } else {
                use sha2::{Digest, Sha256};
                let hash = Sha256::new().chain_update(b"oteryn:delayed-strike-due:v1")
                    .chain_update(&saved.binding.parent_binding).finalize();
                let mut bytes = [0;16]; bytes.copy_from_slice(&hash[..16]);
                let decision = oteryn_simulation_determinism::DecisionOccurrenceId::from_bytes(bytes);
                let stream = oteryn_simulation_determinism::GameplayDecisionRoot::from_bytes(content.source_digest());
                let mut ordinal = 0_u64;
                let mut invalid = false;
                let mut draw = |min, max| match (oteryn_simulation_determinism::deterministic_decision_u64(&stream, decision, "spell.strike.due.draw", ordinal), ordinal.checked_add(1)) {
                    (Ok(value),Some(next)) => { ordinal = next; crate::spell::uniform_draw(value, min, max) },
                    _ => { invalid = true; min },
                };
                let talisman = talisman.as_ref().ok_or(DurabilityError::Unavailable)?;
                let resolved = native_combat_cast::prepare_strike_due(tiles, runtime, states,
                    room, content, owner.imported_charms, &owned, owner.spells, saved, owner.owner_now(), talisman, decision, &mut draw).map_err(|_|DurabilityError::Unavailable)?;
                if invalid { return Err(DurabilityError::Unavailable); }
                let Some(resolved) = resolved else {
                    cancel(runtime, states, saved.binding.command).map_err(|_|DurabilityError::Unavailable)?;
                    **accepted = Some(FireReport { dropped: vec![crate::spell::delayed_execution::SpellTimerOccurrence {
                        command: saved.binding.command, phase: 0 }], ..FireReport::default() });
                    drop((states_guard, runtime_guard));
                    tx.rollback().await.map_err(|_|DurabilityError::Unavailable)?;
                    return Ok(());
                };
                Some(resolved)
            };
            if let Some(resolved) = &mut prepared && resolved.augments.children.get().is_none() {
                let caster_position = runtime.read_actor_position(saved.binding.caster).map_err(|_| DurabilityError::Unavailable)?;
                let candidates = native_combat_cast::capture_due_candidates(runtime, &resolved.batch)
                    .map_err(|_| DurabilityError::Unavailable)?;
                drop((runtime_guard, states_guard));
                resolved.augments.candidates = native_combat_cast::read_due_candidates(
                    &mut tx, authority.read_authority(), &tile_reads, &candidates,
                ).await.map_err(|_| DurabilityError::Unavailable)?;
                (runtime_guard, states_guard) = owner.field_actors().await;
                let objects = owner.door.try_lock().map_err(|_| DurabilityError::Unavailable)?;
                if !tile_reads.door_current(&objects)
                    || runtime_guard.read_actor_position(saved.binding.caster).ok() != Some(caster_position)
                    || observe(&runtime_guard, &states_guard)? != *evidence
                    || native_combat_cast::capture_due_candidates(&runtime_guard, &resolved.batch)
                        .map_err(|_| DurabilityError::Unavailable)? != candidates
                {
                    return Err(DurabilityError::Unavailable);
                }
                validate_resolved_numeric(&runtime_guard, &states_guard, saved, resolved)
                    .map_err(|_| DurabilityError::Unavailable)?;
            }
            let (runtime, states) = (&mut *runtime_guard, &mut *states_guard);
            let Ok(mut attack) = owner.states.attack.try_lock() else {
                **accepted = Some(FireReport::default());
                return Ok(());
            };
            if let Some(resolved) = prepared {
                states.presentations.as_mut().ok_or(DurabilityError::Unavailable)?
                    .hold_prepared_before_sql(runtime, &resolved.presentation, &resolved.batch)
                    .map_err(|_| DurabilityError::Unavailable)?;
                states.spell_timers.as_mut().ok_or(DurabilityError::Unavailable)?
                    .retain_strike(runtime, saved, resolved, crate::foundation::owner_timer::SemanticTimeMicros::from_micros(owner.owner_now().get()))
                    .map_err(|_|DurabilityError::Unavailable)?;
            }
            **accepted = Some(apply_due_under_current_owners(owner, runtime, states, casters, owner.owner_now(), content, &mut attack).map_err(|_|DurabilityError::Unavailable)?);
            drop((attack, states_guard, runtime_guard));
            tx.rollback().await.map_err(|_|DurabilityError::Unavailable)?;
            Ok(())
        })).await.map_err(|_|Error::StaleOwner)?;
        accepted.ok_or(Error::StaleOwner)
    }
}
