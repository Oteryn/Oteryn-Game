//! Real companion entities in the Channel's existing fixed slots. Content policies are installed
//! by the active artifact loader; client names only resolve those already qualified records.
use super::*;
pub use oteryn_gameplay_content::content::creature_policy::*;
use oteryn_gameplay_foundation::foundation::condition::ConditionStore;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct SoulWarForms {
    megalomania: [&'static str; 3],
    lesser: &'static str,
    greater: &'static str,
    splinter_health: i64,
    burning_health: i64,
    burning_speed: i32,
}

// Invalid embedded data must never produce partial rules.
#[allow(clippy::expect_used)]
static SOUL_WAR_FORMS: std::sync::LazyLock<SoulWarForms> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../content/encounters/bosses/soul-war-transformations.json"
    ))
    .expect("invalid encounters/bosses/soul-war-transformations")
});

#[test]
fn soul_war_forms_loads() {
    assert!(
        SOUL_WAR_FORMS.lesser != SOUL_WAR_FORMS.greater
            && SOUL_WAR_FORMS.splinter_health > 0
            && SOUL_WAR_FORMS.burning_health > 0
    );
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CompanionMaster {
    pub actor: ExactActorRef,
    pub session: GameSessionId,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompanionState {
    pub policy: Arc<CompiledCreaturePolicy>,
    pub master: Option<CompanionMaster>,
    pub creation_speed_delta: i32,
    pub conditions: ConditionStore<ExactActorRef>,
    pub outfit_look_type: u32,
    pub object_look_type: Option<u32>,
    pub expires_at_unix: Option<i64>,
    pub lifecycle_epoch: u64,
    pub party_protection: bool,
    pub created_at_us: Option<u64>,
    pub familiar_defense: Option<FamiliarDefenseClock>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FamiliarDefenseClock {
    pub profile_digest: [u8; 32],
    pub next_due_us: u64,
    pub ordinal: u64,
}
impl CompanionState {
    pub fn current_speed(&self, now_micros: u64) -> Result<i32, CarrierError> {
        let total = i64::from(self.policy.base_speed)
            + i64::from(self.creation_speed_delta)
            + self.conditions.speed_delta_at(now_micros);
        i32::try_from(total)
            .ok()
            .filter(|speed| *speed >= 0)
            .ok_or(oteryn_gameplay_domain::domain::carrier_values::CarrierError::PlanConflict)
    }
}
/// The facts of one [`CompanionSnapshot`], borrowed from the actor slot: a pass over every
/// live creature reads them without copying each creature's policy.
pub(super) struct CompanionView<'a> {
    pub(super) state: &'a CompanionState,
    pub(super) health: i64,
    pub(super) maximum_health: i64,
    pub(super) forge: Option<oteryn_gameplay_domain::domain::forge_creature::ForgeCreature>,
    pub(super) position: &'a VersionedPosition,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompanionSnapshot {
    pub actor: ExactActorRef,
    pub state: CompanionState,
    pub health: i64,
    pub maximum_health: i64,
    pub forge: Option<oteryn_gameplay_domain::domain::forge_creature::ForgeCreature>,
    pub position: MovementLocalPosition,
    pub position_revision: u64,
}

/// A physical profile replacement prepared from the actual actor slot. It retains
/// the actor's incarnation and combat occurrence history; its definition identity changes.
/// The source encounter owns its callback replay and timer; this is not appearance.
#[derive(Debug)]
struct PreparedNativeHealthMetadata {
    health_callback: Option<Arc<oteryn_gameplay_content::content::native_soul_war_callbacks::QualifiedSoulWarHealthPolicy>>,
    mirror_births: Option<Arc<super::soul_war_health::MirrorBirthCatalogue>>,
    death_events: Option<Arc<oteryn_gameplay_content::content::native_creature_death_events::QualifiedNativeDeathEvents>>,
}
#[derive(Debug)]
pub struct PreparedCreatureProfileTransformation {
    expected: CompanionSnapshot,
    content: (WorldId, u64, [[u8; 32]; 4], LocalPosition),
    resulting: CompanionSnapshot,
    replacement: Box<CompanionState>,
    target_identity: Arc<[u8]>,
    health_metadata: PreparedNativeHealthMetadata,
    registered_source: bool,
    splinter_due_us: Option<u64>,
    restored_splinter_death: Option<Arc<super::native_xml_spawns::RestoredSplinterDeath>>,
}
impl ChannelRuntimeV1 {
    fn creature_transform_content_binding(&self) -> (WorldId, u64, [[u8; 32]; 4], LocalPosition) {
        let p = self.content_pin();
        (
            p.world_id(),
            p.activation_sequence(),
            [
                p.server_artifact_digest(),
                p.client_artifact_digest(),
                p.frame_binding_digest(),
                p.map_revision_digest(),
            ],
            p.entry_start(),
        )
    }
    fn prepare_native_health_metadata(
        &self,
        policy: &CompiledCreaturePolicy,
    ) -> Result<PreparedNativeHealthMetadata, CarrierError> {
        let health_callback = self
            .companion_policies
            .as_ref()
            .and_then(|table| {
                table.soul_war_health_policy(&policy.definition_key, &policy.definition_revision)
            })
            .map(|policy| Arc::new(policy.clone()));
        if oteryn_gameplay_content::content::native_soul_war_callbacks::requires_health_policy(
            &policy.definition_key,
        ) && health_callback.is_none()
        {
            return Err(CarrierError::InvalidSpawnDefinition);
        }
        let death_events = if self.classic_creature_deaths {
            None
        } else {
            self.companion_policies.as_ref().and_then(|table| {
                table.native_death_events(&policy.definition_key, &policy.definition_revision)
            })
        };
        if !self.classic_creature_deaths
            && oteryn_gameplay_content::content::native_creature_death_events::requires_native_death_events(
            &policy.definition_key,
        ) && death_events.is_none() {
            return Err(CarrierError::InvalidSpawnDefinition);
        }
        let mirror_births = health_callback
            .as_deref()
            .filter(|callback| callback.kind() == oteryn_gameplay_content::content::native_soul_war_callbacks::SoulWarHealthCallbackKind::MirrorImage)
            .map(|_| {
                let table = self.companion_policies.as_deref().ok_or(CarrierError::InvalidCreatureTarget)?;
                super::soul_war_health::MirrorBirthCatalogue::from_installed(table, self.content.server_artifact_digest()).map(Arc::new)
            })
            .transpose()?;
        Ok(PreparedNativeHealthMetadata {
            health_callback,
            mirror_births,
            death_events,
        })
    }
    pub fn prepare_creature_profile_transformation(
        &self,
        expected: &CompanionSnapshot,
        new_definition_key: &str,
    ) -> Result<PreparedCreatureProfileTransformation, CarrierError> {
        self.prepare_creature_profile_transformation_inner(
            expected,
            new_definition_key,
            false,
            None,
        )
    }
    pub(super) fn prepare_full_health_profile_transformation(
        &self,
        expected: &CompanionSnapshot,
        new_definition_key: &str,
        maximum_health: i64,
    ) -> Result<PreparedCreatureProfileTransformation, CarrierError> {
        self.prepare_creature_profile_transformation_inner(
            expected,
            new_definition_key,
            false,
            Some(maximum_health),
        )
    }
    fn prepare_creature_profile_transformation_inner(
        &self,
        expected: &CompanionSnapshot,
        new_definition_key: &str,
        registered_source: bool,
        restored_maximum_health: Option<i64>,
    ) -> Result<PreparedCreatureProfileTransformation, CarrierError> {
        self.assert_actor_spell_unreserved(expected.actor)?;
        self.validate_companion_snapshot(expected)?;
        let old_policy = self.companion_policy(&expected.state.policy.definition_key)?;
        let policy = self.companion_policy(new_definition_key)?;
        if old_policy.as_ref() != expected.state.policy.as_ref()
            || (!registered_source
                && !self.matches_live_creature_identity(
                    expected.actor,
                    old_policy.definition_key.as_bytes(),
                ))
            || policy.definition_key != new_definition_key
            || expected.state.policy.is_familiar
            || policy.is_familiar
            || expected.health < 0
            || (!registered_source && expected.health == 0)
            || restored_maximum_health.is_some_and(|health| health <= 0)
            || (restored_maximum_health.is_none() && expected.health > policy.maximum_health)
        {
            return Err(oteryn_gameplay_domain::domain::carrier_values::CarrierError::PlanConflict);
        }
        let health_metadata = self.prepare_native_health_metadata(&policy)?;
        let target_identity = Arc::from(copy_bounded_binding(policy.definition_key.as_bytes())?);
        let mut resulting = expected.clone();
        resulting.maximum_health = restored_maximum_health.unwrap_or(policy.maximum_health);
        resulting.health = restored_maximum_health.unwrap_or(expected.health);
        resulting.state.outfit_look_type = policy.outfit_look_type;
        resulting.state.object_look_type = policy.object_look_type;
        resulting.state.lifecycle_epoch = expected.state.lifecycle_epoch.checked_add(1).ok_or(
            oteryn_gameplay_domain::domain::carrier_values::CarrierError::CapacityArithmeticOverflow,
        )?;
        resulting.state.policy = policy;
        Ok(PreparedCreatureProfileTransformation {
            expected: expected.clone(),
            content: self.creature_transform_content_binding(),
            replacement: Box::new(resulting.state.clone()),
            resulting,
            target_identity,
            health_metadata,
            registered_source,
            splinter_due_us: None,
            restored_splinter_death: None,
        })
    }
    /// Soul War's queued source phase may still find a registered HP-zero
    /// Megalomania before its separate queued onDeath removes it.
    pub fn prepare_soul_war_megalomania_profile_change(
        &self,
        expected: &CompanionSnapshot,
        new_definition_key: &str,
    ) -> Result<PreparedCreatureProfileTransformation, CarrierError> {
        let megalomania = |key: &str| SOUL_WAR_FORMS.megalomania.contains(&key);
        if !matches!(
            self.binding.runtime_scope,
            RuntimeScopeRefV1::Instance { .. }
        ) || !megalomania(&expected.state.policy.definition_key)
            || !megalomania(new_definition_key)
            || expected.state.master.is_some()
            || !self.source_creature_is_registered(expected.actor)?
        {
            return Err(CarrierError::PlanConflict);
        }
        let old_metadata = self.prepare_native_health_metadata(&expected.state.policy)?;
        if !old_metadata
            .health_callback
            .as_ref()
            .is_some_and(|p| p.is_empowered_boss())
        {
            return Err(CarrierError::PlanConflict);
        }
        if expected.health == 0 {
            self.carrier
                .committed_lethal_receipt_inner(&self.continuity, expected.actor.0)?;
        }
        let mut prepared = self.prepare_creature_profile_transformation_inner(
            expected,
            new_definition_key,
            true,
            None,
        )?;
        // Monster:setType(..., false) preserves both current and maximum HP.
        prepared.resulting.maximum_health = expected.maximum_health;
        Ok(prepared)
    }

    /// Hatred's four source forms use setType's restoreHealth=true explicitly.
    /// The caller separately proves the exact source-family whitelist/current Instance.
    pub(super) fn prepare_restoring_soul_war_burning_transformation(
        &self,
        expected: &CompanionSnapshot,
        new_definition_key: &str,
    ) -> Result<PreparedCreatureProfileTransformation, CarrierError> {
        let mut prepared =
            self.prepare_creature_profile_transformation(expected, new_definition_key)?;
        if prepared.resulting.maximum_health != SOUL_WAR_FORMS.burning_health
            || prepared.resulting.state.policy.base_speed != SOUL_WAR_FORMS.burning_speed
        {
            return Err(CarrierError::CreatureTargetMismatch);
        }
        prepared.resulting.health = prepared.resulting.maximum_health;
        prepared.resulting.state.creation_speed_delta = 0;
        prepared.replacement.creation_speed_delta = 0;
        Ok(prepared)
    }
    /// Crystal Lesser onSpawn schedules this one exact ID after 120s. Its
    /// setType(true) restores 4000 HP but never calls Greater's onSpawn.
    pub fn prepare_soul_war_splinter_profile_change(
        &self,
        expected: &CompanionSnapshot,
        due_us: u64,
    ) -> Result<PreparedCreatureProfileTransformation, CarrierError> {
        if expected.state.policy.definition_key != SOUL_WAR_FORMS.lesser
            || expected.state.master.is_some()
            || expected.maximum_health != SOUL_WAR_FORMS.splinter_health
            || self.soul_war_splinter_due_us(expected.actor)? != Some(due_us)
        {
            return Err(CarrierError::PlanConflict);
        }
        let restored = self.prepare_restored_splinter_death(expected, due_us)?;
        let mut prepared = self.prepare_creature_profile_transformation_inner(
            expected,
            SOUL_WAR_FORMS.greater,
            true,
            None,
        )?;
        if prepared.resulting.maximum_health != SOUL_WAR_FORMS.splinter_health {
            return Err(CarrierError::CreatureTargetMismatch);
        }
        prepared.resulting.health = SOUL_WAR_FORMS.splinter_health;
        prepared.resulting.state.creation_speed_delta = 0;
        prepared.replacement.creation_speed_delta = 0;
        prepared.splinter_due_us = Some(due_us);
        prepared.restored_splinter_death = restored;
        Ok(prepared)
    }
    pub fn commit_creature_profile_transformation(
        &mut self,
        prepared: PreparedCreatureProfileTransformation,
    ) -> Result<CompanionSnapshot, CarrierError> {
        self.assert_actor_spell_unreserved(prepared.expected.actor)?;
        if self.creature_transform_content_binding() != prepared.content {
            return Err(
                oteryn_gameplay_domain::domain::carrier_values::CarrierError::ContentPinWorldMismatch,
            );
        }
        self.validate_companion_snapshot(&prepared.expected)?;
        if prepared.registered_source
            && !self.source_creature_is_registered(prepared.expected.actor)?
        {
            return Err(CarrierError::PlanConflict);
        }
        if let Some(due_us) = prepared.splinter_due_us
            && self.prepare_restored_splinter_death(&prepared.expected, due_us)?
                != prepared.restored_splinter_death
        {
            return Err(CarrierError::PlanConflict);
        }
        let policy = self.companion_policy(&prepared.resulting.state.policy.definition_key)?;
        if policy.as_ref() != prepared.resulting.state.policy.as_ref() {
            return Err(oteryn_gameplay_domain::domain::carrier_values::CarrierError::PlanConflict);
        }
        let index = self
            .carrier
            .validate_ref(&self.continuity, prepared.expected.actor.0)?;
        // All fallible checks and replacement allocation precede the one physical write.
        let replacement = prepared.replacement;
        let Slot::CreatureOccupied {
            companion,
            health,
            spell_combat,
            target_identity,
            ..
        } = &mut self.carrier.slots[index]
        else {
            return Err(oteryn_gameplay_domain::domain::carrier_values::CarrierError::NotCreature);
        };
        *target_identity = prepared.target_identity;
        *companion = Some(replacement);
        *health = prepared.resulting.health;
        spell_combat.maximum_health = prepared.resulting.maximum_health;
        spell_combat.soul_war_health = prepared.health_metadata.health_callback;
        spell_combat.mirror_births = prepared.health_metadata.mirror_births;
        spell_combat.native_death_events = prepared.health_metadata.death_events;
        if let Some(original) = prepared.restored_splinter_death {
            spell_combat.restored_splinter_death = Some(original);
        }
        Ok(prepared.resulting)
    }
}

/// Immutable intent prepared from the actual current Creature slot. The existing
/// combat batch reserves, revalidates and installs this master change together
/// with the caster payment; it is never a separate companion state owner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedCompanionAssignment {
    owner: ExactActorRef,
    session: GameSessionId,
    expected: CompanionSnapshot,
}
impl PreparedCompanionAssignment {
    pub fn actor(&self) -> ExactActorRef {
        self.expected.actor
    }
    pub fn position(&self) -> MovementLocalPosition {
        self.expected.position
    }
    pub fn policy(&self) -> &CompiledCreaturePolicy {
        &self.expected.state.policy
    }
    pub fn prior_master(&self) -> Option<CompanionMaster> {
        self.expected.state.master
    }
    pub fn snapshot(&self) -> &CompanionSnapshot {
        &self.expected
    }
    pub fn owner(&self) -> ExactActorRef {
        self.owner
    }
    pub fn session(&self) -> GameSessionId {
        self.session
    }
}
impl ChannelRuntimeV1 {
    pub fn prepare_companion_assignment(
        &self,
        owner: ExactActorRef,
        session: GameSessionId,
        expected: &CompanionSnapshot,
    ) -> Result<PreparedCompanionAssignment, CarrierError> {
        self.assert_actor_spell_unreserved(expected.actor)?;
        self.carrier
            .player_slot_index(&self.continuity, owner.0, session)?;
        self.validate_companion_snapshot(expected)?;
        if expected.health <= 0
            || expected.forge.is_some()
            || self
                .companion_policy(&expected.state.policy.definition_key)?
                .as_ref()
                != expected.state.policy.as_ref()
        {
            return Err(oteryn_gameplay_domain::domain::carrier_values::CarrierError::PlanConflict);
        }
        Ok(PreparedCompanionAssignment {
            owner,
            session,
            expected: expected.clone(),
        })
    }
    pub fn validate_companion_assignment(
        &self,
        prepared: &PreparedCompanionAssignment,
    ) -> Result<(), CarrierError> {
        self.carrier
            .player_slot_index(&self.continuity, prepared.owner.0, prepared.session)?;
        self.validate_companion_snapshot(&prepared.expected)?;
        if prepared.expected.health <= 0
            || prepared.expected.forge.is_some()
            || self
                .companion_policy(&prepared.expected.state.policy.definition_key)?
                .as_ref()
                != prepared.expected.state.policy.as_ref()
        {
            return Err(oteryn_gameplay_domain::domain::carrier_values::CarrierError::PlanConflict);
        }
        Ok(())
    }
}

/// A prediction of the next actual fixed-slot incarnation. Private construction binds the
/// free-list head and its generation; holding the Channel owner lock makes installation
/// deterministic across a durable transaction. This is intent, never external authority.
#[derive(Debug, Clone)]
pub struct PreparedCompanionSpawn {
    actor: ExactActorRef,
    owner: ExactActorRef,
    session: GameSessionId,
    position: MovementLocalPosition,
    state: CompanionState,
    planned: Option<Box<Slot>>,
}
impl PreparedCompanionSpawn {
    /// Bind the real creator's frozen semantic owner time before physical reservation.
    /// Unknown source time is retained as None, never inferred from expiry/observation.
    pub fn bind_semantic_creation(&mut self, at_us: u64) -> Result<(), CarrierError> {
        if self.state.created_at_us.is_some_and(|v| v != at_us) {
            return Err(oteryn_gameplay_domain::domain::carrier_values::CarrierError::PlanConflict);
        }
        let Some(planned) = self.planned.as_mut() else {
            return Err(oteryn_gameplay_domain::domain::carrier_values::CarrierError::PlanConflict);
        };
        let Slot::CreatureOccupied {
            companion: Some(state),
            ..
        } = planned.as_mut()
        else {
            return Err(oteryn_gameplay_domain::domain::carrier_values::CarrierError::PlanConflict);
        };
        self.state.created_at_us = Some(at_us);
        state.created_at_us = Some(at_us);
        Ok(())
    }
    pub fn actor(&self) -> ExactActorRef {
        self.actor
    }
    pub fn position(&self) -> MovementLocalPosition {
        self.position
    }
    pub fn policy(&self) -> &CompiledCreaturePolicy {
        &self.state.policy
    }
}

#[path = "runtime_actor_companion/native_birth.rs"]
pub(super) mod native_birth;

impl ChannelRuntimeV1 {
    #[allow(clippy::too_many_arguments)]
    pub fn prepare_companion_spawn(
        &self,
        owner: ExactActorRef,
        session: GameSessionId,
        definition: &str,
        position: MovementLocalPosition,
        look: Option<u32>,
        expiry: Option<i64>,
        epoch: u64,
        creation_speed_delta: i32,
        party_protection: bool,
    ) -> Result<PreparedCompanionSpawn, CarrierError> {
        self.carrier
            .player_slot_index(&self.continuity, owner.0, session)?;
        let policy = self.companion_policy(definition)?;
        if !self.companion_creation_available(position)?
            || expiry.is_some_and(|v| v < 0)
            || (policy.object_look_type.is_some() && look.is_some())
            || (policy.is_familiar && epoch == 0)
            || i64::from(policy.base_speed) + i64::from(creation_speed_delta) < 0
        {
            return Err(oteryn_gameplay_domain::domain::carrier_values::CarrierError::PlanConflict);
        }
        let head = self.carrier.free_head.ok_or(
            oteryn_gameplay_domain::domain::carrier_values::CarrierError::CapacityExceeded,
        )?;
        let index = usize::try_from(head).map_err(|_| {
            oteryn_gameplay_domain::domain::carrier_values::CarrierError::CapacityArithmeticOverflow
        })?;
        let Slot::VacantReusable { generation, .. } = self.carrier.slots[index] else {
            return Err(oteryn_gameplay_domain::domain::carrier_values::CarrierError::PlanConflict);
        };
        let generation = generation.checked_add(1).ok_or(
            oteryn_gameplay_domain::domain::carrier_values::CarrierError::ActorGenerationExhausted,
        )?;
        let local = head.checked_add(1).ok_or(
            oteryn_gameplay_domain::domain::carrier_values::CarrierError::CapacityArithmeticOverflow,
        )?;
        let actor = ExactActorRef(
            oteryn_gameplay_foundation::foundation::ActorRef::from_scoped_owner_parts(
                self.binding.runtime_scope,
                self.binding.scope_generation,
                ActorLocalId(local),
                ActorLocalGeneration(generation),
            ),
        );
        let state = CompanionState {
            outfit_look_type: look.unwrap_or(policy.outfit_look_type),
            object_look_type: policy.object_look_type,
            policy: policy.clone(),
            master: Some(CompanionMaster {
                actor: owner,
                session,
            }),
            creation_speed_delta,
            conditions: ConditionStore::default(),
            expires_at_unix: expiry,
            lifecycle_epoch: epoch,
            party_protection,
            created_at_us: None,
            familiar_defense: None,
        };
        if policy.definition_key.len() > MAX_OWNER_COMMIT_BINDING_BYTES
            || !policy
                .definition_key
                .bytes()
                .all(|v| v.is_ascii_alphanumeric() || matches!(v, b':' | b'.' | b'_' | b'-' | b'/'))
        {
            return Err(
                oteryn_gameplay_domain::domain::carrier_values::CarrierError::InvalidCreatureTarget,
            );
        }
        let target_identity = Arc::from(copy_bounded_binding(policy.definition_key.as_bytes())?);
        let planned = Box::new(Slot::CreatureOccupied {
            generation,
            actor: ActorState(0),
            position: Some(VersionedPosition {
                actor_local_id: actor.0.actor_local_id,
                actor_local_generation: actor.0.actor_local_generation,
                context: self.pinned_position_context(),
                position: LocalPosition {
                    x: position.x,
                    y: position.y,
                    floor: position.floor,
                },
                revision: 1,
                last_translation_revision: 0,
                facing: None,
            }),
            target_identity,
            health: policy.maximum_health,
            committed: Box::default(),
            damage_contributors: Box::default(),
            companion: Some(Box::new(state.clone())),
            spell_combat: Box::new(runtime_actor_spell::ActorCombatState::creature(
                policy.maximum_health,
            )),
        });
        Ok(PreparedCompanionSpawn {
            actor,
            owner,
            session,
            position,
            state,
            planned: Some(planned),
        })
    }
    pub fn validate_companion_spawn(
        &self,
        prepared: &PreparedCompanionSpawn,
    ) -> Result<(), CarrierError> {
        self.carrier
            .player_slot_index(&self.continuity, prepared.owner.0, prepared.session)?;
        let index = self
            .carrier
            .validate_ref(&self.continuity, prepared.actor.0)?;
        let policy = self.companion_policy(&prepared.state.policy.definition_key)?;
        if policy.as_ref() != prepared.state.policy.as_ref() {
            return Err(oteryn_gameplay_domain::domain::carrier_values::CarrierError::PlanConflict);
        }
        match &self.carrier.slots[index] {
            Slot::VacantReusable { generation, .. }
                if generation.checked_add(1) == Some(prepared.actor.0.actor_local_generation.0)
                    && self.carrier.free_head.and_then(|v| usize::try_from(v).ok())
                        == Some(index) =>
            {
                let planned = prepared.planned.as_deref().ok_or(
                    oteryn_gameplay_domain::domain::carrier_values::CarrierError::PlanConflict,
                )?;
                self.validate_planned_companion_payload(prepared, planned)?;
            }
            Slot::CreatureReserved {
                generation,
                owner,
                session,
                planned,
            } if *generation == prepared.actor.0.actor_local_generation.0
                && *owner == prepared.owner
                && *session == prepared.session =>
            {
                self.validate_planned_companion_payload(prepared, planned)?;
            }
            _ => {
                return Err(
                    oteryn_gameplay_domain::domain::carrier_values::CarrierError::PlanConflict,
                );
            }
        }
        if !self.companion_position_clear_except(prepared.position, Some(prepared.actor)) {
            return Err(
                oteryn_gameplay_domain::domain::carrier_values::CarrierError::PositionSnapshotMismatch,
            );
        }
        Ok(())
    }
    fn validate_planned_companion_payload(
        &self,
        prepared: &PreparedCompanionSpawn,
        planned: &Slot,
    ) -> Result<(), CarrierError> {
        let Slot::CreatureOccupied {
            generation,
            position: Some(position),
            health,
            spell_combat,
            companion: Some(state),
            target_identity,
            ..
        } = planned
        else {
            return Err(oteryn_gameplay_domain::domain::carrier_values::CarrierError::PlanConflict);
        };
        if *generation != prepared.actor.0.actor_local_generation.0
            || position.actor_local_id != prepared.actor.0.actor_local_id
            || position.actor_local_generation != prepared.actor.0.actor_local_generation
            || position.context != self.pinned_position_context()
            || position.position.x != prepared.position.x
            || position.position.y != prepared.position.y
            || position.position.floor != prepared.position.floor
            || position.revision != 1
            || position.facing.is_some()
            || *health != prepared.state.policy.maximum_health
            || spell_combat.maximum_health != prepared.state.policy.maximum_health
            || state.as_ref() != &prepared.state
            || target_identity.as_ref() != prepared.state.policy.definition_key.as_bytes()
        {
            return Err(oteryn_gameplay_domain::domain::carrier_values::CarrierError::PlanConflict);
        }
        Ok(())
    }
    fn companion_position_clear_except(
        &self,
        position: MovementLocalPosition,
        except: Option<ExactActorRef>,
    ) -> bool {
        !self
            .position_occupied_excluding_in_context(
                except,
                position,
                self.pinned_position_context(),
                false,
            )
            .unwrap_or(true)
    }

    /// Claims the existing free-head slot before SQL. The generation is consumed even if
    /// a definite rollback later releases capacity. A lost COMMIT response retains this slot.
    pub fn reserve_companion_spawn(
        &mut self,
        prepared: &mut PreparedCompanionSpawn,
    ) -> Result<(), CarrierError> {
        self.validate_companion_spawn(prepared)?;
        self.reserve_planned_creature_slot(
            prepared.actor,
            prepared.owner,
            prepared.session,
            &mut prepared.planned,
        )
    }

    /// Only a definite durable rollback may call this on the same sealed preparation.
    /// No Drop implementation speculates that an ambiguous COMMIT rolled back.
    pub fn rollback_companion_spawn(
        &mut self,
        prepared: &PreparedCompanionSpawn,
    ) -> Result<(), CarrierError> {
        self.validate_companion_spawn(prepared)?;
        self.release_planned_creature_slot(prepared.actor, prepared.owner, prepared.session)
    }

    fn reserve_planned_creature_slot(
        &mut self,
        actor: ExactActorRef,
        owner: ExactActorRef,
        session: GameSessionId,
        planned: &mut Option<Box<Slot>>,
    ) -> Result<(), CarrierError> {
        self.carrier
            .reserve_planned_creature_slot(&self.continuity, actor, owner, session, planned)
    }
    fn release_planned_creature_slot(
        &mut self,
        actor: ExactActorRef,
        owner: ExactActorRef,
        session: GameSessionId,
    ) -> Result<(), CarrierError> {
        self.carrier
            .release_planned_creature_slot(&self.continuity, actor, owner, session)
    }

    pub fn install_companion_spawn(
        &mut self,
        mut prepared: PreparedCompanionSpawn,
    ) -> Result<ExactActorRef, CarrierError> {
        let order = self.carrier.next_tile_entry_order()?;
        self.reserve_companion_spawn(&mut prepared)?;
        let index = self
            .carrier
            .validate_ref(&self.continuity, prepared.actor.0)?;
        let reserved = std::mem::replace(
            &mut self.carrier.slots[index],
            Slot::Exhausted {
                generation: prepared.actor.0.actor_local_generation.0,
            },
        );
        let Slot::CreatureReserved { planned, .. } = reserved else {
            unreachable!("validated exact companion reservation must remain reserved");
        };
        self.carrier.slots[index] = *planned;
        self.carrier.install_tile_entry_order(index, order);
        Ok(prepared.actor)
    }
    /// Immutable attached HEALTHCHANGE data; callers still need their ordinary
    /// current combat/HP authority and exact target snapshot.
    pub fn native_health_event(
        &self,
        actor: ExactActorRef,
    ) -> Result<
        Option<
            &oteryn_gameplay_content::content::native_monster_callbacks::QualifiedNativeHealthEvent,
        >,
        CarrierError,
    > {
        self.owner_fence()?;
        let index = self.carrier.validate_ref(&self.continuity, actor.0)?;
        let Slot::CreatureOccupied {
            companion: Some(companion),
            ..
        } = &self.carrier.slots[index]
        else {
            return Err(CarrierError::NotCreature);
        };
        let table = self
            .companion_policies
            .as_ref()
            .ok_or(CarrierError::InvalidCreatureTarget)?;
        if table.source_digest() != self.content_pin().server_artifact_digest() {
            return Err(CarrierError::ContentPinWorldMismatch);
        }
        let policy = table.native_health_event(
            &companion.policy.definition_key,
            &companion.policy.definition_revision,
        );
        if policy.is_none()
            && oteryn_gameplay_content::content::native_monster_callbacks::requires_native_health_event(
                &companion.policy.definition_key,
            )
        {
            return Err(CarrierError::InvalidCreatureTarget);
        }
        Ok(policy)
    }
    /// Mark a runtime that belongs to no qualified source room. Its creatures
    /// keep main's classic death path: copied death events are dropped and no
    /// native source death task or held reward settlement is queued. Refused
    /// once such a task is already queued.
    pub fn use_classic_creature_deaths(&mut self) -> Result<(), CarrierError> {
        self.carrier.validate_current_continuity(&self.continuity)?;
        if !self.carrier.native_deaths.is_empty() {
            return Err(CarrierError::PlanConflict);
        }
        for index in 0..self.carrier.occupied.len() {
            let slot = self.carrier.occupied[index] as usize;
            if let Slot::CreatureOccupied { spell_combat, .. } = &mut self.carrier.slots[slot] {
                spell_combat.native_death_events = None;
            }
        }
        self.classic_creature_deaths = true;
        Ok(())
    }
    /// Whether this runtime belongs to no qualified source room.
    pub const fn uses_classic_creature_deaths(&self) -> bool {
        self.classic_creature_deaths
    }
    pub fn install_companion_policies(
        &mut self,
        table: CompiledCreaturePolicies,
    ) -> Result<(), CarrierError> {
        self.carrier.validate_current_continuity(&self.continuity)?;
        if table.source_digest() != self.content.server_artifact_digest() {
            return Err(
                oteryn_gameplay_domain::domain::carrier_values::CarrierError::ContentPinWorldMismatch,
            );
        }
        if let Some(existing) = &self.companion_policies {
            return if existing.as_ref() == &table {
                Ok(())
            } else {
                Err(oteryn_gameplay_domain::domain::carrier_values::CarrierError::PlanConflict)
            };
        }
        self.companion_policies = Some(Arc::new(table));
        Ok(())
    }
    fn current_companion_policies(&self) -> Result<&CompiledCreaturePolicies, CarrierError> {
        self.carrier.validate_current_continuity(&self.continuity)?;
        let table = self.companion_policies.as_ref().ok_or(
            oteryn_gameplay_domain::domain::carrier_values::CarrierError::InvalidCreatureTarget,
        )?;
        if table.source_digest() != self.content.server_artifact_digest() {
            return Err(
                oteryn_gameplay_domain::domain::carrier_values::CarrierError::ContentPinWorldMismatch,
            );
        }
        Ok(table)
    }
    pub fn companion_policy(
        &self,
        name_or_key: &str,
    ) -> Result<Arc<CompiledCreaturePolicy>, CarrierError> {
        let table = self.current_companion_policies()?;
        // Qualified exact identity always wins over the donor registration name.
        if let Some(exact) = table.by_definition_key(name_or_key) {
            return Ok(Arc::clone(exact));
        }
        table.by_registration_name(name_or_key).cloned().ok_or(
            oteryn_gameplay_domain::domain::carrier_values::CarrierError::InvalidCreatureTarget,
        )
    }

    /// Named summons prefer the active `oteryn:` registration among duplicate aliases, then
    /// the source registration order.
    pub fn summon_companion_policy(
        &self,
        name_or_key: &str,
    ) -> Result<Arc<CompiledCreaturePolicy>, CarrierError> {
        match self.companion_policy(name_or_key) {
            Err(CarrierError::InvalidCreatureTarget) => {
                let table = self.current_companion_policies()?;
                // Legacy source profiles can share the display name of the active
                // production registration; the active `oteryn:` key wins over them.
                table
                    .matching_registration_name(name_or_key)
                    .find(|policy| policy.definition_key.starts_with("oteryn:creature."))
                    .or_else(|| table.matching_registration_name(name_or_key).next())
                    .cloned()
                    .ok_or(CarrierError::InvalidCreatureTarget)
            }
            result => result,
        }
    }
    /// Active spawn realization binds its wild creature to its actual decoded policy. Convince
    /// subsequently reads this binding, never guesses the definition from a spawn instance id.
    pub fn install_creature_policy(
        &mut self,
        actor: ExactActorRef,
        definition_key: &str,
    ) -> Result<(), CarrierError> {
        self.assert_actor_spell_unreserved(actor)?;
        let policy = self.companion_policy(definition_key)?;
        self.install_projected_creature_policy(actor, policy)
    }

    pub(super) fn install_projected_creature_policy(
        &mut self,
        actor: ExactActorRef,
        policy: Arc<CompiledCreaturePolicy>,
    ) -> Result<(), CarrierError> {
        let PreparedNativeHealthMetadata {
            health_callback,
            mirror_births,
            death_events,
        } = self.prepare_native_health_metadata(&policy)?;
        let index = self.carrier.validate_ref(&self.continuity, actor.0)?;
        let Slot::CreatureOccupied {
            health,
            spell_combat,
            companion,
            ..
        } = &mut self.carrier.slots[index]
        else {
            return Err(oteryn_gameplay_domain::domain::carrier_values::CarrierError::NotCreature);
        };
        // Native profile registration can follow physical encounter admission. Rebinding
        // the same policy preserves a variant's source-scaled HP and existing conditions.
        if (spell_combat.echo.is_some() || spell_combat.soulpit.is_some())
            && let Some(existing) = companion
        {
            return if existing.policy.as_ref() == policy.as_ref()
                && *health > 0
                && *health <= spell_combat.maximum_health
            {
                spell_combat.soul_war_health = health_callback;
                spell_combat.mirror_births = mirror_births;
                spell_combat.native_death_events = death_events;
                Ok(())
            } else {
                Err(CarrierError::InvalidCreatureHealth)
            };
        }
        let expected_maximum = match spell_combat.soulpit {
            Some(tag) => tag
                .stack
                .scaled_health(
                    u64::try_from(policy.maximum_health)
                        .map_err(|_| CarrierError::InvalidCreatureHealth)?,
                )
                .ok()
                .and_then(|maximum| i64::try_from(maximum).ok())
                .ok_or(CarrierError::DamageOverflow)?,
            None => policy.maximum_health,
        };
        if *health <= 0 || spell_combat.maximum_health != expected_maximum {
            return Err(
                oteryn_gameplay_domain::domain::carrier_values::CarrierError::InvalidCreatureHealth,
            );
        }
        let state = CompanionState {
            creation_speed_delta: 0,
            conditions: ConditionStore::default(),
            outfit_look_type: policy.outfit_look_type,
            object_look_type: policy.object_look_type,
            policy,
            master: None,
            expires_at_unix: None,
            lifecycle_epoch: 0,
            party_protection: false,
            created_at_us: None,
            familiar_defense: None,
        };
        if let Some(existing) = companion {
            return if existing.as_ref() == &state {
                spell_combat.soul_war_health = health_callback;
                spell_combat.mirror_births = mirror_births;
                spell_combat.native_death_events = death_events;
                Ok(())
            } else {
                Err(oteryn_gameplay_domain::domain::carrier_values::CarrierError::PlanConflict)
            };
        }
        *companion = Some(Box::new(state));
        spell_combat.soul_war_health = health_callback;
        spell_combat.mirror_births = mirror_births;
        spell_combat.native_death_events = death_events;
        Ok(())
    }
    pub fn companion_snapshot(
        &self,
        actor: ExactActorRef,
    ) -> Result<CompanionSnapshot, CarrierError> {
        let snapshot = self.companion_snapshot_including_dead(actor)?;
        if snapshot.health <= 0 {
            return Err(
                oteryn_gameplay_domain::domain::carrier_values::CarrierError::CreatureNotActionable,
            );
        }
        Ok(snapshot)
    }
    /// Compare the retained actual-slot snapshot without allocating a replacement snapshot.
    /// The immutable snapshot identifies expected data; current carrier continuity and exact
    /// incarnation are independently checked at this consuming boundary.
    pub fn validate_companion_snapshot(
        &self,
        expected: &CompanionSnapshot,
    ) -> Result<(), CarrierError> {
        self.carrier.validate_current_continuity(&self.continuity)?;
        let index = self
            .carrier
            .validate_ref(&self.continuity, expected.actor.0)?;
        let Slot::CreatureOccupied {
            generation,
            health,
            spell_combat,
            companion: Some(state),
            position: Some(position),
            ..
        } = &self.carrier.slots[index]
        else {
            return Err(
                oteryn_gameplay_domain::domain::carrier_values::CarrierError::InvalidCreatureTarget,
            );
        };
        if *generation != expected.actor.0.actor_local_generation.0
            || position.context != self.pinned_position_context()
            || position.actor_local_id != expected.actor.0.actor_local_id
            || position.actor_local_generation != expected.actor.0.actor_local_generation
            || position.position.x != expected.position.x
            || position.position.y != expected.position.y
            || position.position.floor != expected.position.floor
            || position.revision != expected.position_revision
            || *health != expected.health
            || spell_combat.maximum_health != expected.maximum_health
            || spell_combat.forge != expected.forge
            || state.as_ref() != &expected.state
        {
            return Err(oteryn_gameplay_domain::domain::carrier_values::CarrierError::PlanConflict);
        }
        Ok(())
    }
    /// Used only for a real lethal physical receipt hook: health remains the actual slot value.
    pub fn companion_snapshot_including_dead(
        &self,
        actor: ExactActorRef,
    ) -> Result<CompanionSnapshot, CarrierError> {
        let view = self.companion_view_including_dead(actor)?;
        Ok(CompanionSnapshot {
            actor,
            state: view.state.clone(),
            health: view.health,
            maximum_health: view.maximum_health,
            forge: view.forge,
            position: MovementLocalPosition {
                x: view.position.position.x,
                y: view.position.position.y,
                floor: view.position.position.floor,
            },
            position_revision: view.position.revision,
        })
    }
    /// [`Self::companion_snapshot`] without the copy.
    pub(super) fn companion_view(
        &self,
        actor: ExactActorRef,
    ) -> Result<CompanionView<'_>, CarrierError> {
        let view = self.companion_view_including_dead(actor)?;
        if view.health <= 0 {
            return Err(
                oteryn_gameplay_domain::domain::carrier_values::CarrierError::CreatureNotActionable,
            );
        }
        Ok(view)
    }
    pub(super) fn companion_view_including_dead(
        &self,
        actor: ExactActorRef,
    ) -> Result<CompanionView<'_>, CarrierError> {
        self.carrier.validate_current_continuity(&self.continuity)?;
        let index = usize::try_from(actor.0.actor_local_id.0.checked_sub(1).ok_or(
            oteryn_gameplay_domain::domain::carrier_values::CarrierError::InvalidActorIdentity,
        )?)
        .map_err(|_| {
            oteryn_gameplay_domain::domain::carrier_values::CarrierError::InvalidActorIdentity
        })?;
        let Slot::CreatureOccupied {
            generation,
            health,
            spell_combat,
            position: Some(position),
            companion: Some(state),
            ..
        } = self.carrier.slots.get(index).ok_or(
            oteryn_gameplay_domain::domain::carrier_values::CarrierError::InvalidActorIdentity,
        )?
        else {
            return Err(oteryn_gameplay_domain::domain::carrier_values::CarrierError::NotCreature);
        };
        if actor.runtime_scope() != self.binding.runtime_scope
            || actor.scope_generation() != self.binding.scope_generation
        {
            return Err(oteryn_gameplay_domain::domain::carrier_values::CarrierError::WrongScope);
        }
        if *generation != actor.0.actor_local_generation.0 {
            return Err(
                oteryn_gameplay_domain::domain::carrier_values::CarrierError::StaleActorGeneration,
            );
        }
        if position.context != self.pinned_position_context() {
            return Err(
                oteryn_gameplay_domain::domain::carrier_values::CarrierError::PositionContextMismatch,
            );
        }
        Ok(CompanionView {
            state: state.as_ref(),
            health: *health,
            maximum_health: spell_combat.maximum_health,
            forge: spell_combat.forge,
            position,
        })
    }
    pub fn owned_companions(
        &self,
        owner: ExactActorRef,
        session: GameSessionId,
    ) -> Result<Vec<CompanionSnapshot>, CarrierError> {
        self.carrier
            .player_slot_index(&self.continuity, owner.0, session)?;
        self.owned_companions_of_proven_player(owner, session)
    }

    fn owned_companions_of_proven_player(
        &self,
        owner: ExactActorRef,
        session: GameSessionId,
    ) -> Result<Vec<CompanionSnapshot>, CarrierError> {
        let master = CompanionMaster {
            actor: owner,
            session,
        };
        let mut out = Vec::new();
        for (index, slot) in self.carrier.slots.mastered_slots() {
            if let Slot::CreatureOccupied {
                generation,
                companion: Some(state),
                health,
                ..
            } = slot
                && state.master == Some(master)
                && *health > 0
            {
                let local = u32::try_from(index + 1).map_err(|_| {
                    oteryn_gameplay_domain::domain::carrier_values::CarrierError::CapacityArithmeticOverflow
                })?;
                let actor = ExactActorRef(
                    oteryn_gameplay_foundation::foundation::ActorRef::from_scoped_owner_parts(
                        self.binding.runtime_scope,
                        self.binding.scope_generation,
                        ActorLocalId(local),
                        ActorLocalGeneration(*generation),
                    ),
                );
                out.push(self.companion_snapshot(actor)?);
            }
        }
        Ok(out)
    }
    /// Every living creature a player owns, with its master and whether it is a familiar. Reads
    /// the creatures that have a master and no others.
    pub fn player_companions(&self) -> Vec<(ExactActorRef, CompanionMaster, bool)> {
        self.carrier
            .slots
            .mastered_slots()
            .filter_map(|(index, slot)| {
                let Slot::CreatureOccupied {
                    generation,
                    companion: Some(state),
                    health,
                    ..
                } = slot
                else {
                    return None;
                };
                let master = state.master.filter(|_| *health > 0)?;
                let actor = ExactActorRef(
                    oteryn_gameplay_foundation::foundation::ActorRef::from_scoped_owner_parts(
                        self.binding.runtime_scope,
                        self.binding.scope_generation,
                        ActorLocalId(u32::try_from(index + 1).ok()?),
                        ActorLocalGeneration(*generation),
                    ),
                );
                Some((actor, master, state.policy.is_familiar))
            })
            .collect()
    }
    /// Exact current familiar deaths, read from the same physical slots. No client
    /// death notification or prototype/name match can manufacture this source census.
    pub fn dead_owned_familiars(
        &self,
        owner: ExactActorRef,
        session: GameSessionId,
    ) -> Result<Vec<ExactActorRef>, CarrierError> {
        self.carrier
            .player_slot_index(&self.continuity, owner.0, session)?;
        let master = CompanionMaster {
            actor: owner,
            session,
        };
        let mut out = Vec::new();
        for (index, slot) in self.carrier.slots.mastered_slots() {
            if let Slot::CreatureOccupied {
                generation,
                companion: Some(state),
                health,
                ..
            } = slot
                && state.master == Some(master)
                && state.policy.is_familiar
                && *health == 0
            {
                let actor = ExactActorRef(oteryn_gameplay_foundation::foundation::ActorRef::from_scoped_owner_parts(
                self.binding.runtime_scope,
                    self.binding.scope_generation,
                    ActorLocalId(
                        u32::try_from(index + 1)
                            .map_err(|_| oteryn_gameplay_domain::domain::carrier_values::CarrierError::CapacityArithmeticOverflow)?,
                    ),
                    ActorLocalGeneration(*generation),
                ));
                // A current foreign SQL reservation keeps its exact original death pending.
                self.assert_actor_spell_unreserved(actor)?;
                out.push(actor);
            }
        }
        Ok(out)
    }
    /// Complete owner census comparison without allocating or cloning live state.
    pub fn validate_owned_companions(
        &self,
        owner: ExactActorRef,
        session: GameSessionId,
        expected: &[CompanionSnapshot],
    ) -> Result<(), CarrierError> {
        self.carrier
            .player_slot_index(&self.continuity, owner.0, session)?;
        let mut cursor = 0;
        for (index, slot) in self.carrier.slots.mastered_slots() {
            let Slot::CreatureOccupied {
                generation,
                health: 1..,
                companion: Some(state),
                ..
            } = slot
            else {
                continue;
            };
            if state.master
                != Some(CompanionMaster {
                    actor: owner,
                    session,
                })
            {
                continue;
            }
            let snapshot = expected.get(cursor).ok_or(
                oteryn_gameplay_domain::domain::carrier_values::CarrierError::PlanConflict,
            )?;
            if usize::try_from(snapshot.actor.0.actor_local_id.0).ok() != index.checked_add(1)
                || snapshot.actor.0.actor_local_generation.0 != *generation
            {
                return Err(
                    oteryn_gameplay_domain::domain::carrier_values::CarrierError::PlanConflict,
                );
            }
            self.validate_companion_snapshot(snapshot)?;
            cursor += 1;
        }
        if cursor != expected.len() {
            return Err(oteryn_gameplay_domain::domain::carrier_values::CarrierError::PlanConflict);
        }
        Ok(())
    }
    pub fn companion_creation_available(
        &self,
        position: MovementLocalPosition,
    ) -> Result<bool, CarrierError> {
        self.carrier.validate_current_continuity(&self.continuity)?;
        let Some(head) = self.carrier.free_head else {
            return Ok(false);
        };
        let index = usize::try_from(head).map_err(|_| {
            oteryn_gameplay_domain::domain::carrier_values::CarrierError::CapacityArithmeticOverflow
        })?;
        if !matches!(self.carrier.slots.get(index),Some(Slot::VacantReusable {generation,..}) if generation.checked_add(1).is_some())
        {
            return Ok(false);
        }
        Ok(self.companion_position_clear_except(position, None))
    }
    /// Placement candidates are supplied by the actual map owner and rechecked for actor
    /// occupancy under this exclusive Channel borrow. All refusals precede admission.
    #[allow(clippy::too_many_arguments)]
    pub fn create_companion(
        &mut self,
        owner: ExactActorRef,
        session: GameSessionId,
        name: &str,
        position: MovementLocalPosition,
        look: Option<u32>,
        expiry: Option<i64>,
        epoch: u64,
    ) -> Result<ExactActorRef, CarrierError> {
        self.carrier
            .player_slot_index(&self.continuity, owner.0, session)?;
        let policy = self.companion_policy(name)?;
        let context = self.pinned_position_context();
        self.carrier.validate_position_context(context)?;
        if expiry.is_some_and(|value| value < 0)
            || (policy.is_familiar && epoch == 0)
            || (policy.object_look_type.is_some() && look.is_some())
        {
            return Err(
                oteryn_gameplay_domain::domain::carrier_values::CarrierError::InvalidCommitBinding,
            );
        }
        if !self.companion_position_clear_except(position, None) {
            return Err(
                oteryn_gameplay_domain::domain::carrier_values::CarrierError::PositionSnapshotMismatch,
            );
        }
        let state = Box::new(CompanionState {
            master: Some(CompanionMaster {
                actor: owner,
                session,
            }),
            creation_speed_delta: 0,
            conditions: ConditionStore::default(),
            outfit_look_type: look.unwrap_or(policy.outfit_look_type),
            object_look_type: policy.object_look_type,
            expires_at_unix: expiry,
            lifecycle_epoch: epoch,
            party_protection: false,
            created_at_us: None,
            familiar_defense: None,
            policy: policy.clone(),
        });
        let order = self.carrier.next_tile_entry_order()?;
        let actor = self.carrier.admit_creature(
            &self.continuity,
            ActorState(0),
            &policy.definition_key,
            policy.maximum_health,
        )?;
        // Admission has established an unpositioned live slot. Direct initialization uses the
        // exact context already validated above, so no fallible operation follows allocation.
        let index = usize::try_from(actor.actor_local_id.0 - 1).map_err(|_| {
            oteryn_gameplay_domain::domain::carrier_values::CarrierError::CapacityArithmeticOverflow
        })?;
        if let Slot::CreatureOccupied {
            position: slot_position,
            companion,
            ..
        } = &mut self.carrier.slots[index]
        {
            *slot_position = Some(VersionedPosition {
                actor_local_id: actor.actor_local_id,
                actor_local_generation: actor.actor_local_generation,
                context,
                position: LocalPosition {
                    x: position.x,
                    y: position.y,
                    floor: position.floor,
                },
                revision: 1,
                last_translation_revision: 0,
                facing: None,
            });
            *companion = Some(state);
        }
        self.carrier.install_tile_entry_order(index, order);
        Ok(ExactActorRef(actor))
    }
    pub fn compare_assign_companion(
        &mut self,
        owner: ExactActorRef,
        session: GameSessionId,
        expected: &CompanionSnapshot,
    ) -> Result<CompanionSnapshot, CarrierError> {
        self.assert_actor_spell_unreserved(expected.actor)?;
        self.carrier
            .player_slot_index(&self.continuity, owner.0, session)?;
        let current = self.companion_snapshot(expected.actor)?;
        if &current != expected || current.forge.is_some() {
            return Err(oteryn_gameplay_domain::domain::carrier_values::CarrierError::PlanConflict);
        }
        let index = self
            .carrier
            .validate_ref(&self.continuity, expected.actor.0)?;
        if let Slot::CreatureOccupied {
            companion: Some(state),
            ..
        } = &mut self.carrier.slots[index]
        {
            state.master = Some(CompanionMaster {
                actor: owner,
                session,
            });
        }
        self.companion_snapshot(expected.actor)
    }
    pub fn compare_companion_state(
        &mut self,
        expected: &CompanionSnapshot,
        next: CompanionState,
    ) -> Result<(), CarrierError> {
        self.assert_actor_spell_unreserved(expected.actor)?;
        let current = self.companion_snapshot(expected.actor)?;
        if current != *expected
            || next.policy != current.state.policy
            || next.master != current.state.master
            || next.object_look_type != current.state.object_look_type
            || (next.object_look_type.is_some() && next.outfit_look_type != 0)
            || next.created_at_us != current.state.created_at_us
            || next.familiar_defense != current.state.familiar_defense
            || next
                .policy
                .base_speed
                .checked_add(next.creation_speed_delta)
                .is_none_or(|speed| speed < 0)
            || next.expires_at_unix.is_some_and(|time| time < 0)
        {
            return Err(oteryn_gameplay_domain::domain::carrier_values::CarrierError::PlanConflict);
        }
        if let Some(master) = next.master {
            self.carrier
                .player_slot_index(&self.continuity, master.actor.0, master.session)?;
        }
        let index = self
            .carrier
            .validate_ref(&self.continuity, expected.actor.0)?;
        if let Slot::CreatureOccupied { companion, .. } = &mut self.carrier.slots[index] {
            *companion = Some(Box::new(next));
        }
        Ok(())
    }
    /// Source party protection changes one existing owned field, without allocating
    /// a new condition/policy snapshot during durable successor installation.
    pub fn mark_companion_party_protection(
        &mut self,
        expected: &CompanionSnapshot,
    ) -> Result<(), CarrierError> {
        self.assert_actor_spell_unreserved(expected.actor)?;
        self.validate_companion_snapshot(expected)?;
        let index = self
            .carrier
            .validate_ref(&self.continuity, expected.actor.0)?;
        let Slot::CreatureOccupied {
            companion: Some(state),
            ..
        } = &mut self.carrier.slots[index]
        else {
            return Err(
                oteryn_gameplay_domain::domain::carrier_values::CarrierError::InvalidCreatureTarget,
            );
        };
        state.party_protection = true;
        Ok(())
    }
    pub fn despawn_companion(
        &mut self,
        owner: ExactActorRef,
        session: GameSessionId,
        expected: &CompanionSnapshot,
    ) -> Result<(), CarrierError> {
        self.assert_actor_spell_unreserved(expected.actor)?;
        self.carrier
            .player_slot_index(&self.continuity, owner.0, session)?;
        self.despawn_companion_of_proven_player(owner, session, expected)
    }

    fn despawn_companion_of_proven_player(
        &mut self,
        owner: ExactActorRef,
        session: GameSessionId,
        expected: &CompanionSnapshot,
    ) -> Result<(), CarrierError> {
        self.assert_actor_spell_unreserved(expected.actor)?;
        if expected.state.master
            != Some(CompanionMaster {
                actor: owner,
                session,
            })
        {
            return Err(oteryn_gameplay_domain::domain::carrier_values::CarrierError::PlanConflict);
        }
        self.validate_companion_snapshot(expected)?;
        self.carrier
            .remove(&self.continuity, expected.actor.0)
            .map(|_| ())
    }
    /// Owner removal drops its summons without a familiar-death callback or expiry overwrite.
    pub fn remove_owned_companions(
        &mut self,
        owner: ExactActorRef,
        session: GameSessionId,
    ) -> Result<usize, CarrierError> {
        self.carrier
            .player_slot_index(&self.continuity, owner.0, session)?;
        self.remove_companions_of_proven_player(owner, session)
    }

    pub(super) fn remove_companions_of_proven_player(
        &mut self,
        owner: ExactActorRef,
        session: GameSessionId,
    ) -> Result<usize, CarrierError> {
        let owned = self.owned_companions_of_proven_player(owner, session)?;
        for creature in &owned {
            self.assert_actor_spell_unreserved(creature.actor)?;
        }
        for creature in &owned {
            self.despawn_companion_of_proven_player(owner, session, creature)?;
        }
        Ok(owned.len())
    }
    /// SUMMON-OWNER-END-1 (CREATURE-AI-0 §8.4): the owner's death removes its summons with no
    /// death. Familiars stay for their own fenced lifecycle end (FAMILIARS0 §7).
    pub fn remove_owned_summons_except_familiars(
        &mut self,
        owner: ExactActorRef,
        session: GameSessionId,
    ) -> Result<usize, CarrierError> {
        let mut owned = self.owned_companions(owner, session)?;
        owned.retain(|creature| !creature.state.policy.is_familiar);
        for creature in &owned {
            self.assert_actor_spell_unreserved(creature.actor)?;
        }
        for creature in &owned {
            self.despawn_companion(owner, session, creature)?;
        }
        Ok(owned.len())
    }
    pub fn follow_companion(
        &mut self,
        owner: ExactActorRef,
        session: GameSessionId,
        expected: &CompanionSnapshot,
        destination: MovementLocalPosition,
    ) -> Result<(), CarrierError> {
        self.assert_actor_spell_unreserved(expected.actor)?;
        self.carrier
            .player_slot_index(&self.continuity, owner.0, session)?;
        if expected.state.master
            != Some(CompanionMaster {
                actor: owner,
                session,
            })
        {
            return Err(oteryn_gameplay_domain::domain::carrier_values::CarrierError::PlanConflict);
        }
        self.validate_companion_snapshot(expected)?;
        let current = self
            .carrier
            .read_position(&self.continuity, expected.actor.0)?;
        self.carrier.compare_commit_position(
            &self.continuity,
            current,
            self.pinned_position_context(),
            LocalPosition {
                x: destination.x,
                y: destination.y,
                floor: destination.floor,
            },
        )?;
        Ok(())
    }
}

