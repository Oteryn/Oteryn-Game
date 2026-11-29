//! Conditions consume the sole native actor-slot store.
use super::*;
#[cfg(test)]
use crate::foundation::ConditionOwnerError;
use crate::foundation::{
    ActorConditionTransition, ApplicationFacts, AttributeModifiers, ConditionDefinition,
    ConditionSource, ConditionType, RuntimeWorkStamp, ScopeRuntimeFence, StatusKind,
};
use crate::monster_combat_lane::native_conditions::*;

#[cfg(test)]
#[path = "actor_charm_cleanse_tests.rs"]
mod actor_charm_cleanse_tests;

impl ChannelSpellStates {
    fn condition_player_current(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> bool {
        !self.is_dead(actor)
            && self
                .get(runtime, actor, session)
                .is_some_and(|s| s.vitals().health > 0)
            && runtime
                .player_control_facts(actor, session)
                .is_ok_and(|f| f.control_loss.is_none())
    }
    fn condition_actor_current(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: Option<GameSessionId>,
    ) -> bool {
        match session {
            Some(session) => self.condition_player_current(runtime, actor, session),
            None => creature_current(runtime, actor),
        }
    }
    /// Qualified source definitions are resolved by the existing loaded-catalog consumer.
    /// This adapter does not grant a raw network payload a definition or Combat authority.
    // Keep prepare_native_conditions ABI explicit: current runtime owner, independent fence/stamp, exact actor/session/source and occurrence/policy facts are separate admission inputs.
    #[allow(clippy::too_many_arguments)]
    pub fn prepare_native_conditions(
        &self,
        runtime: &ChannelRuntimeV1,
        fence: &ScopeRuntimeFence,
        stamp: RuntimeWorkStamp,
        target: ExactActorRef,
        session: Option<GameSessionId>,
        source: ConditionSource,
        definitions: &[ConditionDefinition],
        immunities: &[ConditionType],
        facts: ApplicationFacts<'_>,
        policy: &mut impl NativeConditionAdmission,
    ) -> Result<NativeConditionApplication, NativeConditionError> {
        if session.is_some() {
            return Err(NativeConditionError::CombatRefused);
        }
        if !current_owner(runtime, fence, stamp) {
            return Err(NativeConditionError::StaleOwner);
        }
        if !self.condition_actor_current(runtime, target, session)
            || !self.condition_actor_current(runtime, source.actor, source.session)
        {
            return Err(NativeConditionError::StaleActor);
        }
        if policy.current_allowed(runtime, target, source) != Some(true) {
            return Err(NativeConditionError::CombatRefused);
        }
        let plan = runtime
            .prepare_actor_condition(
                target,
                session,
                ActorConditionTransition::ApplyBatch {
                    definitions,
                    source,
                    immunities,
                    facts,
                },
                SemanticTimeMicros::from_micros(facts.now),
            )
            .map_err(NativeConditionError::Owner)?;
        Ok(NativeConditionApplication {
            plan,
            pin: Pin::current(runtime),
            stamp,
            target,
            session,
            source,
        })
    }
    /// A source-qualified concrete cure, staged beside a spell HP/mana projection.
    // Keep prepare_native_type_cure ABI explicit: current runtime owner, independent fence/stamp, exact actor/session/source and occurrence/policy facts are separate admission inputs.
    #[allow(clippy::too_many_arguments)]
    pub fn prepare_native_type_cure(
        &self,
        runtime: &ChannelRuntimeV1,
        fence: &ScopeRuntimeFence,
        stamp: RuntimeWorkStamp,
        target: ExactActorRef,
        session: Option<GameSessionId>,
        source: ConditionSource,
        kind: ConditionType,
        facts: ApplicationFacts<'_>,
        policy: &mut impl NativeConditionAdmission,
    ) -> Result<NativeConditionApplication, NativeConditionError> {
        if session.is_some() {
            return Err(NativeConditionError::CombatRefused);
        }
        if !current_owner(runtime, fence, stamp) {
            return Err(NativeConditionError::StaleOwner);
        }
        if !self.condition_actor_current(runtime, target, session)
            || !self.condition_actor_current(runtime, source.actor, source.session)
        {
            return Err(NativeConditionError::StaleActor);
        }
        if policy.current_allowed(runtime, target, source) != Some(true) {
            return Err(NativeConditionError::CombatRefused);
        }
        let plan = runtime
            .prepare_actor_condition(
                target,
                session,
                ActorConditionTransition::RemoveType {
                    kind,
                    source,
                    facts,
                },
                SemanticTimeMicros::from_micros(facts.now),
            )
            .map_err(NativeConditionError::Owner)?;
        Ok(NativeConditionApplication {
            plan,
            pin: Pin::current(runtime),
            stamp,
            target,
            session,
            source,
        })
    }
    /// Reusable current facts check for the atomic HP/conditions consumer. Native slot plan
    /// preimage validation and infallible joint publication remain that consumer's job.
    pub fn validate_native_conditions(
        &self,
        runtime: &ChannelRuntimeV1,
        fence: &ScopeRuntimeFence,
        stamp: RuntimeWorkStamp,
        application: &NativeConditionApplication,
        policy: &mut impl NativeConditionAdmission,
    ) -> Result<(), NativeConditionError> {
        if stamp != application.stamp || !current_owner(runtime, fence, stamp) {
            return Err(NativeConditionError::StaleOwner);
        }
        if Pin::current(runtime) != application.pin {
            return Err(NativeConditionError::ContentChanged);
        }
        if !self.condition_actor_current(runtime, application.target, application.session)
            || !self.condition_actor_current(
                runtime,
                application.source.actor,
                application.source.session,
            )
        {
            return Err(NativeConditionError::StaleActor);
        }
        if policy.current_allowed(runtime, application.target, application.source) != Some(true) {
            return Err(NativeConditionError::CombatRefused);
        }
        Ok(())
    }
    /// Conditions-only publication. A combined damage/conditions effect uses the native atomic
    /// HP bridge with `native_plan`, never HP followed by this independently fallible method.
    pub fn commit_native_conditions(
        &self,
        runtime: &mut ChannelRuntimeV1,
        fence: &ScopeRuntimeFence,
        stamp: RuntimeWorkStamp,
        application: &NativeConditionApplication,
        policy: &mut impl NativeConditionAdmission,
        now: SemanticTimeMicros,
    ) -> Result<bool, NativeConditionError> {
        self.validate_native_conditions(runtime, fence, stamp, application, policy)?;
        runtime
            .commit_actor_condition(&application.plan, now)
            .map_err(NativeConditionError::Owner)
    }
    pub fn native_condition_movement_allowed(
        &self,
        runtime: &ChannelRuntimeV1,
        target: ExactActorRef,
        session: GameSessionId,
        now: SemanticTimeMicros,
    ) -> bool {
        if !self.condition_player_current(runtime, target, session) {
            return false;
        }
        let Some(state) = self.get(runtime, target, session) else {
            return false;
        };
        let store = state.owned_conditions();
        store.accepts_time(now.get())
            && !store.has_status(
                oteryn_gameplay_domain::domain::condition::StatusKind::Rooted,
                now.get(),
            )
            && !store.has_status(
                oteryn_gameplay_domain::domain::condition::StatusKind::Feared,
                now.get(),
            )
    }
    pub fn native_effective_attributes(
        &self,
        runtime: &ChannelRuntimeV1,
        target: ExactActorRef,
        session: GameSessionId,
        now: SemanticTimeMicros,
    ) -> Option<AttributeModifiers> {
        if !self.condition_player_current(runtime, target, session) {
            return None;
        }
        let store = self.get(runtime, target, session)?.owned_conditions();
        if !store.accepts_time(now.get()) {
            return None;
        }
        let values = store.effective_attributes(now.get());
        let map = |value: Option<
            oteryn_gameplay_domain::domain::condition::attributes::AttributeModifier,
        >| {
            value.map(|v| match v {
                oteryn_gameplay_domain::domain::condition::attributes::AttributeModifier::Add(n) => {
                    crate::foundation::AttributeModifier::Add(n)
                }
                oteryn_gameplay_domain::domain::condition::attributes::AttributeModifier::PercentOfBase(n) => {
                    crate::foundation::AttributeModifier::PercentOfBase(n)
                }
            })
        };
        Some(AttributeModifiers {
            melee: map(values.melee),
            distance: map(values.distance),
            magic_points: map(values.magic_points),
            shielding: map(values.shielding),
            fishing: map(values.fishing),
        })
    }
    pub fn native_actor_invisible(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: Option<GameSessionId>,
        now: SemanticTimeMicros,
    ) -> Option<bool> {
        if !self.condition_actor_current(runtime, actor, session) {
            return None;
        }
        match session {
            Some(session) => self
                .get(runtime, actor, session)?
                .owned_invisible_at(now.get())
                .ok(),
            None => {
                runtime.actor_active_speed_delta(actor, None, now).ok()?;
                let store = runtime.actor_conditions(actor, None).ok()?;
                Some(
                    store.invisible_at(now.get())
                        || store.has_status(StatusKind::Invisible, now.get()),
                )
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::foundation::{ConditionSourceKind, ConditionValues};
    #[test]
    fn native_self_use_creature_requires_exact_self_target() {
        let (mut runtime, player, session) = super::super::tests::runtime_with_player(0x7b);
        let creature = runtime
            .admit_test_creature(crate::foundation::MovementLocalPosition {
                x: 0,
                y: 0,
                floor: 0,
            })
            .unwrap();
        let root = GameplayDecisionRoot::from_bytes([10; 32]);
        let defs = [ConditionDefinition::new(
            "source.self.invisible",
            1,
            ConditionValues::TimedStatus {
                kind: StatusKind::Invisible,
                duration_ms: 1000,
            },
        )
        .unwrap()];
        let source = ConditionSource {
            actor: creature,
            session: None,
            kind: ConditionSourceKind::SelfUse,
        };
        let mut facts = ApplicationFacts {
            now: 0,
            base_speed: 110,
            mana_shield_capacity: 0,
            target_reentry_protected: false,
            source_reentry_protected: false,
            target_is_player: false,
            decision_root: &root,
            occurrence: DecisionOccurrenceId::from_bytes([98; 16]),
        };
        let plan = runtime
            .prepare_actor_condition(
                creature,
                None,
                ActorConditionTransition::ApplyBatch {
                    definitions: &defs,
                    source,
                    immunities: &[],
                    facts,
                },
                SemanticTimeMicros::from_micros(0),
            )
            .unwrap();
        runtime
            .commit_actor_condition(&plan, SemanticTimeMicros::from_micros(0))
            .unwrap();
        assert!(
            runtime
                .actor_conditions(creature, None)
                .unwrap()
                .has_status(StatusKind::Invisible, 0)
        );
        facts.target_is_player = true;
        facts.occurrence = DecisionOccurrenceId::from_bytes([99; 16]);
        assert_eq!(
            runtime.prepare_actor_condition(
                player,
                Some(session),
                ActorConditionTransition::ApplyBatch {
                    definitions: &defs,
                    source,
                    immunities: &[],
                    facts
                },
                SemanticTimeMicros::from_micros(0)
            ),
            Err(ConditionOwnerError::FactsMismatch)
        );
        assert!(
            runtime
                .actor_conditions(player, Some(session))
                .unwrap()
                .instances()
                .is_empty()
        );
    }
}

impl ChannelSpellStates {
    // Keep commit_source_area_heal_and_paralysis_removal ABI explicit: current runtime owner, independent fence/stamp, exact actor/session/source and occurrence/policy facts are separate admission inputs.
    #[allow(clippy::too_many_arguments)]
    pub fn commit_source_area_heal_and_paralysis_removal(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        content: [u8; 32],
        heal: &[(ExactActorRef, String, u64, u64)],
        cure: &[ExactActorRef],
        now: u64,
        fence: &ScopeRuntimeFence,
        stamp: RuntimeWorkStamp,
    ) -> Result<
        Vec<crate::foundation::OwnerDamageResult>,
        oteryn_gameplay_domain::domain::carrier_values::CarrierError,
    > {
        if !current_owner(runtime, fence, stamp) {
            return Err(oteryn_gameplay_domain::domain::carrier_values::CarrierError::WrongScope);
        }
        runtime.commit_source_creature_heal_and_cure(content, heal, cure, now)
    }
    // Keep commit_self_heal_and_paralysis_removal ABI explicit: current runtime owner, independent fence/stamp, exact actor/session/source and occurrence/policy facts are separate admission inputs.
    #[allow(clippy::too_many_arguments)]
    pub fn commit_self_heal_and_paralysis_removal(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        ledger: &mut crate::foundation::CreatureSelfHealLedger,
        registration: &crate::foundation::CreatureSelfHealRegistration,
        actor: ExactActorRef,
        sequence: u64,
        draw: i64,
        now: u64,
        fence: &ScopeRuntimeFence,
        stamp: RuntimeWorkStamp,
    ) -> Result<
        crate::foundation::OwnerDamageResult,
        oteryn_gameplay_domain::domain::carrier_values::CarrierError,
    > {
        if !current_owner(runtime, fence, stamp) {
            return Err(oteryn_gameplay_domain::domain::carrier_values::CarrierError::WrongScope);
        }
        runtime.commit_creature_self_heal_and_cure(ledger, registration, actor, sequence, draw, now)
    }
}

/// One latest source receipt per current player, bounded by native player admission.
/// No instance/store is held here: this is source input identity and an HP/no-HP receipt.
pub(super) struct NativeSecondaryMemo {
    pub(super) actor: ExactActorRef,
    pub(super) session: GameSessionId,
    pub(super) occurrence: String,
    binding: [u8; 32],
    root: GameplayDecisionRoot,
    receipt: Option<crate::player_lethal::PlayerDamageReceipt>,
}
impl std::fmt::Debug for NativeSecondaryMemo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NativeSecondaryMemo")
            .field("actor", &self.actor)
            .field("receipt", &self.receipt)
            .finish_non_exhaustive()
    }
}
impl ChannelSpellStates {
    // Keep native_composite_conditions ABI explicit: current runtime owner, independent fence/stamp, exact actor/session/source and occurrence/policy facts are separate admission inputs.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::gameplay_transport) fn native_composite_conditions(
        &mut self,
        runtime: &ChannelRuntimeV1,
        target: ExactActorRef,
        session: GameSessionId,
        occurrence: &str,
        source: ExactActorRef,
        definitions: &[ConditionDefinition],
        facts: &ApplicationFacts<'_>,
        immunities: &[ConditionType],
        magnitude: Option<u32>,
        kind: crate::player_lethal::PlayerHitKind,
        fence: Option<&ScopeRuntimeFence>,
        stamp: RuntimeWorkStamp,
    ) -> Option<Option<crate::player_lethal::PlayerDamageReceipt>> {
        use crate::player_lethal::{PlayerDamageReceipt, PlayerLethalReceipt};
        let current = fence.or_else(|| runtime.owner_fence().ok())?;
        if !current_owner(runtime, current, stamp)
            || !creature_current(runtime, source)
            || definitions.is_empty()
            || definitions.len() > 16
            || !facts.target_is_player
        {
            return None;
        }
        let text = Self::source_occurrence_text(occurrence)?;
        // Source definitions/Combat admission facts come from this same owning source cast;
        // the existing source caller has already validated current loaded catalog and tile.
        let binding: [u8; 32] = Sha256::digest(
            format!(
                "{:?}:{:?}:{:?}:{:?}:{:?}:{:?}",
                Pin::current(runtime),
                source,
                definitions,
                (
                    facts.now,
                    facts.base_speed,
                    facts.mana_shield_capacity,
                    facts.target_reentry_protected,
                    facts.source_reentry_protected,
                    facts.target_is_player,
                    facts.occurrence
                ),
                immunities,
                (magnitude, kind)
            )
            .as_bytes(),
        )
        .into();
        self.source_secondary_memos
            .retain(|m| runtime.player_control_facts(m.actor, m.session).is_ok());
        let old = self
            .source_secondary_memos
            .iter()
            .position(|m| m.actor == target && m.session == session);
        if let Some(i) = old {
            let m = &self.source_secondary_memos[i];
            if m.occurrence == occurrence {
                return (m.binding == binding && m.root == *facts.decision_root)
                    .then_some(m.receipt);
            }
        }
        if !self.condition_player_current(runtime, target, session)
            || self.has_pending_spell_commit(target, session)
            || runtime.assert_actor_spell_unreserved(target).is_err()
        {
            return None;
        }
        // A primary-only receipt must never acquire secondary effects on retry.
        if self
            .source_damage
            .iter()
            .any(|m| m.actor == target && m.session == session && m.occurrence == occurrence)
        {
            return None;
        }
        if old.is_none() {
            self.source_secondary_memos.try_reserve(1).ok()?;
        }
        let damage_text = magnitude.map(|_| text.clone());
        let damage_old = self
            .source_damage
            .iter()
            .position(|m| m.actor == target && m.session == session);
        if magnitude.is_some() && damage_old.is_none() {
            self.source_damage.try_reserve(1).ok()?;
        }
        let before = self.get(runtime, target, session)?;
        #[cfg(feature = "qualification-cast-evidence")]
        let (poison_key, previous_poison) = {
            use oteryn_gameplay_domain::domain::condition::{ConflictKey, DotElement};
            let key = ConflictKey::Element(DotElement::Poison);
            let previous = before
                .owned_conditions()
                .get(key)
                .map(|value| value.started_at());
            (key, previous)
        };
        let mut next = before.clone();
        let mut primary = None;
        if let Some(amount) = magnitude {
            let amount = runtime
                .soul_war_hatred_player_primary(source, amount)
                .ok()?;
            let (successor, damage) = crate::spell::actor_conditions::stage_typed_hit_in_world(
                runtime, target, &next, amount, kind, facts.now,
            )
            .ok()?;
            next = successor;
            primary = Some(damage);
        }
        if next.vitals().health > 0 {
            let label = format!("creature:{}", super::hex(&source.placement_identity()));
            let historical = super::native_public_death_cause(runtime, source)
                .and_then(|cause| cause.historical_source());
            next = next.stage_source_player_conditions_with_history(
                label,
                definitions,
                immunities,
                facts,
                historical.as_ref(),
            )?;
        }
        let changed = next != *before;
        let revision = if changed {
            before.revision().checked_add(1)?
        } else {
            before.revision()
        };
        next.source_set_batch_revision(revision);
        let death = if next.vitals().health == 0 {
            let cell = runtime.read_actor_position(target).ok()?.position();
            self.deaths.try_reserve(1).ok()?;
            Some(PlayerDeath {
                public_cause: super::native_public_death_cause(runtime, source),
                occurrence: (self.mint_death)()?,
                cell,
            })
        } else {
            None
        };
        let receipt = primary.map(|damage| PlayerDamageReceipt {
            applied: damage.applied,
            health_after: damage.health_after,
            vitals_revision: revision,
            death: death.map(|d| {
                PlayerLethalReceipt::from_native_commit(
                    runtime,
                    target,
                    session,
                    revision,
                    *d.occurrence.as_bytes(),
                    d.cell,
                )
            }),
        });
        #[cfg(feature = "qualification-cast-evidence")]
        let applied_poison = next.owned_conditions().get(poison_key).and_then(|value| {
            (previous_poison != Some(value.started_at()))
                .then(|| (value.started_at(), value.provenance().source.clone()))
        });
        if changed && !self.commit(runtime, target, session, next) {
            return None;
        }
        #[cfg(feature = "qualification-cast-evidence")]
        if let Some((applied_us, Some(provenance))) = applied_poison {
            crate::gameplay_transport::operator_event(&format!(
                "event=qualification_poison_applied session={} source={provenance} generation={} applied_us={applied_us}",
                crate::gameplay_transport::format_connection_trace(*session.as_bytes()),
                source.actor_local_generation(),
            ));
        }
        if let Some(death) = death {
            self.deaths.push((target, session, death));
        }
        if let (Some(magnitude), Some(receipt), Some(damage_text)) =
            (magnitude, receipt, damage_text)
        {
            let memo = NativeSourceMemo {
                source_primary: Some((source, magnitude)),
                actor: target,
                session,
                occurrence: damage_text,
                magnitude,
                kind: Some(kind),
                receipt,
            };
            if let Some(i) = damage_old {
                self.source_damage[i] = memo
            } else {
                self.source_damage.push(memo)
            }
        }
        let memo = NativeSecondaryMemo {
            actor: target,
            session,
            occurrence: text,
            binding,
            root: facts.decision_root.clone(),
            receipt,
        };
        if let Some(i) = old {
            self.source_secondary_memos[i] = memo
        } else {
            self.source_secondary_memos.push(memo)
        }
        Some(receipt)
    }
    // Keep native_remove_attack_invisibility ABI explicit: current runtime owner, independent fence/stamp, exact actor/session/source and occurrence/policy facts are separate admission inputs.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn native_remove_attack_invisibility(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        target: ExactActorRef,
        session: GameSessionId,
        source: ExactActorRef,
        now: u64,
        fence: Option<&ScopeRuntimeFence>,
        stamp: RuntimeWorkStamp,
    ) -> bool {
        let current = fence.or_else(|| runtime.owner_fence().ok());
        if current.is_none_or(|fence| !current_owner(runtime, fence, stamp))
            || !creature_current(runtime, source)
            || !self.condition_player_current(runtime, target, session)
            || self.has_pending_spell_commit(target, session)
            || runtime.assert_actor_spell_unreserved(target).is_err()
        {
            return false;
        }
        // Exact accepted work stamp plus target/source identifies this already admitted
        // secondary-only owner action. No fake HP hit or fabricated ApplicationFacts.
        let Some(before) = self.get(runtime, target, session) else {
            return false;
        };
        let Some(next) = before.stage_source_remove_invisibility(now) else {
            return false;
        };
        if next.revision() == before.revision() {
            return true;
        }
        self.commit(runtime, target, session, next)
    }
}

