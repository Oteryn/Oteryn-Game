//! P01 source-qualified native charm forwarding; existing owners retain every non-charm path.

use super::CharmCatalogueRead;
use super::Digest;
use super::*;
use crate::foundation::owner_timer::SemanticTimeMicros;
use crate::gameplay_transport::prey::PreyActivity;
use crate::player_lethal::*;
use oteryn_gameplay_combat_rules::elite_bounty;
use oteryn_gameplay_progression::prey::difficulty::PreyActivityKind;

pub struct CharmSourceVitals<'a> {
    pub states: &'a mut ChannelSpellStates,
    pub attack: &'a mut ChannelAttackStates,
    pub catalogue: &'a dyn CharmCatalogueRead,
    pub root: GameplayDecisionRoot,
}

impl PlayerLethalVitals for CharmSourceVitals<'_> {
    fn source_hit_gate(
        &self,
        runtime: &ChannelRuntimeV1,
        target: ExactActorRef,
        session: GameSessionId,
        magnitude: u32,
        kind: PlayerHitKind,
        now: SemanticTimeMicros,
    ) -> Option<bool> {
        let state = self.states.get(runtime, target, session)?;
        let (_, _, gate) = crate::spell::actor_conditions::stage_typed_hit_after_ruse(
            runtime,
            target,
            state,
            magnitude,
            kind,
            now.get(),
            false,
        )
        .ok()?;
        Some(gate > 0)
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_source_incoming_hit(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        source: ExactActorRef,
        target: ExactActorRef,
        session: GameSessionId,
        magnitude: u32,
        base_damage: u32,
        charm_occurrence: Option<DecisionOccurrenceId>,
        kind: PlayerHitKind,
        occurrence: &str,
        now: SemanticTimeMicros,
        conditions: Option<SourceHitConditions<'_>>,
        equipment: Option<SourceHitEquipment<'_>>,
    ) -> Option<PlayerDamageReceipt> {
        let replay = self
            .states
            .source_hit_is_replay(target, session, occurrence);
        let has_conditions = conditions.is_some();
        let gate_magnitude = if has_conditions {
            self.states.source_incoming_magnitude(
                runtime,
                source,
                target,
                session,
                magnitude,
                now.get(),
            )
        } else {
            magnitude
        };
        let native_bite = equipment
            .as_ref()
            .is_some_and(|equipment| equipment.native_bite);
        // Native bites are qualified by the outer occurrence ledger. Keep their
        // blocking and reflection inputs intact and reduce only the incoming hit.
        let debuff = (native_bite && !replay && gate_magnitude > 0)
            .then(|| self.states.shield_slam_debuff(source, now.get()))
            .flatten();
        let commit = |states: &mut ChannelSpellStates, runtime: &ChannelRuntimeV1| {
            if let Some(c) = conditions {
                states.source_composite_attack_damage(
                    runtime,
                    target,
                    session,
                    magnitude,
                    kind,
                    occurrence,
                    source,
                    c.definitions,
                    c.facts,
                    c.immunities,
                    c.fence,
                    c.stamp,
                    debuff,
                )
            } else if native_bite {
                // Native bites still hit the held player during disconnect grace. Their
                // own bite ledger retains replay; the generic source-spell refusal differs.
                let position = runtime.read_actor_position(target).ok()?.position();
                let hit = states.apply_resolved_creature_bite(
                    runtime,
                    target,
                    session,
                    debuff.map_or(magnitude, |effect| effect.reduce(magnitude)),
                    kind,
                    now,
                    super::super::super::analyser::source(runtime, source),
                    crate::gameplay_transport::actor_spell::native_public_death_cause(
                        runtime, source,
                    ),
                )?;
                Some(PlayerDamageReceipt {
                    applied: hit.damage.applied,
                    health_after: hit.damage.health_after,
                    vitals_revision: hit.vitals_revision,
                    death: hit.death.map(|death| {
                        PlayerLethalReceipt::from_native_commit(
                            runtime,
                            target,
                            session,
                            hit.vitals_revision,
                            death,
                            position,
                        )
                    }),
                })
            } else {
                let receipt = states.apply_typed_attack_damage_from(
                    runtime,
                    target,
                    session,
                    magnitude,
                    kind,
                    occurrence,
                    now,
                    super::super::super::analyser::source(runtime, source),
                )?;
                if !replay && receipt.death.is_some() {
                    states.capture_native_death_cause(runtime, target, session, source);
                }
                Some(receipt)
            }
        };
        if replay {
            return commit(self.states, runtime);
        }
        if self.states.is_dead(target)
            || self.states.has_pending_spell_commit(target, session)
            || runtime.assert_actor_spell_unreserved(target).is_err()
        {
            return None;
        }
        let before = self.states.get(runtime, target, session)?;
        let dodged = (!native_bite || has_conditions)
            && gate_magnitude > 0
            && crate::spell::actor_conditions::ruse_dodges(
                runtime,
                target,
                before,
                occurrence.as_bytes(),
                0,
            );
        let (_, _, gate) = crate::spell::actor_conditions::stage_typed_hit_after_ruse(
            runtime,
            target,
            before,
            gate_magnitude,
            kind,
            now.get(),
            dodged,
        )
        .ok()?;
        let revision = before.revision().checked_add(1)?;
        let was_dead = self.states.is_dead(target);
        let plan = (gate > 0)
            .then(|| {
                prepare_incoming(
                    self.states,
                    runtime,
                    self.catalogue,
                    &self.root,
                    source,
                    target,
                    session,
                    base_damage,
                    occurrence,
                    charm_occurrence,
                )
            })
            .flatten();
        let mut parry = plan.as_ref().map_or(0, |(_, _, amount)| *amount);
        let snapshot = runtime.companion_snapshot(source).ok();
        let source_health = snapshot.as_ref().map_or(0, |snapshot| snapshot.health);
        let parry_first = equipment
            .as_ref()
            .is_some_and(|equipment| equipment.native_bite);
        let equipment_stream = equipment.as_ref().map(|equipment| equipment.stream);
        if parry_first
            && snapshot.as_ref().is_some_and(|snapshot| {
                self.states.elite_bounty(
                    runtime,
                    target,
                    session,
                    &snapshot.state.policy.definition_key,
                )
            })
        {
            parry = elite_bounty::outgoing(parry);
        }
        let equipment = if let Some(equipment) =
            equipment.filter(|equipment| equipment.element.is_some())
            && source_health > 0
        {
            let state = self.states.get(runtime, target, session)?;
            let offence = state.equipped_offence();
            let from = runtime.read_actor_position(source).ok()?.position();
            let to = runtime.read_actor_position(target).ok()?.position();
            let snapshot = snapshot.as_ref()?;
            let amount = offence.reflected(
                equipment.magnitude,
                equipment.element == Some("physical"),
                from.x.abs_diff(to.x).max(from.y.abs_diff(to.y)),
                u64::try_from(snapshot.maximum_health).ok()?,
            );
            self.states.scale_equipment_reflection(
                runtime,
                target,
                session,
                &snapshot.state.policy.definition_key,
                amount,
                now,
            )
        } else {
            0
        };
        let reflections: Vec<_> = if parry_first {
            [(source, parry), (source, equipment)]
        } else {
            [(source, equipment), (source, parry)]
        }
        .into_iter()
        .filter(|(_, amount)| *amount > 0)
        .collect();
        let has_reflection = !reflections.is_empty();
        let principal = if has_reflection {
            let lease = runtime.bound_attacker_lease(target, session).ok()?;
            Some(crate::combat::CapturedRewardPrincipal {
                character: lease.character_id(),
                lease_generation: lease.generation(),
                actor: target,
                session,
            })
        } else {
            None
        };
        if has_reflection
            && self.states.equipment_reflection_kills.len() >= runtime.actor_slot_capacity()
        {
            return None;
        }
        self.states
            .equipment_reflection_kills
            .try_reserve(usize::from(has_reflection))
            .ok()?;
        let catalogue = self.catalogue;
        let root = &self.root;
        let evaluate_minor = |states: &ChannelSpellStates,
                              runtime: &ChannelRuntimeV1,
                              source_alive_after_parry: bool| {
            if let Some((identity, race, _)) = &plan {
                evaluate_incoming_category(
                    states,
                    runtime,
                    catalogue,
                    root,
                    target,
                    session,
                    race,
                    *identity,
                    base_damage,
                    oteryn_gameplay_progression::charm_effects::CharmCategory::Minor,
                    source_alive_after_parry,
                )
            } else {
                Vec::new()
            }
        };
        let mut minor = Vec::new();
        let mut reflected = Vec::new();
        reflected.try_reserve(2).ok()?;
        let receipt = if has_reflection {
            let mut stream = b"charm-parry-source:".to_vec();
            stream.extend_from_slice(session.as_bytes());
            let sequence = if plan.is_some() {
                revision
            } else {
                stream.extend_from_slice(b":equipment:");
                stream.extend_from_slice(equipment_stream.unwrap_or_default());
                now.get()
            };
            runtime
                .commit_source_damage_batch_with_vitals(
                    &reflections,
                    target,
                    session,
                    &stream,
                    sequence,
                    now.get(),
                    |runtime, results| {
                        // The real source owner has already staged native reductions
                        // (including Enrage). Raw reflection >= HP is not a kill proof.
                        // Evaluate before the player write, against its exact successor.
                        let selected =
                            evaluate_minor(self.states, runtime, results.last()?.health_after > 0);
                        let receipt = commit(self.states, runtime)?;
                        minor = selected;
                        reflected.extend_from_slice(results);
                        Some(receipt)
                    },
                )
                .ok()??
        } else {
            minor = evaluate_minor(self.states, runtime, source_health > 0);
            commit(self.states, runtime)?
        };
        if let Some(effect) = debuff {
            self.states.consume_shield_slam(source, effect);
        }
        for (index, result) in reflected
            .iter()
            .enumerate()
            .filter(|(_, result)| result.applied)
        {
            let removed = u64::try_from(result.health_before.saturating_sub(result.health_after))
                .unwrap_or(0);
            let is_parry = parry > 0
                && if parry_first || equipment == 0 {
                    index == 0
                } else {
                    index == 1
                };
            if is_parry {
                self.states.analyser.charm_impact(
                    runtime,
                    target,
                    session,
                    super::super::super::analyser::CharmImpact {
                        target: source,
                        result: *result,
                        element: CharmElement::Physical,
                        key: PARRY_KEY,
                    },
                );
            } else {
                self.states.analyser.impact_amount(
                    target,
                    session,
                    removed,
                    Some(oteryn_protocol_oteryn::damage_element::DamageElement::Untyped),
                );
            }
            if !is_parry
                && removed > 0
                && let Some(snapshot) = &snapshot
            {
                self.states.prey_activity(
                    runtime,
                    target,
                    session,
                    PreyActivity {
                        creature: &snapshot.state.policy.definition_key,
                        kind: PreyActivityKind::DealtDamage,
                        now: now.get(),
                    },
                );
            }
            if result.health_after == 0
                && let Some(principal) = principal
            {
                self.states
                    .equipment_reflection_kills
                    .push((source, principal, now.get()));
            }
        }
        if let Some((identity, _, _)) = plan {
            apply_incoming_minor(
                self.states,
                runtime,
                &self.root,
                source,
                target,
                session,
                identity,
                now.get(),
                &minor,
            );
        }
        if !was_dead && let Some(death) = receipt.death {
            self.attack.capture_death_charm(
                runtime,
                self.states,
                self.catalogue,
                target,
                session,
                source,
                death.occurrence_bytes(),
                &self.root,
            );
        }
        Some(receipt)
    }

    fn dodge_source_attack(
        &self,
        runtime: &ChannelRuntimeV1,
        source: ExactActorRef,
        target: ExactActorRef,
        session: GameSessionId,
        occurrence: &str,
    ) -> bool {
        if self
            .states
            .source_player_health(runtime, target, session)
            .is_none()
            || self.states.has_pending_spell_commit(target, session)
            || runtime.assert_actor_spell_unreserved(target).is_err()
        {
            return false;
        }
        let Ok(creature) = runtime.companion_snapshot(source) else {
            return false;
        };
        if self
            .states
            .get(runtime, target, session)
            .is_some_and(|state| {
                crate::spell::actor_conditions::ruse_dodges(
                    runtime,
                    target,
                    state,
                    occurrence.as_bytes(),
                    0,
                )
            })
        {
            return true;
        }
        if creature.state.master.is_some() || creature.state.policy.is_familiar {
            return false;
        }
        let digest = Sha256::new()
            .chain_update(b"oteryn.charm.source.v1")
            .chain_update(occurrence.as_bytes())
            .finalize();
        let mut identity = [0; 16];
        identity.copy_from_slice(&digest[..16]);
        evaluate(
            self.states,
            runtime,
            self.catalogue,
            target,
            session,
            &creature.state.policy.definition_key,
            &self.root,
            DecisionOccurrenceId::from_bytes(identity),
            CharmHookEvent::IncomingCreatureAttack,
        )
        .iter()
        .any(|outcome| matches!(effect(outcome), Some(CharmEffectOutcome::DodgeAttack)))
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "preserve the existing native owner ABI"
    )]
    fn reflect_equipment_damage(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        source: ExactActorRef,
        target: ExactActorRef,
        session: GameSessionId,
        element: Option<&str>,
        magnitude: u32,
        stream: &[u8],
        now: crate::foundation::owner_timer::SemanticTimeMicros,
    ) -> bool {
        if self.states.is_dead(target)
            || self.states.has_pending_spell_commit(target, session)
            || runtime.assert_actor_spell_unreserved(target).is_err()
            || !runtime
                .player_control_facts(target, session)
                .is_ok_and(|facts| facts.control_loss.is_none())
            || !self
                .states
                .get(runtime, target, session)
                .is_some_and(|state| state.owned_conditions().accepts_time(now.get()))
        {
            return false;
        }

        PlayerLethalVitals::reflect_equipment_damage(
            self.states,
            runtime,
            source,
            target,
            session,
            element,
            magnitude,
            stream,
            now,
        )
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "preserve the existing native owner ABI"
    )]
    fn apply_source_appearance_batch(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        fence: &crate::foundation::ScopeRuntimeFence,
        stamp: crate::foundation::RuntimeWorkStamp,
        source: ExactActorRef,
        definitions: &[crate::foundation::ConditionDefinition],
        targets: &[SourceAppearanceTarget<'_>],
    ) -> Option<Vec<SourceAppearanceReceipt>> {
        PlayerLethalVitals::apply_source_appearance_batch(
            self.states,
            runtime,
            fence,
            stamp,
            source,
            definitions,
            targets,
        )
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "preserve the existing native owner ABI"
    )]
    fn apply_source_appearance_batch_current(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        stamp: crate::foundation::RuntimeWorkStamp,
        source: ExactActorRef,
        definitions: &[crate::foundation::ConditionDefinition],
        targets: &[SourceAppearanceTarget<'_>],
    ) -> Option<Vec<SourceAppearanceReceipt>> {
        PlayerLethalVitals::apply_source_appearance_batch_current(
            self.states,
            runtime,
            stamp,
            source,
            definitions,
            targets,
        )
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "preserve the existing native owner ABI"
    )]
    fn source_player_health(
        &self,
        runtime: &ChannelRuntimeV1,
        target: ExactActorRef,
        session: GameSessionId,
    ) -> Option<(u32, u32, u64)> {
        PlayerLethalVitals::source_player_health(self.states, runtime, target, session)
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "preserve the existing native owner ABI"
    )]
    fn apply_source_player_heal(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        target: ExactActorRef,
        session: GameSessionId,
        magnitude: u32,
        occurrence: &str,
        now: crate::foundation::owner_timer::SemanticTimeMicros,
    ) -> Option<PlayerHealReceipt> {
        PlayerLethalVitals::apply_source_player_heal(
            self.states,
            runtime,
            target,
            session,
            magnitude,
            occurrence,
            now,
        )
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "preserve the existing native owner ABI"
    )]
    fn remove_attack_invisibility(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        target: ExactActorRef,
        session: GameSessionId,
        source: ExactActorRef,
        now: u64,
        fence: &crate::foundation::ScopeRuntimeFence,
        stamp: crate::foundation::RuntimeWorkStamp,
    ) -> bool {
        PlayerLethalVitals::remove_attack_invisibility(
            self.states,
            runtime,
            target,
            session,
            source,
            now,
            fence,
            stamp,
        )
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "preserve the existing native owner ABI"
    )]
    fn apply_attack_mana_drain(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        target: ExactActorRef,
        session: GameSessionId,
        magnitude: u32,
        occurrence: &str,
        now: crate::foundation::owner_timer::SemanticTimeMicros,
    ) -> Option<PlayerManaDrainReceipt> {
        PlayerLethalVitals::apply_attack_mana_drain(
            self.states,
            runtime,
            target,
            session,
            magnitude,
            occurrence,
            now,
        )
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "preserve the existing native owner ABI"
    )]
    fn apply_attack_conditions(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        target: ExactActorRef,
        session: GameSessionId,
        occurrence: &str,
        source: ExactActorRef,
        definitions: &[crate::foundation::ConditionDefinition],
        facts: &crate::foundation::ApplicationFacts<'_>,
        immunities: &[crate::foundation::ConditionType],
        fence: &crate::foundation::ScopeRuntimeFence,
        stamp: crate::foundation::RuntimeWorkStamp,
    ) -> bool {
        PlayerLethalVitals::apply_attack_conditions(
            self.states,
            runtime,
            target,
            session,
            occurrence,
            source,
            definitions,
            facts,
            immunities,
            fence,
            stamp,
        )
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "preserve the existing native owner ABI"
    )]
    fn apply_composite_attack_damage(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        target: ExactActorRef,
        session: GameSessionId,
        magnitude: u32,
        occurrence: &str,
        source: ExactActorRef,
        definitions: &[crate::foundation::ConditionDefinition],
        facts: &crate::foundation::ApplicationFacts<'_>,
        immunities: &[crate::foundation::ConditionType],
        fence: &crate::foundation::ScopeRuntimeFence,
        stamp: crate::foundation::RuntimeWorkStamp,
    ) -> Option<PlayerDamageReceipt> {
        self.apply_source_incoming_hit(
            runtime,
            source,
            target,
            session,
            magnitude,
            magnitude,
            None,
            PlayerHitKind::Mitigated,
            occurrence,
            SemanticTimeMicros::from_micros(facts.now),
            Some(SourceHitConditions {
                definitions,
                facts,
                immunities,
                fence: Some(fence),
                stamp,
            }),
            None,
        )
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "preserve the existing native owner ABI"
    )]
    fn apply_typed_attack_damage(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        target: ExactActorRef,
        session: GameSessionId,
        magnitude: u32,
        kind: PlayerHitKind,
        occurrence: &str,
        now: crate::foundation::owner_timer::SemanticTimeMicros,
    ) -> Option<PlayerDamageReceipt> {
        PlayerLethalVitals::apply_typed_attack_damage(
            self.states,
            runtime,
            target,
            session,
            magnitude,
            kind,
            occurrence,
            now,
        )
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "preserve the existing native owner ABI"
    )]
    fn apply_typed_composite_attack_damage(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        target: ExactActorRef,
        session: GameSessionId,
        magnitude: u32,
        kind: PlayerHitKind,
        occurrence: &str,
        source: ExactActorRef,
        definitions: &[crate::foundation::ConditionDefinition],
        facts: &crate::foundation::ApplicationFacts<'_>,
        immunities: &[crate::foundation::ConditionType],
        fence: &crate::foundation::ScopeRuntimeFence,
        stamp: crate::foundation::RuntimeWorkStamp,
    ) -> Option<PlayerDamageReceipt> {
        self.apply_source_incoming_hit(
            runtime,
            source,
            target,
            session,
            magnitude,
            magnitude,
            None,
            kind,
            occurrence,
            SemanticTimeMicros::from_micros(facts.now),
            Some(SourceHitConditions {
                definitions,
                facts,
                immunities,
                fence: Some(fence),
                stamp,
            }),
            None,
        )
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "preserve the existing native owner ABI"
    )]
    fn apply_typed_composite_attack_damage_current(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        target: ExactActorRef,
        session: GameSessionId,
        magnitude: u32,
        kind: PlayerHitKind,
        occurrence: &str,
        source: ExactActorRef,
        definitions: &[crate::foundation::ConditionDefinition],
        facts: &crate::foundation::ApplicationFacts<'_>,
        immunities: &[crate::foundation::ConditionType],
        stamp: crate::foundation::RuntimeWorkStamp,
    ) -> Option<PlayerDamageReceipt> {
        self.apply_source_incoming_hit(
            runtime,
            source,
            target,
            session,
            magnitude,
            magnitude,
            None,
            kind,
            occurrence,
            SemanticTimeMicros::from_micros(facts.now),
            Some(SourceHitConditions {
                definitions,
                facts,
                immunities,
                fence: None,
                stamp,
            }),
            None,
        )
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "preserve the existing native owner ABI"
    )]
    fn apply_attack_conditions_current(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        target: ExactActorRef,
        session: GameSessionId,
        occurrence: &str,
        source: ExactActorRef,
        definitions: &[crate::foundation::ConditionDefinition],
        facts: &crate::foundation::ApplicationFacts<'_>,
        immunities: &[crate::foundation::ConditionType],
        stamp: crate::foundation::RuntimeWorkStamp,
    ) -> bool {
        PlayerLethalVitals::apply_attack_conditions_current(
            self.states,
            runtime,
            target,
            session,
            occurrence,
            source,
            definitions,
            facts,
            immunities,
            stamp,
        )
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "preserve the existing native owner ABI"
    )]
    fn apply_composite_attack_damage_current(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        target: ExactActorRef,
        session: GameSessionId,
        magnitude: u32,
        occurrence: &str,
        source: ExactActorRef,
        definitions: &[crate::foundation::ConditionDefinition],
        facts: &crate::foundation::ApplicationFacts<'_>,
        immunities: &[crate::foundation::ConditionType],
        stamp: crate::foundation::RuntimeWorkStamp,
    ) -> Option<PlayerDamageReceipt> {
        self.apply_source_incoming_hit(
            runtime,
            source,
            target,
            session,
            magnitude,
            magnitude,
            None,
            PlayerHitKind::Mitigated,
            occurrence,
            SemanticTimeMicros::from_micros(facts.now),
            Some(SourceHitConditions {
                definitions,
                facts,
                immunities,
                fence: None,
                stamp,
            }),
            None,
        )
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "preserve the existing native owner ABI"
    )]
    fn remove_attack_invisibility_current(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        target: ExactActorRef,
        session: GameSessionId,
        source: ExactActorRef,
        now: u64,
        stamp: crate::foundation::RuntimeWorkStamp,
    ) -> bool {
        PlayerLethalVitals::remove_attack_invisibility_current(
            self.states,
            runtime,
            target,
            session,
            source,
            now,
            stamp,
        )
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "preserve the existing native owner ABI"
    )]
    fn apply_attack_damage(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        target: ExactActorRef,
        session: GameSessionId,
        magnitude: u32,
        occurrence: &str,
        now: crate::foundation::owner_timer::SemanticTimeMicros,
    ) -> Option<PlayerDamageReceipt> {
        PlayerLethalVitals::apply_attack_damage(
            self.states,
            runtime,
            target,
            session,
            magnitude,
            occurrence,
            now,
        )
    }
    #[allow(
        clippy::too_many_arguments,
        reason = "preserve the source-qualified native owner ABI"
    )]
    fn apply_source_mana_drain(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        source: ExactActorRef,
        target: ExactActorRef,
        session: GameSessionId,
        magnitude: u32,
        occurrence: &str,
        now: SemanticTimeMicros,
    ) -> Option<PlayerManaDrainReceipt> {
        self.states.apply_charm_mana_drain(
            runtime,
            self.catalogue,
            &self.root,
            source,
            target,
            session,
            magnitude,
            occurrence,
            now,
        )
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "retain source identity through the existing native hit ABI"
    )]
    fn apply_source_typed_attack_damage(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        source: ExactActorRef,
        target: ExactActorRef,
        session: GameSessionId,
        magnitude: u32,
        kind: PlayerHitKind,
        occurrence: &str,
        now: SemanticTimeMicros,
    ) -> Option<PlayerDamageReceipt> {
        self.apply_source_incoming_hit(
            runtime, source, target, session, magnitude, magnitude, None, kind, occurrence, now,
            None, None,
        )
    }
}