impl ChannelActorCarrier {
    /// Shared physical reservation for companion and source-qualified native births.
    /// Callers finish all payload/source validation before invoking this primitive.
    pub(in crate::carrier) fn reserve_planned_creature_slot(
        &mut self,
        continuity: &NamespaceContinuityGuard,
        actor: ExactActorRef,
        owner: ExactActorRef,
        session: GameSessionId,
        planned: &mut Option<Box<Slot>>,
    ) -> Result<(), CarrierError> {
        self.player_slot_index(continuity, owner.0, session)?;
        let index = self.validate_ref(continuity, actor.0)?;
        if matches!(&self.slots[index], Slot::CreatureReserved { generation, owner: current_owner, session: current_session, .. }
            if *generation == actor.0.actor_local_generation.0 && *current_owner == owner && *current_session == session)
        {
            return Ok(());
        }
        let Slot::VacantReusable {
            generation,
            next_free,
        } = self.slots[index]
        else {
            return Err(CarrierError::PlanConflict);
        };
        if generation.checked_add(1) != Some(actor.0.actor_local_generation.0)
            || self.free_head.and_then(|head| usize::try_from(head).ok()) != Some(index)
        {
            return Err(CarrierError::PlanConflict);
        }
        let entry = u32::try_from(index).map_err(|_| CarrierError::CapacityArithmeticOverflow)?;
        let payload = planned.take().ok_or(CarrierError::PlanConflict)?;
        self.slots[index] = Slot::CreatureReserved {
            generation: actor.0.actor_local_generation.0,
            owner,
            session,
            planned: payload,
        };
        self.free_head = next_free;
        self.occupied.push(entry);
        Ok(())
    }