#[cfg(test)]
mod native_composite_tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::foundation::{ConditionValues, ScopeOwnershipGeneration};
    use crate::player_lethal::PlayerLethalVitals;
    fn ready(
        tag: u8,
    ) -> (
        ChannelRuntimeV1,
        ChannelSpellStates,
        ExactActorRef,
        GameSessionId,
        ExactActorRef,
        ScopeRuntimeFence,
        RuntimeWorkStamp,
    ) {
        let (mut r, a, g) = super::super::tests::runtime_with_player(tag);
        r.initialize_first_entry_position(a).unwrap();
        let origin = r.read_actor_position(a).unwrap().position();
        let caster = r
            .admit_source_pinned_lab_creature(
                crate::foundation::MovementLocalPosition {
                    x: origin.x + 1,
                    y: origin.y,
                    floor: origin.floor,
                },
                "test:creature",
                20,
            )
            .unwrap();
        assert_eq!(
            r.read_actor_position(a).unwrap().context(),
            r.pinned_movement_context()
        );
        assert_eq!(
            r.read_actor_position(caster).unwrap().context(),
            r.pinned_movement_context()
        );
        let mut states = ChannelSpellStates::default();
        states
            .initialize(
                &r,
                a,
                g,
                super::super::tests::FACTS,
                (0, 0),
                SemanticTimeMicros::from_micros(0),
            )
            .unwrap();
        let b = r.binding();
        let (fence, stamp) =
            crate::foundation::crystal_timer_fixture(b.runtime_scope(), b.scope_generation())
                .unwrap();
        (r, states, a, g, caster, fence, stamp)
    }
    fn facts(root: &GameplayDecisionRoot) -> ApplicationFacts<'_> {
        ApplicationFacts {
            now: 0,
            base_speed: 110,
            mana_shield_capacity: 0,
            target_reentry_protected: false,
            source_reentry_protected: false,
            target_is_player: true,
            decision_root: root,
            occurrence: DecisionOccurrenceId::from_bytes([102; 16]),
        }
    }
    fn definitions() -> [ConditionDefinition; 1] {
        [ConditionDefinition::new(
            "native.source.invisible",
            1,
            ConditionValues::TimedStatus {
                kind: StatusKind::Invisible,
                duration_ms: 1000,
            },
        )
        .unwrap()]
    }
    #[test]
    fn current_source_conditions_share_atomic_damage_and_replay_then_refuse_retirement() {
        let (mut runtime, mut states, player, session, source, _, _) = ready(0x7e);
        let stamp = runtime.issue_owner_work().unwrap();
        let root = GameplayDecisionRoot::from_bytes([13; 32]);
        let definitions = definitions();
        let health = states
            .get(&runtime, player, session)
            .unwrap()
            .vitals()
            .health;
        assert!(states.apply_attack_conditions_current(
            &mut runtime,
            player,
            session,
            "current:secondary",
            source,
            &definitions,
            &facts(&root),
            &[],
            stamp,
        ));
        assert_eq!(
            states
                .get(&runtime, player, session)
                .unwrap()
                .vitals()
                .health,
            health
        );
        assert!(states.source_damage.is_empty());
        assert!(states.remove_attack_invisibility_current(
            &mut runtime,
            player,
            session,
            source,
            0,
            stamp,
        ));
        assert_eq!(
            states
                .get(&runtime, player, session)
                .unwrap()
                .owned_invisible_at(0),
            Ok(false)
        );
        let receipt = states
            .apply_composite_attack_damage_current(
                &mut runtime,
                player,
                session,
                3,
                "current:composite",
                source,
                &definitions,
                &facts(&root),
                &[],
                stamp,
            )
            .unwrap();
        assert_eq!(receipt.health_after, health - 3);
        assert_eq!(
            states
                .get(&runtime, player, session)
                .unwrap()
                .owned_invisible_at(0),
            Ok(true)
        );
        let before = states.get(&runtime, player, session).cloned();
        assert_eq!(
            states.apply_composite_attack_damage_current(
                &mut runtime,
                player,
                session,
                3,
                "current:composite",
                source,
                &definitions,
                &facts(&root),
                &[],
                stamp,
            ),
            Some(receipt)
        );
        assert!(
            states
                .apply_composite_attack_damage_current(
                    &mut runtime,
                    player,
                    session,
                    4,
                    "current:composite",
                    source,
                    &definitions,
                    &facts(&root),
                    &[],
                    stamp,
                )
                .is_none()
        );
        assert_eq!(states.get(&runtime, player, session).cloned(), before);
        let memos = states.source_secondary_memos.len();
        runtime.retire_owner_cycle();
        assert!(
            states
                .apply_composite_attack_damage_current(
                    &mut runtime,
                    player,
                    session,
                    3,
                    "current:retired",
                    source,
                    &definitions,
                    &facts(&root),
                    &[],
                    stamp,
                )
                .is_none()
        );
        assert!(!states.apply_attack_conditions_current(
            &mut runtime,
            player,
            session,
            "current:retired",
            source,
            &definitions,
            &facts(&root),
            &[],
            stamp,
        ));
        assert!(!states.remove_attack_invisibility_current(
            &mut runtime,
            player,
            session,
            source,
            0,
            stamp,
        ));
        assert_eq!(states.source_secondary_memos.len(), memos);
        assert!(states.deaths.is_empty());
    }

    #[test]
    fn composite_failed_native_mint_keeps_hp_and_slot_then_native_lethal_clears_it() {
        let (mut r, _initial_states, a, g, c, fence, stamp) = ready(0x7c);
        // Keep the actual native source/composite owner and stamp; make its
        // independently initialized player a monk to qualify lethal reset here.
        let mut s = ChannelSpellStates::default();
        s.initialize(
            &r,
            a,
            g,
            crate::spell::cast::CharacterCastFacts {
                vocation: crate::spell::Vocation::Monk,
                ..super::super::tests::FACTS
            },
            (3, 4_000_000),
            SemanticTimeMicros::from_micros(0),
        )
        .unwrap();
        assert_eq!(
            s.monk_save_values(&r, a, g, SemanticTimeMicros::from_micros(0)),
            Some((3, 4_000_000))
        );
        let root = GameplayDecisionRoot::from_bytes([11; 32]);
        let defs = definitions();
        let before = r.actor_conditions(a, Some(g)).unwrap().clone();
        let hp = s.get(&r, a, g).cloned();
        let mint = s.mint_death;
        s.mint_death = || None;
        assert_eq!(
            s.apply_composite_attack_damage(
                &mut r,
                a,
                g,
                185,
                "composite:0",
                c,
                &defs,
                &facts(&root),
                &[],
                &fence,
                stamp
            ),
            None
        );
        assert_eq!(r.actor_conditions(a, Some(g)).unwrap(), &before);
        assert_eq!(s.get(&r, a, g).cloned(), hp);
        assert!(s.source_secondary_memos.is_empty());
        s.mint_death = mint;
        let receipt = s
            .apply_composite_attack_damage(
                &mut r,
                a,
                g,
                185,
                "composite:0",
                c,
                &defs,
                &facts(&root),
                &[],
                &fence,
                stamp,
            )
            .unwrap();
        assert_eq!(receipt.health_after, 0);
        assert!(receipt.death.is_some());
        assert_eq!(s.deaths.len(), 1);
        let dead = s.get(&r, a, g).unwrap().vitals();
        assert_eq!((dead.health, dead.harmony, dead.serene), (0, 0, false));
        assert_eq!(
            s.monk_save_values(&r, a, g, SemanticTimeMicros::from_micros(0)),
            Some((0, 0))
        );
        assert!(
            r.actor_conditions(a, Some(g))
                .unwrap()
                .instances()
                .is_empty()
        );
        assert_eq!(
            s.apply_composite_attack_damage(
                &mut r,
                a,
                g,
                185,
                "composite:0",
                c,
                &defs,
                &facts(&root),
                &[],
                &fence,
                stamp
            ),
            Some(receipt)
        );
        assert_eq!(s.deaths.len(), 1);
    }
    #[test]
    fn zero_resolved_mana_drain_keeps_native_receipt_after_resources_change()
    -> Result<(), &'static str> {
        for (tag, empty_mana) in [(0x7e, true), (0x7f, false)] {
            let (mut runtime, _, actor, session, _, _, _) = ready(tag);
            let now = SemanticTimeMicros::from_micros(0);
            let owner_now =
                crate::foundation::owner_timer::SemanticTimeMicros::from_micros(now.get());
            let mut states = ChannelSpellStates::default();
            states
                .initialize(
                    &runtime,
                    actor,
                    session,
                    crate::spell::cast::CharacterCastFacts {
                        level: 500,
                        ..super::super::tests::FACTS
                    },
                    (0, 0),
                    now,
                )
                .unwrap();
            let state = states.get_mut(&runtime, actor, session).unwrap();
            state
                .apply_owner_promotion_transition(true, true, Some(100_000))
                .unwrap();
            let mut effects =
                oteryn_gameplay_progression::wheel_effects::WheelRuntimeEffects::default();
            effects
                .sockets
                .gem_values_milli
                .insert(("Mana Drain Resistance".into(), "".into()), 1_010);
            state.install_wheel_effects(effects);
            if empty_mana {
                *state = state.after_creature_mana_drain(u32::MAX).unwrap().0;
                assert_eq!(state.vitals().mana, 0);
            } else {
                assert!(state.vitals().mana > 0);
            }
            let magnitude = if empty_mana { 10 } else { 1 };
            let before = states.get(&runtime, actor, session).unwrap().clone();
            assert_eq!(before.after_wheel_mana_drain(magnitude, now.get()), Some(0));

            let first = states
                .apply_attack_mana_drain(
                    &mut runtime,
                    actor,
                    session,
                    magnitude,
                    "mana-drain:zero",
                    owner_now,
                )
                .ok_or("an admitted zero result still owns a receipt")?;
            assert_eq!(first.applied, 0);
            assert_eq!(first.mana_before, before.vitals().mana);
            assert_eq!(first.mana_after, before.vitals().mana);
            assert_eq!(first.vitals_revision, before.revision());
            assert_eq!(states.get(&runtime, actor, session), Some(&before));
            assert_eq!(states.source_mana.len(), 1);

            // The exact occurrence remains zero even when a new drain would apply.
            let current = states.get_mut(&runtime, actor, session).unwrap();
            current.install_wheel_effects(Default::default());
            if empty_mana {
                *current = current.after_mana_gain(10).unwrap().0;
            }
            let changed = states.get(&runtime, actor, session).unwrap().clone();
            assert_eq!(
                states.apply_attack_mana_drain(
                    &mut runtime,
                    actor,
                    session,
                    magnitude,
                    "mana-drain:zero",
                    owner_now,
                ),
                Some(first)
            );
            assert!(
                states
                    .apply_attack_mana_drain(
                        &mut runtime,
                        actor,
                        session,
                        magnitude + 1,
                        "mana-drain:zero",
                        owner_now,
                    )
                    .is_none(),
                "an occurrence cannot change its requested magnitude"
            );
            assert_eq!(states.get(&runtime, actor, session), Some(&changed));
            assert_eq!(states.source_mana.len(), 1);

            let fresh = states
                .apply_attack_mana_drain(
                    &mut runtime,
                    actor,
                    session,
                    magnitude,
                    "mana-drain:fresh",
                    owner_now,
                )
                .ok_or("a new occurrence uses current mana and resistance")?;
            assert!(fresh.applied > 0);
            assert!(fresh.mana_after < fresh.mana_before);
        }
        Ok(())
    }

    #[test]
    fn typed_life_drain_receipt_replays_once_and_refuses_a_changed_hit_kind()
    -> Result<(), &'static str> {
        use crate::player_lethal::PlayerHitKind;
        let (mut runtime, mut states, actor, session, _, _, _) = ready(0x7d);
        let now = crate::foundation::owner_timer::SemanticTimeMicros::from_micros(0);
        let first = states
            .apply_typed_attack_damage(
                &mut runtime,
                actor,
                session,
                10,
                PlayerHitKind::LifeDrain,
                "life-drain:one",
                now,
            )
            .ok_or("actual owner damage")?;
        let after = states.get(&runtime, actor, session).cloned();
        assert_eq!(
            states.apply_typed_attack_damage(
                &mut runtime,
                actor,
                session,
                10,
                PlayerHitKind::LifeDrain,
                "life-drain:one",
                now
            ),
            Some(first)
        );
        assert!(
            states
                .apply_typed_attack_damage(
                    &mut runtime,
                    actor,
                    session,
                    10,
                    PlayerHitKind::Mitigated,
                    "life-drain:one",
                    now
                )
                .is_none()
        );
        assert_eq!(states.get(&runtime, actor, session).cloned(), after);
        Ok(())
    }

    #[test]
    fn typed_current_composite_replays_once_and_refuses_changed_hit_kind() {
        use crate::player_lethal::PlayerHitKind;
        let (mut runtime, mut states, player, session, source, _, _) = ready(0x7f);
        let stamp = runtime.issue_owner_work().unwrap();
        let root = GameplayDecisionRoot::from_bytes([13; 32]);
        let definitions = definitions();
        let before = states.get(&runtime, player, session).unwrap().clone();
        let receipt = states
            .apply_typed_composite_attack_damage_current(
                &mut runtime,
                player,
                session,
                3,
                PlayerHitKind::LifeDrain,
                "current:typed-composite",
                source,
                &definitions,
                &facts(&root),
                &[],
                stamp,
            )
            .unwrap();
        assert_eq!(receipt.health_after, before.vitals().health - 3);
        assert_eq!(
            states
                .get(&runtime, player, session)
                .unwrap()
                .owned_invisible_at(0),
            Ok(true)
        );
        let after = states.get(&runtime, player, session).cloned();
        assert_eq!(
            states.apply_typed_composite_attack_damage_current(
                &mut runtime,
                player,
                session,
                3,
                PlayerHitKind::LifeDrain,
                "current:typed-composite",
                source,
                &definitions,
                &facts(&root),
                &[],
                stamp,
            ),
            Some(receipt)
        );
        assert!(
            states
                .apply_typed_composite_attack_damage_current(
                    &mut runtime,
                    player,
                    session,
                    3,
                    PlayerHitKind::Mitigated,
                    "current:typed-composite",
                    source,
                    &definitions,
                    &facts(&root),
                    &[],
                    stamp,
                )
                .is_none()
        );
        assert_eq!(states.get(&runtime, player, session).cloned(), after);
        runtime.retire_owner_cycle();
        assert!(
            states
                .apply_typed_composite_attack_damage_current(
                    &mut runtime,
                    player,
                    session,
                    3,
                    PlayerHitKind::LifeDrain,
                    "current:typed-composite",
                    source,
                    &definitions,
                    &facts(&root),
                    &[],
                    stamp,
                )
                .is_none()
        );
    }

    #[test]
    fn secondary_only_has_no_hp_receipt_and_current_external_fence_blocks_reentry() {
        let (mut r, mut s, a, g, c, mut fence, stamp) = ready(0x7d);
        let root = GameplayDecisionRoot::from_bytes([12; 32]);
        let defs = definitions();
        let hp = s.get(&r, a, g).cloned();
        assert!(s.apply_attack_conditions(
            &mut r,
            a,
            g,
            "secondary:0",
            c,
            &defs,
            &facts(&root),
            &[],
            &fence,
            stamp
        ));
        assert_eq!(
            s.get(&r, a, g).map(|v| v.vitals()),
            hp.as_ref().map(|v| v.vitals())
        );
        assert!(s.source_damage.is_empty());
        assert_eq!(s.get(&r, a, g).unwrap().owned_invisible_at(0), Ok(true));
        assert!(s.apply_attack_conditions(
            &mut r,
            a,
            g,
            "secondary:0",
            c,
            &defs,
            &facts(&root),
            &[],
            &fence,
            stamp
        ));
        assert!(
            s.apply_attack_damage(
                &mut r,
                a,
                g,
                1,
                "secondary:0",
                crate::foundation::owner_timer::SemanticTimeMicros::from_micros(0)
            )
            .is_none()
        );
        let before = s.get(&r, a, g).cloned();
        fence
            .apply_external_grant(ScopeOwnershipGeneration::new(2).unwrap())
            .unwrap();
        assert!(!s.apply_attack_conditions(
            &mut r,
            a,
            g,
            "secondary:1",
            c,
            &defs,
            &facts(&root),
            &[],
            &fence,
            stamp
        ));
        assert!(
            s.apply_composite_attack_damage(
                &mut r,
                a,
                g,
                1,
                "empty:stale",
                c,
                &[],
                &facts(&root),
                &[],
                &fence,
                stamp
            )
            .is_none()
        );
        assert_eq!(s.get(&r, a, g).cloned(), before);
    }
}