    pub(in crate::carrier) fn release_planned_creature_slot(
        &mut self,
        continuity: &NamespaceContinuityGuard,
        actor: ExactActorRef,
        owner: ExactActorRef,
        session: GameSessionId,
    ) -> Result<(), CarrierError> {
        self.player_slot_index(continuity, owner.0, session)?;
        let index = self.validate_ref(continuity, actor.0)?;
        if !matches!(&self.slots[index], Slot::CreatureReserved { generation, owner: current_owner, session: current_session, .. }
            if *generation == actor.0.actor_local_generation.0 && *current_owner == owner && *current_session == session)
        {
            return Err(CarrierError::PlanConflict);
        }
        let free = u32::try_from(index).map_err(|_| CarrierError::CapacityArithmeticOverflow)?;
        self.slots[index] = Slot::VacantReusable {
            generation: actor.0.actor_local_generation.0,
            next_free: self.free_head,
        };
        self.free_head = Some(free);
        self.unindex_occupied(free);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
    use super::*;
    fn id(n: u8) -> [u8; 16] {
        [n, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, n]
    }
    fn policy(name: &str) -> CompiledCreaturePolicy {
        CompiledCreaturePolicy {
            definition_key: format!("creature:{name}"),
            definition_revision: "test-1".into(),
            display_name: name.into(),
            maximum_health: 812,
            forge_difficulty: None,
            base_speed: 220,
            outfit_look_type: 991,
            object_look_type: None,
            summonable: true,
            convinceable: true,
            mana_cost: Some(250),
            is_familiar: false,
            condition_immunities: Vec::new(),
            preferred_distance: Some(1),
            reward_boss: Some(false),
            blocked_by_nearby_players: false,
            defense: Some(1),
            armor: Some(10),
            mitigation: None,
            resistances: vec![],
            damage_immunities: vec![],
            healing_from_damage: vec![],
            flags: CreatureFlags {
                attackable: true,
                illusionable: false,
                health_hidden: false,
            },
        }
    }
    fn owner() -> (ChannelRuntimeV1, ExactActorRef, GameSessionId) {
        owner_with_policies(vec![policy("rat")])
    }
    fn owner_with_policies(
        records: Vec<CompiledCreaturePolicy>,
    ) -> (ChannelRuntimeV1, ExactActorRef, GameSessionId) {
        let world = oteryn_gameplay_foundation::foundation::WorldId::decode(&id(1)).unwrap();
        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            world,
            oteryn_gameplay_foundation::foundation::ChannelId::decode(&id(2)).unwrap(),
            oteryn_gameplay_foundation::foundation::NodeId::decode(&id(3)).unwrap(),
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            4,
            oteryn_gameplay_content::content::channel_content_pin::ChannelContentPin::test(world),
        )
        .unwrap();
        let session =
            oteryn_gameplay_foundation::foundation::GameSessionId::decode(&id(4)).unwrap();
        let reserved = runtime.reserve_fresh_session(session).unwrap();
        let actor = runtime.commit_fresh_session(reserved).unwrap();
        runtime.initialize_first_entry_position(actor).unwrap();
        runtime
            .install_companion_policies(
                oteryn_gameplay_content::content::creature_policy::CompiledCreaturePolicies::from_active_artifact([1; 32], records).unwrap(),
            )
            .unwrap();
        (runtime, actor, session)
    }
    #[test]
    fn public_npc_blocks_companion_admission_saved_position_and_current_occupancy() {
        let (mut runtime, actor, session) = owner();
        let cell = MovementLocalPosition {
            x: 2,
            y: 2,
            floor: 0,
        };
        runtime
            .place_dynamic_npc(
                "oteryn:npc.test",
                super::super::npc_actor::NpcPlacement {
                    x: 2,
                    y: 2,
                    floor: 0,
                    direction: MovementFacing::North,
                },
            )
            .unwrap();
        assert!(!runtime.companion_creation_available(cell).unwrap());
        assert!(
            runtime
                .create_companion(actor, session, "rat", cell, None, None, 0)
                .is_err()
        );
        assert!(runtime.current_cell_occupied_except(cell, actor));
        let placed = runtime
            .place_admitted_respawn(actor, session, Some(cell), |_| true)
            .unwrap();
        assert_ne!(placed.position(), cell);
        runtime
            .place_respawned_player(actor, session, cell)
            .unwrap();
        assert!(!runtime.is_sole_current_actor_on_cell(actor).unwrap());
    }

    #[test]
    fn creature_movement_speed_merges_creation_and_condition_stores_and_refuses_conflicts() {
        use super::super::runtime_actor_conditions::*;
        use oteryn_simulation_determinism::{
            DecisionOccurrenceId, GameplayDecisionRoot, SemanticTimeMicros,
        };
        let (mut runtime, owner, session) = owner();
        let creature = runtime
            .create_companion(
                owner,
                session,
                "rat",
                MovementLocalPosition {
                    x: 2,
                    y: 2,
                    floor: 0,
                },
                None,
                None,
                50,
            )
            .unwrap();
        let before = runtime.companion_snapshot(creature).unwrap();
        let mut after = before.state.clone();
        after.creation_speed_delta = 50;
        runtime.compare_companion_state(&before, after).unwrap();
        let now = SemanticTimeMicros::from_micros(0);
        assert_eq!(
            runtime
                .actor_active_speed_delta(creature, None, now)
                .unwrap(),
            50
        );
        let root = GameplayDecisionRoot::from_bytes([9; 32]);
        let definition = ConditionDefinition::new(
            "test.paralysis",
            1,
            ConditionValues::Speed {
                paralysis: true,
                range: SpeedRange {
                    a_min: 0,
                    a_max: 0,
                    b_min: 40,
                    b_max: 40,
                },
                duration_ms: 1000,
            },
        )
        .unwrap();
        let facts = ApplicationFacts {
            now: 0,
            base_speed: 220,
            mana_shield_capacity: 0,
            target_reentry_protected: false,
            source_reentry_protected: false,
            target_is_player: false,
            decision_root: &root,
            occurrence: DecisionOccurrenceId::from_bytes([9; 16]),
        };
        let before = runtime.companion_snapshot(creature).unwrap();
        let mut after = before.state.clone();
        after
            .conditions
            .apply(
                &definition,
                Some(creature),
                ConditionSourceKind::SelfUse,
                &[],
                &facts,
            )
            .unwrap();
        let delta = after.conditions.active_speed_delta(0);
        runtime.compare_companion_state(&before, after).unwrap();
        assert_eq!(
            runtime
                .actor_active_speed_delta(creature, None, now)
                .unwrap(),
            50 + delta
        );
        let plan = runtime
            .prepare_actor_condition(
                creature,
                None,
                ActorConditionTransition::Apply {
                    definition: &definition,
                    source: ConditionSource {
                        actor: creature,
                        session: None,
                        kind: ConditionSourceKind::SelfUse,
                    },
                    immunities: &[],
                    facts,
                },
                now,
            )
            .unwrap();
        runtime.commit_actor_condition(&plan, now).unwrap();
        assert_eq!(
            runtime
                .actor_active_speed_delta(creature, None, now)
                .unwrap(),
            50 + delta
        );
        let different =
            ConditionDefinition::new("test.other.paralysis", 1, definition.values()).unwrap();
        let before = runtime.companion_snapshot(creature).unwrap();
        let mut after = before.state.clone();
        after.conditions.remove_type(ConditionType::Paralysis);
        after
            .conditions
            .apply(
                &different,
                Some(creature),
                ConditionSourceKind::SelfUse,
                &[],
                &facts,
            )
            .unwrap();
        runtime.compare_companion_state(&before, after).unwrap();
        // Two different speed conditions of one instant: the creature keeps a speed, the one of
        // its own slot, instead of none at all.
        assert_eq!(
            runtime
                .actor_active_speed_delta(creature, None, now)
                .unwrap(),
            50 + delta
        );
    }