// Test fixture: use the same owned PlayerSpellState CAS as actual player condition writes.
// Explicit known self-use provenance; no production admission or authority is added.
#[cfg(test)]
impl ChannelSpellStates {
    #[allow(
        clippy::too_many_arguments,
        reason = "test-only native CAS fixture preserves independent runtime/fence/stamp/session/definition/application facts"
    )]
    pub fn install_owned_player_self_use_test_condition(
        &mut self,
        runtime: &ChannelRuntimeV1,
        fence: &ScopeRuntimeFence,
        stamp: RuntimeWorkStamp,
        target: ExactActorRef,
        session: GameSessionId,
        definition: &oteryn_gameplay_foundation::foundation::condition::ConditionDefinition,
        facts: &oteryn_gameplay_foundation::foundation::condition::ApplicationFacts<'_>,
    ) -> bool {
        if !current_owner(runtime, fence, stamp)
            || !self.condition_player_current(runtime, target, session)
            || !facts.target_is_player
        {
            return false;
        }
        let Some(before) = self.get(runtime, target, session) else {
            return false;
        };
        let Some(revision) = before.revision().checked_add(1) else {
            return false;
        };
        let mut conditions = before.owned_conditions().clone();
        if conditions
            .apply(
                definition,
                Some(format!(
                    "player:{}",
                    super::hex(&target.placement_identity())
                )),
                oteryn_gameplay_foundation::foundation::condition::ConditionSourceKind::SelfUse,
                &[],
                facts,
            )
            .is_err()
        {
            return false;
        }
        let mut next = before.clone();
        if next
            .apply_batch_conditions(before.owned_conditions(), &conditions)
            .is_err()
        {
            return false;
        }
        next.source_set_batch_revision(revision);
        self.commit(runtime, target, session, next)
    }
}