    #[test]
    fn a_creature_hasting_itself_ends_its_paralysis_once() {
        use super::super::runtime_actor_conditions::*;
        use oteryn_simulation_determinism::{
            DecisionOccurrenceId, GameplayDecisionRoot, SemanticTimeMicros,
        };
        let (mut runtime, _, _, creature) = paralyzed_creature();
        let slow = ConditionDefinition::new(
            "test.long.paralysis",
            1,
            ConditionValues::Speed {
                paralysis: true,
                range: SpeedRange {
                    a_min: 0,
                    a_max: 0,
                    b_min: 40,
                    b_max: 40,
                },
                duration_ms: 60_000,
            },
        )
        .unwrap();
        let haste = ConditionDefinition::new(
            "test.self.haste",
            1,
            ConditionValues::Speed {
                paralysis: false,
                range: SpeedRange {
                    a_min: 1300,
                    a_max: 1300,
                    b_min: 40,
                    b_max: 40,
                },
                duration_ms: 5000,
            },
        )
        .unwrap();
        let root = GameplayDecisionRoot::from_bytes([9; 32]);
        let at = 100;
        let facts = ApplicationFacts {
            now: at,
            base_speed: 220,
            mana_shield_capacity: 0,
            target_reentry_protected: false,
            source_reentry_protected: false,
            target_is_player: false,
            decision_root: &root,
            occurrence: DecisionOccurrenceId::from_bytes([7; 16]),
        };
        // A rune paralyses it in the companion store.
        let before = runtime.companion_snapshot(creature).unwrap();
        let mut after = before.state.clone();
        after
            .conditions
            .apply(
                &slow,
                Some(creature),
                ConditionSourceKind::SelfUse,
                &[],
                &facts,
            )
            .unwrap();
        runtime.compare_companion_state(&before, after).unwrap();
        let delta = |runtime: &ChannelRuntimeV1, now| {
            runtime
                .actor_active_speed_delta(creature, None, SemanticTimeMicros::from_micros(now))
                .unwrap()
        };
        assert!(delta(&runtime, at) < 0);
        runtime
            .commit_creature_self_condition(creature, &haste, facts)
            .unwrap();
        assert!(delta(&runtime, at) > 0);
        // No paralysis is left behind the haste.
        assert_eq!(delta(&runtime, at + 5_000_000), 0);
        // The same think again changes nothing.
        assert!(
            runtime
                .commit_creature_self_condition(creature, &haste, facts)
                .is_err()
        );
    }

    fn paralyzed_creature() -> (
        ChannelRuntimeV1,
        ExactActorRef,
        GameSessionId,
        ExactActorRef,
    ) {
        use super::super::runtime_actor_conditions::*;
        use oteryn_simulation_determinism::{
            DecisionOccurrenceId, GameplayDecisionRoot, SemanticTimeMicros,
        };
        let (mut runtime, owner, session) = owner();
        let creature = runtime
            .create_companion(
                owner,
                session,
                "rat",
                MovementLocalPosition {
                    x: 2,
                    y: 2,
                    floor: 0,
                },
                None,
                None,
                0,
            )
            .unwrap();
        let root = GameplayDecisionRoot::from_bytes([9; 32]);
        let definition = ConditionDefinition::new(
            "test.paralysis",
            1,
            ConditionValues::Speed {
                paralysis: true,
                range: SpeedRange {
                    a_min: 0,
                    a_max: 0,
                    b_min: 40,
                    b_max: 40,
                },
                duration_ms: 1000,
            },
        )
        .unwrap();
        let plan = runtime
            .prepare_actor_condition(
                creature,
                None,
                ActorConditionTransition::Apply {
                    definition: &definition,
                    source: ConditionSource {
                        actor: creature,
                        session: None,
                        kind: ConditionSourceKind::SelfUse,
                    },
                    immunities: &[],
                    facts: ApplicationFacts {
                        now: 0,
                        base_speed: 220,
                        mana_shield_capacity: 0,
                        target_reentry_protected: false,
                        source_reentry_protected: false,
                        target_is_player: false,
                        decision_root: &root,
                        occurrence: DecisionOccurrenceId::from_bytes([9; 16]),
                    },
                },
                SemanticTimeMicros::from_micros(0),
            )
            .unwrap();
        runtime
            .commit_actor_condition(&plan, SemanticTimeMicros::from_micros(0))
            .unwrap();
        let before = runtime.companion_snapshot(creature).unwrap();
        let mut after = before.state.clone();
        after.conditions = runtime.actor_conditions(creature, None).unwrap().clone();
        runtime.compare_companion_state(&before, after).unwrap();
        (runtime, owner, session, creature)
    }
    fn assert_creature_cured(runtime: &ChannelRuntimeV1, creature: ExactActorRef) {
        use oteryn_gameplay_domain::domain::condition::ConditionType;
        assert!(
            !runtime
                .actor_conditions(creature, None)
                .unwrap()
                .instances()
                .iter()
                .any(|i| i.definition().condition_type() == ConditionType::Paralysis)
        );
        assert!(
            !runtime
                .companion_snapshot(creature)
                .unwrap()
                .state
                .conditions
                .instances()
                .iter()
                .any(|i| i.definition().condition_type() == ConditionType::Paralysis)
        );
    }
    #[test]
    fn source_heal_cures_paralysis_in_both_creature_stores() {
        let (mut runtime, _, _, creature) = paralyzed_creature();
        let content = runtime.content_pin().server_artifact_digest();
        runtime
            .commit_source_creature_heal_and_cure(
                content,
                &[(creature, "creature:rat".into(), 812, 1)],
                &[creature],
                100,
            )
            .unwrap();
        assert_creature_cured(&runtime, creature);
    }
    #[test]
    fn lowered_heal_batch_cures_both_creature_stores_atomically() {
        assert_lowered_heal_cures_both_creature_stores(true);
    }
    #[test]
    fn direct_spell_heal_cures_both_creature_stores_without_a_separate_effect() {
        assert_lowered_heal_cures_both_creature_stores(false);
    }
    fn assert_lowered_heal_cures_both_creature_stores(explicit_dispel: bool) {
        use super::super::runtime_actor_spell_types::*;
        let (mut runtime, owner, session, creature) = paralyzed_creature();
        let mut batch = OwnerCombatBatch {
            caster: owner,
            attacker: CharacterId::decode(&id(9)).unwrap(),
            current_lease_generation: 1,
            command: CommandRef::new(
                session,
                oteryn_gameplay_foundation::foundation::CommandId::new(1).unwrap(),
            ),
            occurrence: SpellOccurrenceBinding {
                id: "test.heal".into(),
                revisions: ["a", "b", "c", "d", "e"].map(str::to_owned),
            },
            binding: b"test.heal.binding".to_vec(),
            anchor: None,
            now_us: Some(oteryn_simulation_determinism::SemanticTimeMicros::from_micros(100)),
            now_ms: 0,
            deferred: None,
            effects: vec![
                OwnerCombatEffect {
                    target: creature,
                    sub_ordinal: 0,
                    change: OwnerCombatChange::Heal {
                        target_atom: "creature:rat".into(),
                        magnitude: 1,
                    },
                },
                OwnerCombatEffect {
                    target: creature,
                    sub_ordinal: 1,
                    change: OwnerCombatChange::DispelParalysis,
                },
            ],
        };
        if !explicit_dispel {
            batch
                .effects
                .retain(|effect| effect.change != OwnerCombatChange::DispelParalysis);
        }
        let staged = runtime.stage_spell_batch(&batch).unwrap();
        assert_ne!(
            runtime
                .actor_active_speed_delta(
                    creature,
                    None,
                    oteryn_simulation_determinism::SemanticTimeMicros::from_micros(100)
                )
                .unwrap(),
            0
        );
        runtime.commit_spell_batch(staged).unwrap();
        assert_creature_cured(&runtime, creature);
    }

    #[test]
    fn activity_boss_forms_owner_damage_replay_and_terminal_death() -> Result<(), CarrierError> {
        use oteryn_gameplay_content::content::bosses::activity_template::{
            BossForm, BossFormSequence,
        };

        let (mut runtime, _, _) = owner_with_policies(vec![policy("first"), policy("last")]);
        let actor = runtime.admit_source_pinned_lab_creature(
            MovementLocalPosition {
                x: 1,
                y: 0,
                floor: 0,
            },
            "creature:first",
            policy("first").maximum_health,
        )?;
        runtime.install_creature_policy(actor, "creature:first")?;
        runtime.bind_activity_boss_forms(
            actor,
            Arc::new(BossFormSequence {
                forms: vec![
                    BossForm {
                        creature: "creature:first".into(),
                        maximum_health: 100,
                        advance_at_health: Some(50),
                    },
                    BossForm {
                        creature: "creature:last".into(),
                        maximum_health: 50,
                        advance_at_health: None,
                    },
                ],
                advance_delay_ms: 50,
                revert_delay_ms: 60_000,
            }),
        )?;
        let hit = |runtime: &mut ChannelRuntimeV1, target: &[u8], at, occurrence, binding| {
            runtime.borrow_exact_actor_commit_at_us(at).commit_damage(
                actor,
                OwnerDamageCommand {
                    target,
                    occurrence,
                    binding,
                    damage: 100,
                },
            )
        };
        assert_eq!(
            hit(&mut runtime, b"creature:first", 100_000, b"a", b"a\0form")?.health_after,
            1
        );
        assert!(!hit(&mut runtime, b"creature:first", 130_000, b"a", b"a\0form")?.applied);
        assert_eq!(runtime.activity_boss_form_due_us(), Some(150_000));
        assert_eq!(runtime.tick_activity_boss_form(149_999)?, None);
        assert_eq!(runtime.tick_activity_boss_form(150_000)?, Some(actor));
        let second = runtime.companion_snapshot(actor)?;
        assert_eq!(second.state.policy.definition_key, "creature:last");
        assert_eq!((second.health, second.maximum_health), (50, 50));
        assert_eq!(runtime.tick_activity_boss_form(60_150_000)?, Some(actor));
        assert_eq!(runtime.companion_snapshot(actor)?.health, 100);
        hit(
            &mut runtime,
            b"creature:first",
            60_200_000,
            b"b",
            b"b\0form",
        )?;
        assert_eq!(runtime.tick_activity_boss_form(60_250_000)?, Some(actor));
        assert_eq!(
            hit(&mut runtime, b"creature:last", 60_300_000, b"c", b"c\0form")?.health_after,
            0
        );
        assert_eq!(runtime.activity_boss_form_due_us(), None);
        assert_eq!(runtime.tick_activity_boss_form(120_250_000)?, None);
        Ok(())
    }

    #[test]
    fn physical_profile_transform_preserves_hp_actor_history_and_returns_with_fresh_epoch() {
        let mut first = policy("guardian");
        first.maximum_health = 20;
        let mut alternate = policy("blazing");
        alternate.maximum_health = 20;
        alternate.outfit_look_type = 1001;
        alternate.base_speed = 250;
        alternate.resistances = vec![CreatureResistance {
            damage_type: "ice".into(),
            percent: CreatureExactRatio {
                numerator: -30,
                denominator: 1,
            },
        }];
        let (mut runtime, _, _) = owner_with_policies(vec![first, alternate]);
        let actor = runtime
            .admit_source_pinned_lab_creature(
                MovementLocalPosition {
                    x: 1,
                    y: 0,
                    floor: 0,
                },
                "creature:guardian",
                20,
            )
            .unwrap();
        runtime
            .install_creature_policy(actor, "creature:guardian")
            .unwrap();
        let before = runtime.companion_snapshot(actor).unwrap();
        let index = runtime
            .carrier
            .validate_ref(&runtime.continuity, actor.0)
            .unwrap();
        let previous_slot = runtime.carrier.slots[index].clone();
        let prepared = runtime
            .prepare_creature_profile_transformation(&before, "creature:blazing")
            .unwrap();
        let after = runtime
            .commit_creature_profile_transformation(prepared)
            .unwrap();
        assert_eq!(after.actor, before.actor);
        assert_eq!(after.health, 20);
        assert_eq!(after.state.policy.definition_key, "creature:blazing");
        assert_eq!(after.state.outfit_look_type, 1001);
        assert_eq!(after.state.current_speed(0).unwrap(), 250);
        assert_eq!(
            after.state.lifecycle_epoch,
            before.state.lifecycle_epoch + 1
        );
        if let (
            Slot::CreatureOccupied {
                target_identity: a,
                committed: ca,
                damage_contributors: da,
                ..
            },
            Slot::CreatureOccupied {
                target_identity: b,
                committed: cb,
                damage_contributors: db,
                ..
            },
        ) = (&previous_slot, &runtime.carrier.slots[index])
        {
            assert_eq!(a.as_ref(), b"creature:guardian");
            assert_eq!(b.as_ref(), b"creature:blazing");
            assert_eq!(ca, cb);
            assert_eq!(da, db);
        } else {
            panic!("physical Creature slots required");
        }
        assert!(runtime.validate_companion_snapshot(&before).is_err());
        let prepared = runtime
            .prepare_creature_profile_transformation(&after, "creature:guardian")
            .unwrap();
        let returned = runtime
            .commit_creature_profile_transformation(prepared)
            .unwrap();
        assert_eq!(returned.state.policy.definition_key, "creature:guardian");
        assert_eq!(returned.health, 20);
        assert_eq!(returned.state.lifecycle_epoch, 2);
    }
    #[test]
    fn physical_profile_transform_stale_actor_and_foreign_profile_never_mutate() {
        let mut first = policy("guardian");
        first.maximum_health = 20;
        let mut alternate = policy("blazing");
        alternate.maximum_health = 20;
        let mut too_small = policy("small");
        too_small.maximum_health = 19;
        let (mut runtime, _, _) = owner_with_policies(vec![first, alternate, too_small]);
        let actor = runtime
            .admit_source_pinned_lab_creature(
                MovementLocalPosition {
                    x: 1,
                    y: 0,
                    floor: 0,
                },
                "creature:guardian",
                20,
            )
            .unwrap();
        runtime
            .install_creature_policy(actor, "creature:guardian")
            .unwrap();
        let before = runtime.companion_snapshot(actor).unwrap();
        assert!(
            runtime
                .prepare_creature_profile_transformation(&before, "blazing")
                .is_err()
        );
        assert!(
            runtime
                .prepare_creature_profile_transformation(&before, "creature:unknown")
                .is_err()
        );
        assert!(
            runtime
                .prepare_creature_profile_transformation(&before, "creature:small")
                .is_err()
        );
        assert_eq!(runtime.companion_snapshot(actor).unwrap(), before);
        let stale = runtime
            .prepare_creature_profile_transformation(&before, "creature:blazing")
            .unwrap();
        let current = runtime
            .prepare_creature_profile_transformation(&before, "creature:blazing")
            .unwrap();
        runtime
            .commit_creature_profile_transformation(current)
            .unwrap();
        let after = runtime.companion_snapshot(actor).unwrap();
        assert!(
            runtime
                .commit_creature_profile_transformation(stale)
                .is_err()
        );
        assert_eq!(runtime.companion_snapshot(actor).unwrap(), after);
        let removed = runtime
            .prepare_creature_profile_transformation(&after, "creature:guardian")
            .unwrap();
        runtime.remove_test_actor(actor).unwrap();
        assert!(
            runtime
                .commit_creature_profile_transformation(removed)
                .is_err()
        );
    }
    #[test]
    fn qualified_variant_exact_keys_resolve_and_ambiguous_names_never_choose_export_order() {
        let mut second = policy("RAT");
        second.definition_key = "creature:rat-alternate".into();
        second.maximum_health = 25;
        let first = policy("rat");
        let unique = policy("wolf");
        for records in [
            vec![first.clone(), second.clone(), unique.clone()],
            vec![second.clone(), unique.clone(), first.clone()],
        ] {
            let (runtime, _, _) = owner_with_policies(records);
            assert_eq!(
                runtime
                    .companion_policy("creature:rat")
                    .unwrap()
                    .maximum_health,
                812
            );
            assert_eq!(
                runtime
                    .companion_policy("creature:rat-alternate")
                    .unwrap()
                    .maximum_health,
                25
            );
            assert!(matches!(
                runtime.companion_policy("rat"),
                Err(oteryn_gameplay_domain::domain::carrier_values::CarrierError::InvalidCreatureTarget)
            ));
            assert!(matches!(
                runtime.companion_policy("RaT"),
                Err(oteryn_gameplay_domain::domain::carrier_values::CarrierError::InvalidCreatureTarget)
            ));
            assert_eq!(
                runtime.companion_policy("WOLF").unwrap().definition_key,
                "creature:wolf"
            );
            assert!(matches!(
                runtime.companion_policy("unknown"),
                Err(oteryn_gameplay_domain::domain::carrier_values::CarrierError::InvalidCreatureTarget)
            ));
        }
        let mut duplicate = first.clone();
        duplicate.display_name = "different-name".into();
        assert!(matches!(
            oteryn_gameplay_content::content::creature_policy::CompiledCreaturePolicies::from_active_artifact(
                [1; 32],
                vec![first, duplicate]
            ),
            Err(oteryn_gameplay_domain::domain::carrier_values::CarrierError::InvalidCreatureTarget)
        ));
    }
    #[test]
    fn qualified_exact_key_wins_over_another_policy_display_name() {
        let first = policy("rat");
        let mut second = policy("other");
        second.display_name = "creature:rat".into();
        let (runtime, _, _) = owner_with_policies(vec![second, first]);
        assert_eq!(
            runtime
                .companion_policy("creature:rat")
                .unwrap()
                .definition_key,
            "creature:rat"
        );
    }