#[path = "appearance_atomic.rs"]
mod appearance_atomic;

impl crate::creature_area_heal::AreaHealStates for ChannelSpellStates {
    fn commit_source_area_heal_and_paralysis_removal_current(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        content: [u8; 32],
        heal: &[(ExactActorRef, String, u64, u64)],
        cure: &[ExactActorRef],
        now: u64,
        stamp: RuntimeWorkStamp,
    ) -> Result<
        Vec<crate::foundation::OwnerDamageResult>,
        oteryn_gameplay_domain::domain::carrier_values::CarrierError,
    > {
        let current = runtime.owner_fence()?;
        if !current_owner(runtime, current, stamp) {
            return Err(oteryn_gameplay_domain::domain::carrier_values::CarrierError::WrongScope);
        }
        runtime.commit_source_creature_heal_and_cure(content, heal, cure, now)
    }
    fn commit_source_area_heal_and_paralysis_removal(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        content: [u8; 32],
        heal: &[(ExactActorRef, String, u64, u64)],
        cure: &[ExactActorRef],
        now: u64,
        fence: &ScopeRuntimeFence,
        stamp: RuntimeWorkStamp,
    ) -> Result<
        Vec<crate::foundation::OwnerDamageResult>,
        oteryn_gameplay_domain::domain::carrier_values::CarrierError,
    > {
        Self::commit_source_area_heal_and_paralysis_removal(
            self, runtime, content, heal, cure, now, fence, stamp,
        )
    }
}

impl ChannelSpellStates {
    /// Void Inversion resolves before mutation, sharing the existing source MP receipt.
    #[allow(
        clippy::too_many_arguments,
        reason = "source identity, target/session and source occurrence remain independent"
    )]
    pub(in crate::gameplay_transport) fn apply_charm_mana_drain(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        catalogue: &dyn oteryn_gameplay_progression::charm_effects::CharmCatalogueRead,
        root: &GameplayDecisionRoot,
        source: ExactActorRef,
        target: ExactActorRef,
        session: GameSessionId,
        magnitude: u32,
        occurrence: &str,
        now: crate::foundation::owner_timer::SemanticTimeMicros,
    ) -> Option<crate::player_lethal::PlayerManaDrainReceipt> {
        use oteryn_gameplay_progression::charm_effects::{CharmEffectOutcome, CharmHookEvent};
        if magnitude == 0
            || !self.condition_player_current(runtime, target, session)
            || self.has_pending_spell_commit(target, session)
            || runtime.assert_actor_spell_unreserved(target).is_err()
            || !self
                .get(runtime, target, session)?
                .owned_conditions()
                .accepts_time(now.get())
        {
            return None;
        }
        let text = Self::source_occurrence_text(occurrence)?;
        self.prune_source_memos(runtime);
        let old = self
            .source_mana
            .iter()
            .position(|memo| memo.actor == target && memo.session == session);
        if let Some(index) = old {
            let memo = &self.source_mana[index];
            if memo.occurrence == occurrence {
                return (memo.magnitude == magnitude).then_some(memo.receipt);
            }
        }
        let current = self.get(runtime, target, session)?;
        let snapshot = runtime.companion_snapshot(source).ok()?;
        let inverted = if snapshot.state.master.is_none() && !snapshot.state.policy.is_familiar {
            let digest = Sha256::new()
                .chain_update(b"oteryn.charm.source.v1")
                .chain_update(occurrence.as_bytes())
                .finalize();
            let mut identity = [0; 16];
            identity.copy_from_slice(&digest[..16]);
            super::super::attack::charm_combat::evaluate_event_category(
                self,
                runtime,
                catalogue,
                root,
                target,
                session,
                &snapshot.state.policy.definition_key,
                DecisionOccurrenceId::from_bytes(identity),
                CharmHookEvent::IncomingManaDrain {
                    mana_drained: u64::from(magnitude),
                },
                oteryn_gameplay_progression::charm_effects::CharmCategory::Minor,
                true,
            )
            .iter()
            .any(|outcome| {
                matches!(
                    super::super::attack::charm_combat::effect(outcome),
                    Some(CharmEffectOutcome::InvertManaDrain { .. })
                )
            })
        } else {
            false
        };
        let mana_before = current.vitals().mana;
        // Canary 47dfd51f src/game/game.cpp:9076-9095: invert before the drain-only
        // current-MP/resistance clamp. The gain is capped only by missing capacity.
        let (next, applied) = if inverted {
            current.after_mana_gain(u64::from(magnitude))?
        } else {
            let resolved = current.after_wheel_mana_drain(magnitude, now.get())?;
            if resolved == 0 {
                (current.clone(), 0)
            } else {
                current.after_creature_mana_drain(resolved)?
            }
        };
        let receipt = crate::player_lethal::PlayerManaDrainReceipt {
            applied,
            mana_before,
            mana_after: next.vitals().mana,
            vitals_revision: next.revision(),
        };
        if old.is_none() {
            self.source_mana.try_reserve(1).ok()?;
        }
        if applied > 0 && !self.commit(runtime, target, session, next) {
            return None;
        }
        let memo = NativeSourceMemo {
            actor: target,
            session,
            occurrence: text,
            magnitude,
            kind: None,
            source_primary: None,
            receipt,
        };
        if let Some(index) = old {
            self.source_mana[index] = memo;
        } else {
            self.source_mana.push(memo);
        }
        Some(receipt)
    }
}