    #[test]
    fn qualified_object_appearance_survives_reserved_spawn_and_actual_snapshot() {
        let mut object = policy("object-creature");
        object.maximum_health = 20;
        object.outfit_look_type = 0;
        object.object_look_type = Some(2122);
        assert_eq!(object.outfit_appearance(), None);
        let (mut runtime, owner, session) = owner_with_policies(vec![object]);
        let position = MovementLocalPosition {
            x: 1,
            y: 0,
            floor: 0,
        };
        for override_look in [0, 2122, 991] {
            assert!(
                runtime
                    .prepare_companion_spawn(
                        owner,
                        session,
                        "object-creature",
                        position,
                        Some(override_look),
                        None,
                        0,
                        0,
                        false
                    )
                    .is_err()
            );
            assert!(
                runtime
                    .create_companion(
                        owner,
                        session,
                        "object-creature",
                        position,
                        Some(override_look),
                        None,
                        0
                    )
                    .is_err()
            );
            assert!(runtime.companion_creation_available(position).unwrap());
        }
        let mut prepared = runtime
            .prepare_companion_spawn(
                owner,
                session,
                "object-creature",
                position,
                None,
                None,
                0,
                0,
                false,
            )
            .unwrap();
        let expected = prepared.clone();
        runtime.reserve_companion_spawn(&mut prepared).unwrap();
        let actor = runtime.install_companion_spawn(expected).unwrap();
        let snapshot = runtime.companion_snapshot(actor).unwrap();
        assert_eq!(snapshot.state.outfit_look_type, 0);
        assert_eq!(snapshot.state.object_look_type, Some(2122));
        assert_eq!(snapshot.state.policy.object_look_type, Some(2122));
        assert_eq!(snapshot.state.policy.outfit_appearance(), None);
        assert!(!snapshot.state.conditions.invisible_at(0));
        runtime.validate_companion_snapshot(&snapshot).unwrap();
        for change in 0..3 {
            let mut altered = snapshot.clone();
            match change {
                0 => altered.state.object_look_type = None,
                1 => altered.state.object_look_type = Some(2123),
                _ => altered.state.outfit_look_type = 2122,
            }
            assert!(runtime.validate_companion_snapshot(&altered).is_err());
            assert!(
                runtime
                    .compare_companion_state(&snapshot, altered.state)
                    .is_err()
            );
            assert_eq!(runtime.companion_snapshot(actor).unwrap(), snapshot);
        }
        let direct = runtime
            .create_companion(
                owner,
                session,
                "object-creature",
                MovementLocalPosition {
                    x: 2,
                    y: 0,
                    floor: 0,
                },
                None,
                None,
                0,
            )
            .unwrap();
        let direct = runtime.companion_snapshot(direct).unwrap();
        assert_eq!(
            (direct.state.outfit_look_type, direct.state.object_look_type),
            (0, Some(2122))
        );
        let wild = runtime
            .admit_pinned_test_creature(MovementLocalPosition {
                x: 3,
                y: 0,
                floor: 0,
            })
            .unwrap();
        runtime
            .install_creature_policy(wild, "object-creature")
            .unwrap();
        let wild = runtime.companion_snapshot(wild).unwrap();
        assert_eq!(
            (wild.state.outfit_look_type, wild.state.object_look_type),
            (0, Some(2122))
        );
        assert!(wild.state.master.is_none());
    }
    #[test]
    fn qualified_object_policy_refuses_contradictory_outfit_flags_or_familiar_override() {
        let mut object = policy("object-creature");
        object.outfit_look_type = 0;
        object.object_look_type = Some(2122);
        oteryn_gameplay_content::content::creature_policy::CompiledCreaturePolicies::from_active_artifact(
            [1; 32],
            vec![object.clone()],
        )
        .unwrap();
        for change in 0..4 {
            let mut altered = object.clone();
            match change {
                0 => altered.object_look_type = Some(0),
                1 => altered.outfit_look_type = 2122,
                2 => altered.flags.illusionable = true,
                _ => altered.is_familiar = true,
            }
            if change == 2 {
                assert!(altered.flags.illusionable);
                assert_eq!(altered.outfit_appearance(), None);
                oteryn_gameplay_content::content::creature_policy::CompiledCreaturePolicies::from_active_artifact([1; 32], vec![altered]).unwrap();
            } else {
                assert!(
                    oteryn_gameplay_content::content::creature_policy::CompiledCreaturePolicies::from_active_artifact([1; 32], vec![altered]).is_err()
                );
            }
        }
    }
    #[test]
    fn reserved_spawn_uses_real_free_head_and_rechecks_occupied_and_recycled_slots() {
        let (mut runtime, owner, session) = owner();
        let cell = MovementLocalPosition {
            x: 1,
            y: 0,
            floor: 0,
        };
        let prepared = runtime
            .prepare_companion_spawn(
                owner,
                session,
                "rat",
                cell,
                Some(992),
                Some(1900),
                7,
                50,
                true,
            )
            .unwrap();
        let predicted = prepared.actor();
        assert!(!runtime.contains_live_creature(predicted));
        let duplicate = prepared.clone();
        let creature = runtime.install_companion_spawn(prepared).unwrap();
        assert_eq!(creature, predicted);
        let actual = runtime.companion_snapshot(creature).unwrap();
        assert_eq!(actual.health, 812);
        assert_eq!(actual.maximum_health, 812);
        assert_eq!(actual.state.current_speed(0).unwrap(), 270);
        assert_eq!(actual.state.outfit_look_type, 992);
        assert_eq!(actual.state.expires_at_unix, Some(1900));
        assert_eq!(actual.state.lifecycle_epoch, 7);
        assert!(actual.state.party_protection);
        assert!(runtime.install_companion_spawn(duplicate.clone()).is_err());
        assert_eq!(runtime.companion_snapshot(creature).unwrap(), actual);
        runtime.despawn_companion(owner, session, &actual).unwrap();
        assert!(runtime.install_companion_spawn(duplicate).is_err());
        assert!(runtime.owned_companions(owner, session).unwrap().is_empty());
        let fresh = runtime
            .prepare_companion_spawn(owner, session, "rat", cell, None, None, 0, 0, false)
            .unwrap();
        assert_eq!(fresh.actor().actor_local_id(), predicted.actor_local_id());
        assert!(fresh.actor().actor_local_generation() > predicted.actor_local_generation());
    }
    #[test]
    fn unresolved_actual_reservation_survives_other_admission_and_consumes_its_real_cell() {
        let (mut runtime, owner, session) = owner();
        let cell = MovementLocalPosition {
            x: 1,
            y: 0,
            floor: 0,
        };
        let mut prepared = runtime
            .prepare_companion_spawn(owner, session, "rat", cell, None, None, 0, 0, false)
            .unwrap();
        let retained = prepared.clone();
        let predicted = prepared.actor();
        runtime.reserve_companion_spawn(&mut prepared).unwrap();
        for field in 0..3 {
            let mut changed = retained.clone();
            match field {
                0 => changed.position.x += 1,
                1 => changed.state.party_protection = !changed.state.party_protection,
                _ => changed.state.lifecycle_epoch += 1,
            }
            assert!(runtime.install_companion_spawn(changed).is_err());
            runtime.validate_companion_spawn(&retained).unwrap();
        }
        assert!(!runtime.contains_live_creature(predicted));
        assert!(runtime.owned_companions(owner, session).unwrap().is_empty());
        assert!(!runtime.companion_creation_available(cell).unwrap());
        assert!(
            runtime
                .create_companion(owner, session, "rat", cell, None, None, 0)
                .is_err()
        );
        let other = runtime
            .create_companion(
                owner,
                session,
                "rat",
                MovementLocalPosition {
                    x: 2,
                    y: 0,
                    floor: 0,
                },
                None,
                None,
                0,
            )
            .unwrap();
        assert_ne!(other.actor_local_id(), predicted.actor_local_id());
        runtime.validate_companion_spawn(&retained).unwrap();
        runtime.reserve_companion_spawn(&mut prepared).unwrap();
        assert_eq!(
            runtime.install_companion_spawn(retained.clone()).unwrap(),
            predicted
        );
        assert!(runtime.install_companion_spawn(retained).is_err());
        assert_eq!(
            runtime
                .companion_snapshot(predicted)
                .unwrap()
                .maximum_health,
            812
        );
        assert_eq!(runtime.owned_companions(owner, session).unwrap().len(), 2);
    }
    #[test]
    fn definite_reservation_rollback_burns_incarnation_and_stale_proof_cannot_touch_reuse() {
        let (mut runtime, owner, session) = owner();
        let cell = MovementLocalPosition {
            x: 1,
            y: 0,
            floor: 0,
        };
        let mut prepared = runtime
            .prepare_companion_spawn(owner, session, "rat", cell, None, None, 0, 0, false)
            .unwrap();
        let predicted = prepared.actor();
        assert!(runtime.rollback_companion_spawn(&prepared).is_err());
        runtime.reserve_companion_spawn(&mut prepared).unwrap();
        runtime.rollback_companion_spawn(&prepared).unwrap();
        assert!(runtime.rollback_companion_spawn(&prepared).is_err());
        let actual = runtime
            .create_companion(owner, session, "rat", cell, None, None, 0)
            .unwrap();
        assert_eq!(actual.actor_local_id(), predicted.actor_local_id());
        assert!(actual.actor_local_generation() > predicted.actor_local_generation());
        let snapshot = runtime.companion_snapshot(actual).unwrap();
        assert!(runtime.rollback_companion_spawn(&prepared).is_err());
        assert!(runtime.install_companion_spawn(prepared).is_err());
        runtime.validate_companion_snapshot(&snapshot).unwrap();
    }
    /// VIS-3 (Codex 4178855592): the companion reserve, install and rollback paths keep the
    /// occupied-slot index equal to the slots off the free list, so installed companions are in
    /// the census.
    #[test]
    fn companion_reserve_install_and_rollback_keep_the_occupied_index_exact() {
        let by_scan = |runtime: &ChannelRuntimeV1| -> Vec<u32> {
            (0_u32..)
                .zip(runtime.carrier.slots.iter())
                .filter(|(_, slot)| {
                    matches!(
                        slot,
                        Slot::Occupied { .. }
                            | Slot::CreatureOccupied { .. }
                            | Slot::CreatureReserved { .. }
                    )
                })
                .map(|(index, _)| index)
                .collect()
        };
        let indexed = |runtime: &ChannelRuntimeV1| -> Vec<u32> {
            let mut occupied = runtime.carrier.occupied.clone();
            occupied.sort_unstable();
            occupied
        };
        let (mut runtime, owner, session) = owner();
        let cell = MovementLocalPosition {
            x: 1,
            y: 0,
            floor: 0,
        };
        let before = indexed(&runtime);
        assert_eq!(before, by_scan(&runtime));
        let mut rolled_back = runtime
            .prepare_companion_spawn(owner, session, "rat", cell, None, None, 0, 0, false)
            .unwrap();
        runtime.reserve_companion_spawn(&mut rolled_back).unwrap();
        runtime.reserve_companion_spawn(&mut rolled_back).unwrap();
        assert_eq!(indexed(&runtime), by_scan(&runtime));
        assert_eq!(indexed(&runtime).len(), before.len() + 1);
        runtime.rollback_companion_spawn(&rolled_back).unwrap();
        assert_eq!(indexed(&runtime), before);
        let mut reserved = runtime
            .prepare_companion_spawn(owner, session, "rat", cell, None, None, 0, 0, false)
            .unwrap();
        runtime.reserve_companion_spawn(&mut reserved).unwrap();
        let installed = runtime.install_companion_spawn(reserved).unwrap();
        assert_eq!(indexed(&runtime), by_scan(&runtime));
        let next_cell = MovementLocalPosition { x: 2, ..cell };
        let direct = runtime
            .create_companion(owner, session, "rat", next_cell, None, None, 0)
            .unwrap();
        assert_eq!(indexed(&runtime), by_scan(&runtime));
        assert_eq!(indexed(&runtime).len(), before.len() + 2);
        let visible = runtime.visible_entities();
        for companion in [installed, direct] {
            assert!(
                visible.creatures.iter().any(|seen| seen.actor == companion),
                "an installed companion is in the census: {companion:?}"
            );
        }
        let snapshot = runtime.companion_snapshot(installed).unwrap();
        runtime
            .despawn_companion(owner, session, &snapshot)
            .unwrap();
        assert_eq!(indexed(&runtime), by_scan(&runtime));
        assert_eq!(indexed(&runtime).len(), before.len() + 1);
    }
    #[test]
    fn pending_actual_damage_batch_blocks_companion_mutations_and_all_owner_removal_atomically() {
        use super::super::runtime_actor_spell_types::{
            OwnerCombatBatch, OwnerCombatChange, OwnerCombatEffect, SpellOccurrenceBinding,
        };
        let (mut runtime, owner, session) = owner();
        let first = runtime
            .create_companion(
                owner,
                session,
                "rat",
                MovementLocalPosition {
                    x: 1,
                    y: 0,
                    floor: 0,
                },
                None,
                None,
                0,
            )
            .unwrap();
        let second = runtime
            .create_companion(
                owner,
                session,
                "rat",
                MovementLocalPosition {
                    x: 2,
                    y: 0,
                    floor: 0,
                },
                None,
                None,
                0,
            )
            .unwrap();
        let before = runtime.companion_snapshot(second).unwrap();
        let batch = OwnerCombatBatch {
            caster: owner,
            attacker: oteryn_gameplay_foundation::foundation::CharacterId::decode(&id(5)).unwrap(),
            current_lease_generation: 1,
            command: oteryn_gameplay_foundation::foundation::CommandRef::new(
                session,
                oteryn_gameplay_foundation::foundation::CommandId::new(7).unwrap(),
            ),
            occurrence: SpellOccurrenceBinding {
                id: "test:actual-companion-pending".into(),
                revisions: ["rules:1", "content:1", "world:1", "formula:1", "sim:1"]
                    .map(str::to_owned),
            },
            binding: b"test:qualified-companion-damage".to_vec(),
            anchor: None,
            now_us: None,
            now_ms: 100,
            effects: vec![OwnerCombatEffect {
                target: second,
                sub_ordinal: 0,
                change: OwnerCombatChange::Damage {
                    target_atom: "creature:rat".into(),
                    magnitude: 3,
                },
            }],
            deferred: None,
        };
        let mut staged = runtime.stage_spell_batch(&batch).unwrap();
        runtime.reserve_spell_batch(&mut staged).unwrap();
        assert!(runtime.actor_spell_reserved(second));
        assert_eq!(
            runtime.despawn_companion(owner, session, &before),
            Err(oteryn_gameplay_domain::domain::carrier_values::CarrierError::PlanConflict)
        );
        assert_eq!(
            runtime.follow_companion(
                owner,
                session,
                &before,
                MovementLocalPosition {
                    x: 3,
                    y: 0,
                    floor: 0
                }
            ),
            Err(oteryn_gameplay_domain::domain::carrier_values::CarrierError::PlanConflict)
        );
        assert_eq!(
            runtime.compare_companion_state(&before, before.state.clone()),
            Err(oteryn_gameplay_domain::domain::carrier_values::CarrierError::PlanConflict)
        );
        assert_eq!(
            runtime.mark_companion_party_protection(&before),
            Err(oteryn_gameplay_domain::domain::carrier_values::CarrierError::PlanConflict)
        );
        assert_eq!(
            runtime.remove_owned_companions(owner, session),
            Err(oteryn_gameplay_domain::domain::carrier_values::CarrierError::PlanConflict)
        );
        assert!(runtime.contains_live_creature(first));
        runtime.validate_companion_snapshot(&before).unwrap();
        assert!(runtime.commit_spell_batch(staged).unwrap().applied);
        assert_eq!(runtime.companion_snapshot(second).unwrap().health, 809);
        assert_eq!(runtime.remove_owned_companions(owner, session).unwrap(), 2);
    }
    #[test]
    fn intervening_physical_admission_invalidates_predicted_spawn_without_partial_install() {
        let (mut runtime, owner, session) = owner();
        let prepared = runtime
            .prepare_companion_spawn(
                owner,
                session,
                "rat",
                MovementLocalPosition {
                    x: 1,
                    y: 0,
                    floor: 0,
                },
                None,
                None,
                0,
                0,
                false,
            )
            .unwrap();
        let actual = runtime
            .create_companion(
                owner,
                session,
                "rat",
                MovementLocalPosition {
                    x: 2,
                    y: 0,
                    floor: 0,
                },
                None,
                None,
                0,
            )
            .unwrap();
        assert_eq!(actual, prepared.actor());
        let before = runtime.companion_snapshot(actual).unwrap();
        assert!(runtime.install_companion_spawn(prepared).is_err());
        assert_eq!(runtime.companion_snapshot(actual).unwrap(), before);
        assert_eq!(runtime.owned_companions(owner, session).unwrap().len(), 1);
    }
    #[test]
    fn installed_active_policy_creates_real_slot_and_recycled_generation_is_stale() {
        let (mut runtime, owner, session) = owner();
        let pos = MovementLocalPosition {
            x: 1,
            y: 0,
            floor: 0,
        };
        let creature = runtime
            .create_companion(owner, session, "rat", pos, None, None, 0)
            .unwrap();
        let before = runtime.companion_snapshot(creature).unwrap();
        assert_eq!(before.health, 812);
        assert_eq!(before.maximum_health, 812);
        assert_eq!(before.position, pos);
        assert_eq!(before.state.policy.mana_cost, Some(250));
        assert_eq!(runtime.owned_companions(owner, session).unwrap().len(), 1);
        assert!(runtime.contains_live_creature(creature));
        runtime.despawn_companion(owner, session, &before).unwrap();
        assert!(!runtime.contains_live_creature(creature));
        let replacement = runtime
            .create_companion(owner, session, "rat", pos, None, None, 0)
            .unwrap();
        assert_ne!(creature, replacement);
        assert!(matches!(
            runtime.despawn_companion(owner, session, &before),
            Err(oteryn_gameplay_domain::domain::carrier_values::CarrierError::StaleActorGeneration)
        ));
        assert!(runtime.contains_live_creature(replacement));
        assert_eq!(runtime.owned_companions(owner, session).unwrap().len(), 1);
    }
    #[test]
    fn artifact_policy_unknown_prototypes_and_occupancy_refuse_before_allocation() {
        let (mut runtime, owner, session) = owner();
        let wrong =
            oteryn_gameplay_content::content::creature_policy::CompiledCreaturePolicies::from_active_artifact(
                [2; 32],
                vec![policy("dog")],
            )
            .unwrap();
        assert_eq!(
            runtime.install_companion_policies(wrong),
            Err(oteryn_gameplay_domain::domain::carrier_values::CarrierError::ContentPinWorldMismatch)
        );
        let pos = MovementLocalPosition {
            x: 1,
            y: 0,
            floor: 0,
        };
        assert!(
            runtime
                .create_companion(owner, session, "unknown", pos, None, None, 0)
                .is_err()
        );
        assert!(
            runtime
                .create_companion(
                    owner,
                    session,
                    "rat",
                    MovementLocalPosition {
                        x: 0,
                        y: 0,
                        floor: 0
                    },
                    None,
                    None,
                    0
                )
                .is_err()
        );
        assert_eq!(runtime.owned_companions(owner, session).unwrap().len(), 0);
        assert!(runtime.companion_creation_available(pos).unwrap());
        assert!(
            oteryn_gameplay_content::content::creature_policy::CompiledCreaturePolicies::from_active_artifact(
                [1; 32],
                vec![policy("rat"), {
                    let mut duplicate = policy("RAT");
                    duplicate.definition_key = policy("rat").definition_key;
                    duplicate
                }]
            )
            .is_err()
        );
        let mut undefined = policy("unknown");
        undefined.mana_cost = None;
        assert!(
            oteryn_gameplay_content::content::creature_policy::CompiledCreaturePolicies::from_active_artifact(
                [1; 32],
                vec![undefined]
            )
            .is_err()
        );
    }
    #[test]
    fn owner_removal_drops_physical_summons_and_snapshot_update_is_compared() {
        let (mut runtime, owner, session) = owner();
        let creature = runtime
            .create_companion(
                owner,
                session,
                "rat",
                MovementLocalPosition {
                    x: 1,
                    y: 0,
                    floor: 0,
                },
                None,
                None,
                0,
            )
            .unwrap();
        let before = runtime.companion_snapshot(creature).unwrap();
        runtime.validate_companion_snapshot(&before).unwrap();
        let mut changed = before.state.clone();
        changed.creation_speed_delta = 50;
        runtime.compare_companion_state(&before, changed).unwrap();
        let current = runtime.companion_snapshot(creature).unwrap();
        assert_eq!(
            runtime.validate_companion_snapshot(&before),
            Err(oteryn_gameplay_domain::domain::carrier_values::CarrierError::PlanConflict)
        );
        runtime.validate_companion_snapshot(&current).unwrap();
        for field in 0..4 {
            let mut substituted = current.clone();
            match field {
                0 => substituted.health -= 1,
                1 => substituted.maximum_health += 1,
                2 => substituted.position.x += 1,
                _ => substituted.position_revision += 1,
            }
            assert_eq!(
                runtime.validate_companion_snapshot(&substituted),
                Err(oteryn_gameplay_domain::domain::carrier_values::CarrierError::PlanConflict)
            );
        }
        assert_eq!(current.state.current_speed(0).unwrap(), 270);
        assert_eq!(
            runtime.compare_companion_state(&before, before.state.clone()),
            Err(oteryn_gameplay_domain::domain::carrier_values::CarrierError::PlanConflict)
        );
        assert_eq!(runtime.remove_owned_companions(owner, session).unwrap(), 1);
        assert!(!runtime.contains_live_creature(creature));
        assert_eq!(runtime.owned_companions(owner, session).unwrap().len(), 0);
    }
    #[test]
    fn terminal_owner_removal_takes_its_summons_and_a_wrong_session_takes_none() {
        let (mut runtime, owner, session) = owner();
        let summon = |runtime: &mut ChannelRuntimeV1, x| {
            runtime
                .create_companion(
                    owner,
                    session,
                    "rat",
                    MovementLocalPosition { x, y: 0, floor: 0 },
                    None,
                    None,
                    0,
                )
                .unwrap()
        };
        let first = summon(&mut runtime, 1);
        let second = summon(&mut runtime, 2);
        let other = oteryn_gameplay_foundation::foundation::GameSessionId::decode(&id(9)).unwrap();
        assert_eq!(
            runtime.remove_terminal_session(other, owner),
            Err(oteryn_gameplay_domain::domain::carrier_values::CarrierError::PlayerReservationMismatch)
        );
        assert!(runtime.contains_live_creature(first) && runtime.contains_live_creature(second));
        runtime.remove_terminal_session(session, owner).unwrap();
        assert!(!runtime.contains_live_creature(first));
        assert!(!runtime.contains_live_creature(second));
        assert!(runtime.player_control_facts(owner, session).is_err());
    }
    #[test]
    fn owner_death_removes_summons_but_leaves_the_familiar_to_its_lifecycle() {
        let mut familiar = policy("fam");
        familiar.is_familiar = true;
        let (mut runtime, owner, session) = owner_with_policies(vec![policy("rat"), familiar]);
        let at = |x| MovementLocalPosition { x, y: 0, floor: 0 };
        let rat = runtime
            .create_companion(owner, session, "rat", at(1), None, None, 0)
            .unwrap();
        let fam = runtime
            .create_companion(owner, session, "fam", at(2), None, None, 1)
            .unwrap();
        assert_eq!(
            runtime
                .remove_owned_summons_except_familiars(owner, session)
                .unwrap(),
            1
        );
        assert!(!runtime.contains_live_creature(rat));
        assert!(runtime.contains_live_creature(fam));
        assert_eq!(
            runtime
                .remove_owned_summons_except_familiars(owner, session)
                .unwrap(),
            0
        );
        assert!(runtime.player_control_facts(owner, session).is_ok());
    }
    #[test]
    fn applied_creature_damage_dispels_actual_invisibility_but_historical_replay_keeps_new_condition()
     {
        use super::super::runtime_actor_spell_types::{
            OwnerCombatBatch, OwnerCombatChange, OwnerCombatEffect, SpellOccurrenceBinding,
        };
        use {
            oteryn_gameplay_domain::domain::condition::ConditionValues,
            oteryn_gameplay_foundation::foundation::condition::{
                ApplicationFacts, ConditionDefinition, ConditionSourceKind,
            },
        };
        let (mut runtime, owner, session) = owner();
        let actor = runtime
            .create_companion(
                owner,
                session,
                "rat",
                MovementLocalPosition {
                    x: 1,
                    y: 0,
                    floor: 0,
                },
                None,
                None,
                0,
            )
            .unwrap();
        let root = oteryn_simulation_determinism::GameplayDecisionRoot::from_bytes([8; 32]);
        let facts = ApplicationFacts {
            now: 1000,
            base_speed: 220,
            mana_shield_capacity: 0,
            target_reentry_protected: false,
            source_reentry_protected: false,
            target_is_player: false,
            decision_root: &root,
            occurrence: oteryn_simulation_determinism::DecisionOccurrenceId::from_bytes([9; 16]),
        };
        let invisible = ConditionDefinition::new(
            "source.monster.invisible",
            1,
            ConditionValues::Invisible {
                duration_ms: 200_000,
            },
        )
        .unwrap();
        let install = |runtime: &mut ChannelRuntimeV1| {
            let before = runtime.companion_snapshot(actor).unwrap();
            let mut next = before.state.clone();
            next.conditions
                .apply(
                    &invisible,
                    Some(owner),
                    ConditionSourceKind::SelfUse,
                    &[],
                    &facts,
                )
                .unwrap();
            runtime.compare_companion_state(&before, next).unwrap();
        };
        install(&mut runtime);
        let batch = OwnerCombatBatch {
            caster: owner,
            attacker: oteryn_gameplay_foundation::foundation::CharacterId::decode(&id(5)).unwrap(),
            current_lease_generation: 1,
            command: oteryn_gameplay_foundation::foundation::CommandRef::new(
                session,
                oteryn_gameplay_foundation::foundation::CommandId::new(1).unwrap(),
            ),
            occurrence: SpellOccurrenceBinding {
                id: "source-monster-drain-health".into(),
                revisions: ["rules:1", "content:1", "world:1", "formula:1", "sim:1"]
                    .map(str::to_owned),
            },
            binding: b"source.monster.drainHealth.invisible".to_vec(),
            anchor: None,
            now_us: None,
            now_ms: 100,
            effects: vec![OwnerCombatEffect {
                target: actor,
                sub_ordinal: 0,
                change: OwnerCombatChange::Damage {
                    target_atom: "creature:rat".into(),
                    magnitude: 3,
                },
            }],
            deferred: None,
        };
        let prepared = runtime.stage_spell_batch(&batch).unwrap();
        assert!(
            runtime
                .companion_snapshot(actor)
                .unwrap()
                .state
                .conditions
                .invisible_at(1000)
        );
        assert!(runtime.commit_spell_batch(prepared).unwrap().applied);
        assert!(
            !runtime
                .companion_snapshot(actor)
                .unwrap()
                .state
                .conditions
                .invisible_at(1000)
        );
        install(&mut runtime);
        let original = runtime.companion_snapshot(actor).unwrap();
        let replay = runtime.stage_spell_batch(&batch).unwrap();
        assert!(!runtime.commit_spell_batch(replay).unwrap().applied);
        assert_eq!(runtime.companion_snapshot(actor).unwrap(), original);
    }
    #[test]
    fn srx3_applied_creature_damage_clears_canonical_actor_invisibility_and_preserves_replay() {
        use super::super::runtime_actor_spell_types::{
            OwnerCombatBatch, OwnerCombatChange, OwnerCombatEffect, SpellOccurrenceBinding,
        };
        use {
            oteryn_gameplay_domain::domain::condition::ConditionValues,
            oteryn_gameplay_foundation::foundation::condition::{
                ApplicationFacts, ConditionDefinition, ConditionSourceKind,
            },
        };
        let (mut runtime, owner, session) = owner();
        let actor = runtime
            .create_companion(
                owner,
                session,
                "rat",
                MovementLocalPosition {
                    x: 1,
                    y: 0,
                    floor: 0,
                },
                None,
                None,
                0,
            )
            .unwrap();
        let root = oteryn_simulation_determinism::GameplayDecisionRoot::from_bytes([8; 32]);
        let invisible = ConditionDefinition::new(
            "source.monster.invisible",
            1,
            ConditionValues::Invisible {
                duration_ms: 200_000,
            },
        )
        .unwrap();
        let light = ConditionDefinition::new(
            "source.monster.light",
            1,
            ConditionValues::Light {
                level: 4,
                duration_ms: 200_000,
            },
        )
        .unwrap();
        let install = |runtime: &mut ChannelRuntimeV1, tag: u8, now: u64| {
            use super::super::runtime_actor_conditions::{
                ActorConditionTransition, ConditionSource,
            };
            let facts = ApplicationFacts {
                now,
                base_speed: 220,
                mana_shield_capacity: 0,
                target_reentry_protected: false,
                source_reentry_protected: false,
                target_is_player: false,
                decision_root: &root,
                occurrence: oteryn_simulation_determinism::DecisionOccurrenceId::from_bytes(
                    [tag; 16],
                ),
            };
            let now = oteryn_simulation_determinism::SemanticTimeMicros::from_micros(now);
            let plan = runtime
                .prepare_actor_condition(
                    actor,
                    None,
                    ActorConditionTransition::ApplyBatch {
                        definitions: &[invisible.clone(), light.clone()],
                        source: ConditionSource {
                            actor,
                            session: None,
                            kind: ConditionSourceKind::SelfUse,
                        },
                        immunities: &[],
                        facts,
                    },
                    now,
                )
                .unwrap();
            assert!(runtime.commit_actor_condition(&plan, now).unwrap());
        };
        install(&mut runtime, 1, 1_000);
        let batch = OwnerCombatBatch {
            caster: owner,
            attacker: oteryn_gameplay_foundation::foundation::CharacterId::decode(&id(5)).unwrap(),
            current_lease_generation: 1,
            command: oteryn_gameplay_foundation::foundation::CommandRef::new(
                session,
                oteryn_gameplay_foundation::foundation::CommandId::new(1).unwrap(),
            ),
            occurrence: SpellOccurrenceBinding {
                id: "source-monster-drain-health".into(),
                revisions: ["rules:1", "content:1", "world:1", "formula:1", "sim:1"]
                    .map(str::to_owned),
            },
            binding: b"source.monster.drainHealth.invisible".to_vec(),
            anchor: None,
            now_us: None,
            now_ms: 100,
            effects: vec![OwnerCombatEffect {
                target: actor,
                sub_ordinal: 0,
                change: OwnerCombatChange::Damage {
                    target_atom: "creature:rat".into(),
                    magnitude: 3,
                },
            }],
            deferred: None,
        };
        use super::super::runtime_actor_conditions::{ActorConditionTransition, ConditionSource};
        let pending_facts = ApplicationFacts {
            now: 2_000,
            base_speed: 220,
            mana_shield_capacity: 0,
            target_reentry_protected: false,
            source_reentry_protected: false,
            target_is_player: false,
            decision_root: &root,
            occurrence: oteryn_simulation_determinism::DecisionOccurrenceId::from_bytes([3; 16]),
        };
        let pending = runtime
            .prepare_actor_condition(
                actor,
                None,
                ActorConditionTransition::Apply {
                    definition: &invisible,
                    source: ConditionSource {
                        actor,
                        session: None,
                        kind: ConditionSourceKind::SelfUse,
                    },
                    immunities: &[],
                    facts: pending_facts,
                },
                oteryn_simulation_determinism::SemanticTimeMicros::from_micros(2_000),
            )
            .unwrap();
        let prepared = runtime.stage_spell_batch(&batch).unwrap();
        assert!(
            runtime
                .actor_conditions(actor, None)
                .unwrap()
                .invisible_at(1000)
        );
        assert!(runtime.commit_spell_batch(prepared).unwrap().applied);
        assert!(
            !runtime
                .actor_conditions(actor, None)
                .unwrap()
                .invisible_at(1000)
        );
        assert!(
            runtime
                .actor_conditions(actor, None)
                .unwrap()
                .get(oteryn_gameplay_domain::domain::condition::ConflictKey::Light)
                .is_some(),
            "incoming damage preserves unrelated canonical conditions"
        );
        assert!(
            runtime
                .commit_actor_condition(
                    &pending,
                    oteryn_simulation_determinism::SemanticTimeMicros::from_micros(2_000)
                )
                .is_err(),
            "an old condition plan cannot resurrect invisibility after damage"
        );
        install(&mut runtime, 2, 100_001);
        let original = runtime.actor_conditions(actor, None).unwrap().clone();
        let replay = runtime.stage_spell_batch(&batch).unwrap();
        assert!(!runtime.commit_spell_batch(replay).unwrap().applied);
        assert_eq!(runtime.actor_conditions(actor, None).unwrap(), &original);
    }
    mod native_birth {
        include!("runtime_actor_companion/tests/native_birth.rs");
    }
    mod soul_war_profile {
        include!("runtime_actor_companion/tests/soul_war_profile.rs");
    }
    mod source_death_phase {
        include!("runtime_actor_companion/tests/source_death_phase.rs");
    }
}