// P01: the existing player condition owner applies the charm in one state successor.
impl ChannelSpellStates {
    #[allow(
        clippy::too_many_arguments,
        reason = "exact actor/session, selected effect and deterministic hit facts remain independent"
    )]
    pub(in crate::gameplay_transport) fn apply_player_charm_condition(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        target: ExactActorRef,
        session: GameSessionId,
        effect: oteryn_gameplay_progression::charm_effects::CharmEffectOutcome,
        root: &GameplayDecisionRoot,
        occurrence: DecisionOccurrenceId,
        now: u64,
    ) -> bool {
        use oteryn_gameplay_domain::domain::condition::{ConditionValues as Values, SpeedRange};
        use oteryn_gameplay_foundation::foundation::condition as native;
        if !self.condition_player_current(runtime, target, session)
            || self.has_pending_spell_commit(target, session)
            || runtime.assert_actor_spell_unreserved(target).is_err()
        {
            return false;
        }
        let Some(before) = self.get(runtime, target, session) else {
            return false;
        };
        let Ok(base_speed) = u16::try_from(before.owned_base_speed()) else {
            return false;
        };
        let facts = native::ApplicationFacts {
            now,
            base_speed,
            mana_shield_capacity: 0,
            target_reentry_protected: false,
            source_reentry_protected: false,
            target_is_player: true,
            decision_root: root,
            occurrence,
        };
        if !before.owned_conditions().accepts_time(now) {
            return false;
        }
        let mut conditions = before.owned_conditions().clone();
        conditions.expire_non_ticking(now);
        let mut canonical_cleanse = None;
        match effect {
            oteryn_gameplay_progression::charm_effects::CharmEffectOutcome::Haste { duration_ms } => {
                // Canary 47dfd51f iobestiary.cpp:143-147, condition.cpp:2537-2563.
                let Some(definition) = native::ConditionDefinition::new(
                    "oteryn:charm.adrenaline_burst", 1,
                    Values::Speed { paralysis: false,
                        range: SpeedRange { a_min: 2500, a_max: 2500, b_min: 40, b_max: 40 }, duration_ms },
                ) else { return false; };
                if conditions.apply(&definition, Some(format!("player:{}", super::hex(&target.placement_identity()))),
                    native::ConditionSourceKind::SelfUse, &[], &facts).is_err() { return false; }
            }
            oteryn_gameplay_progression::charm_effects::CharmEffectOutcome::CleanseOneNegativeCondition => {
                let Ok(canonical) = runtime.actor_conditions(target, Some(session)) else { return false; };
                let native_count = canonical.cleanse_candidate_count(now);
                let Some(count) = native_count.checked_add(conditions.cleanse_candidate_count(now)) else { return false; };
                // One draw across both existing stores, not one proc/removal per store.
                // Native instances precede player-state instances; each keeps sequence order.
                let index = match count {
                    0 => return false,
                    1 => 0,
                    count => {
                        let Ok(draw) = oteryn_simulation_determinism::deterministic_decision_u64(
                            root, occurrence, native::COND_CLEANSE_PICK, 0,
                        ) else { return false; };
                        let Ok(count) = u64::try_from(count) else { return false; };
                        let Ok(index) = usize::try_from(draw % count) else { return false; };
                        index
                    }
                };
                let native_index = (index < native_count).then_some(index);
                let Ok(receipt) = runtime.prepare_actor_condition(
                    target, Some(session),
                    ActorConditionTransition::CleanseSelected { facts, index: native_index },
                    SemanticTimeMicros::from_micros(now),
                ) else { return false; };
                if native_index.is_some() {
                    return runtime.commit_actor_condition(&receipt, SemanticTimeMicros::from_micros(now))
                        .unwrap_or(false);
                }
                let Ok(Some(plan)) = conditions.prepare_cleanse_at_index(&facts, index - native_count) else { return false; };
                if !conditions.commit_cleanse(plan) { return false; }
                canonical_cleanse = Some(receipt);
            }
            _ => return false,
        }
        let Some(revision) = before.revision().checked_add(1) else {
            return false;
        };
        let mut next = before.clone();
        if next
            .apply_batch_conditions(before.owned_conditions(), &conditions)
            .is_err()
        {
            return false;
        }
        next.source_set_batch_revision(revision);
        if let Some(receipt) = canonical_cleanse {
            // The existing owner validates before this immutable callback, then publishes
            // the condition receipt only if the player-state compare-commit succeeds.
            return runtime
                .commit_actor_condition_with_vitals(
                    &receipt,
                    SemanticTimeMicros::from_micros(now),
                    |runtime| self.commit(runtime, target, session, next).then_some(()),
                )
                .is_ok_and(|result| result.is_some());
        }
        self.commit(runtime, target, session, next)
    }
}

#[cfg(test)]
impl ChannelSpellStates {
    #[allow(clippy::too_many_arguments, clippy::expect_used)]
    pub(crate) fn with_source_charm_test<T>(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        source: ExactActorRef,
        target: ExactActorRef,
        session: GameSessionId,
        name: &str,
        run: impl FnOnce(&mut ChannelRuntimeV1, &mut dyn crate::player_lethal::PlayerLethalVitals) -> T,
    ) -> T {
        use crate::domain::charm::{BestiaryRaceKey, CharmKey, CharmStage};
        use crate::durability::charm_state::{CharacterCharmState, CombatCharmState};
        use oteryn_gameplay_progression::charm_effects::{
            CharmCatalogueRead, CharmDefinition, CharmPercent,
        };
        struct Certain(CharmDefinition);
        impl CharmCatalogueRead for Certain {
            fn charm(&self, key: &str) -> Option<&CharmDefinition> {
                (self.0.key() == key).then_some(&self.0)
            }
        }
        let catalogue = crate::content::charm_source::CanonicalCharmCatalogue::embedded()
            .expect("canonical charms");
        let key = CharmKey::new(format!("oteryn:charm.{name}")).expect("charm key");
        let definition = catalogue.charm(key.as_str()).expect("canonical effect");
        let certain = Certain(
            CharmDefinition::new(
                key.as_str(),
                definition.category(),
                definition.effect().stage_value(),
                [100, 5000, 10000]
                    .map(|value| CharmPercent::from_hundredths(value).expect("chance")),
                definition.effect(),
            )
            .expect("certain test trigger"),
        );
        let race = runtime
            .companion_snapshot(source)
            .expect("source")
            .state
            .policy
            .definition_key
            .clone();
        let character = *runtime
            .bound_attacker_lease(target, session)
            .expect("player lease")
            .character_id()
            .as_bytes();
        assert!(self.install_charm_state(
            runtime,
            target,
            session,
            CombatCharmState::new(
                crate::domain::CharacterId::from_bytes(character).expect("character"),
                CharacterCharmState {
                    unlocks: [(key.clone(), CharmStage::new(3).expect("stage"))].into(),
                    assignments: [(key, BestiaryRaceKey::new(race).expect("race"))].into()
                }
            )
        ));
        let mut attack = super::super::attack::ChannelAttackStates::default();
        let root = GameplayDecisionRoot::from_bytes(runtime.content_pin().server_artifact_digest());
        run(
            runtime,
            &mut super::super::attack::charm_combat::source_vitals::CharmSourceVitals {
                states: self,
                attack: &mut attack,
                catalogue: &certain,
                root,
            },
        )
    }
}
