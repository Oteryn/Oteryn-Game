use super::*;

#[path = "native_encounter_current.rs"]
mod current;

/// Immutable source-qualified admission description. It grants no scope or placement authority.
/// The source adapter binds exact child revision; current physical owner reads its active policy.
#[derive(Debug, Clone)]
pub struct NativeEncounterSpawnSpec {
    parent: Box<str>,
    child: Box<str>,
    child_revision: Box<str>,
    content: [u8; 32],
}

impl NativeEncounterSpawnSpec {
    pub fn qualified(
        parent: &str,
        child: &str,
        child_revision: &str,
        content: [u8; 32],
    ) -> Result<Self, CarrierError> {
        if content == [0; 32] {
            return Err(CarrierError::ContentPinWorldMismatch);
        }
        Ok(Self {
            parent: copy_native_summon_key(parent)?,
            child: copy_native_summon_key(child)?,
            child_revision: copy_native_summon_key(child_revision)?,
            content,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EncounterSpawnError {
    StaleOwner,
    MissingMap,
    RefusedMap,
    Native(CarrierError),
}

impl ChannelRuntimeV1 {
    /// Preflight a masterless taming subject under the installed current physical owner.
    /// The caller holds the Channel exclusively through its durable attempt and removal.
    pub fn check_mount_taming_subject(
        &self,
        actor: ExactActorRef,
        key: &str,
    ) -> Result<(), CarrierError> {
        self.check_quest_capture_subject(actor, key, false)
    }

    /// The same subject for a quest tool. With `summoned` it may serve a monster, because the
    /// source removes such a creature without asking for its master; a player's never qualifies.
    pub fn check_quest_capture_subject(
        &self,
        actor: ExactActorRef,
        key: &str,
        summoned: bool,
    ) -> Result<(), CarrierError> {
        self.owner_fence()?;
        if self.operator_spawn_id(actor).is_some()
            || !self.matches_live_creature_identity(actor, key.as_bytes())
            || (!summoned && self.native_summon_master(actor).is_some())
            || self
                .companion_snapshot(actor)
                .is_ok_and(|s| s.state.master.is_some())
            || self.carrier.native_summons.has_children(actor)
        {
            return Err(CarrierError::CreatureTargetMismatch);
        }
        self.assert_actor_spell_unreserved(actor)
    }

    /// Administrative removal through the existing carrier: no death, corpse, loot or XP.
    pub fn remove_mount_taming_subject(
        &mut self,
        actor: ExactActorRef,
        key: &str,
    ) -> Result<(), CarrierError> {
        self.remove_quest_capture_subject(actor, key, false)
    }

    /// Removes a subject of [`Self::check_quest_capture_subject`] and its link to a master.
    pub fn remove_quest_capture_subject(
        &mut self,
        actor: ExactActorRef,
        key: &str,
        summoned: bool,
    ) -> Result<(), CarrierError> {
        self.check_quest_capture_subject(actor, key, summoned)?;
        self.carrier.remove(&self.continuity, actor.0).map(|_| ())
    }

    /// Realize one domestic Horse Station actor during Channel boot. A
    /// one-shot source has no native home-spawn or automatic respawn entry.
    pub fn place_horse_station_boot_creature(
        &mut self,
        creature: &str,
        at: MovementLocalPosition,
        map_admits: impl FnOnce(&ChannelRuntimeV1, MovementLocalPosition) -> Option<bool>,
    ) -> Result<ExactActorRef, EncounterSpawnError> {
        use EncounterSpawnError as E;
        self.owner_fence().map_err(E::Native)?;
        if !HORSE_SPAWNS
            .as_ref()
            .is_ok_and(|data| data.keys.iter().any(|key| key == creature))
        {
            return Err(E::Native(CarrierError::InvalidSpawnDefinition));
        }
        let policy = self.companion_policy(creature).map_err(E::Native)?;
        self.admit_native_masterless_at(
            creature,
            policy.definition_revision.as_str(),
            self.content_pin().server_artifact_digest(),
            at,
            map_admits,
        )
    }

    /// Immediate masterless source spawn, through the same physical admission/position/policy
    /// owner as native creatures. No static respawn source, master, intrinsic link or reward override.
    /// Current map proof is independently resolved under this same exclusive owner turn.
    pub fn admit_native_encounter_masterless(
        &mut self,
        current: &oteryn_gameplay_foundation::foundation::ScopeRuntimeFence,
        stamp: oteryn_gameplay_foundation::foundation::RuntimeWorkStamp,
        parent: ExactActorRef,
        spec: &NativeEncounterSpawnSpec,
        at: MovementLocalPosition,
        map_admits: impl FnOnce(&ChannelRuntimeV1, MovementLocalPosition) -> Option<bool>,
    ) -> Result<ExactActorRef, EncounterSpawnError> {
        self.admit_native_encounter_masterless_bound(
            Some(current),
            stamp,
            parent,
            spec,
            at,
            map_admits,
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn admit_current_native_callback_masterless(
        &mut self,
        native: &oteryn_gameplay_content::content::native_gameplay::NativeGameplayState,
        stamp: oteryn_gameplay_foundation::foundation::RuntimeWorkStamp,
        parent: ExactActorRef,
        spec: &NativeEncounterSpawnSpec,
        source: &oteryn_gameplay_content::content::native_monster_callbacks::QualifiedNativeCallbackSpawn,
        requested_center: MovementLocalPosition,
        at: MovementLocalPosition,
        map_admits: impl FnOnce(&ChannelRuntimeV1, MovementLocalPosition) -> Option<bool>,
    ) -> Result<ExactActorRef, EncounterSpawnError> {
        self.admit_native_encounter_masterless_bound(
            None,
            stamp,
            parent,
            spec,
            at,
            map_admits,
            Some((native, source, requested_center)),
        )
    }
    #[allow(clippy::too_many_arguments)]
    pub fn admit_native_callback_masterless(
        &mut self,
        native: &oteryn_gameplay_content::content::native_gameplay::NativeGameplayState,
        current: &oteryn_gameplay_foundation::foundation::ScopeRuntimeFence,
        stamp: oteryn_gameplay_foundation::foundation::RuntimeWorkStamp,
        parent: ExactActorRef,
        spec: &NativeEncounterSpawnSpec,
        source: &oteryn_gameplay_content::content::native_monster_callbacks::QualifiedNativeCallbackSpawn,
        requested_center: MovementLocalPosition,
        at: MovementLocalPosition,
        map_admits: impl FnOnce(&ChannelRuntimeV1, MovementLocalPosition) -> Option<bool>,
    ) -> Result<ExactActorRef, EncounterSpawnError> {
        self.admit_native_encounter_masterless_bound(
            Some(current),
            stamp,
            parent,
            spec,
            at,
            map_admits,
            Some((native, source, requested_center)),
        )
    }
    #[allow(clippy::too_many_arguments)]
    fn admit_native_encounter_masterless_bound(
        &mut self,
        current: Option<&oteryn_gameplay_foundation::foundation::ScopeRuntimeFence>,
        stamp: oteryn_gameplay_foundation::foundation::RuntimeWorkStamp,
        parent: ExactActorRef,
        spec: &NativeEncounterSpawnSpec,
        at: MovementLocalPosition,
        map_admits: impl FnOnce(&ChannelRuntimeV1, MovementLocalPosition) -> Option<bool>,
        source: Option<(
            &oteryn_gameplay_content::content::native_gameplay::NativeGameplayState,
            &oteryn_gameplay_content::content::native_monster_callbacks::QualifiedNativeCallbackSpawn,
            MovementLocalPosition,
        )>,
    ) -> Result<ExactActorRef, EncounterSpawnError> {
        use EncounterSpawnError as E;
        let b = self.binding();
        let valid = match current {
            Some(current) => {
                current.is_current_for_scope(b.runtime_scope(), b.scope_generation())
                    && current.accepts_stamp(stamp)
            }
            None => self.owner_fence().is_ok_and(|current| {
                current.is_current_for_scope(b.runtime_scope(), b.scope_generation())
                    && current.accepts_stamp(stamp)
            }),
        };
        if !valid {
            return Err(E::StaleOwner);
        }
        if spec.content != self.content.server_artifact_digest()
            || !self.matches_live_creature_identity(parent, spec.parent.as_bytes())
        {
            return Err(E::Native(CarrierError::CreatureTargetMismatch));
        }
        let occupied_allowed = if let Some((native, source, requested_center)) = source {
            self.validate_native_callback_spawn_source(native, parent, source)
                .map_err(E::Native)?;
            if spec.parent.as_ref() != source.parent().key
                || spec.child.as_ref() != source.child().key
                || spec.child_revision.as_ref() != source.child().revision
                || spec.content != source.source_digest()
            {
                return Err(E::Native(CarrierError::CreatureTargetMismatch));
            }
            // Source force bypasses queryAdd only at the original, existing
            // center (whose existence the current Map closure proves).
            if source.forced() && at == requested_center {
                true
            } else {
                if !self
                    .current_native_source_occupancy(native, &source.child().key, at, None)
                    .map_err(E::Native)?
                    .admits_occupants
                {
                    return Err(E::Native(CarrierError::CapacityExceeded));
                }
                true
            }
        } else {
            false
        };
        self.admit_native_masterless_with_placement(
            &spec.child,
            &spec.child_revision,
            spec.content,
            at,
            occupied_allowed,
            map_admits,
        )
    }

    /// Shared physical admission for source encounters and channel-owned raids.
    /// Each caller has proved its current owner before entering this helper.
    pub(super) fn admit_native_masterless_at(
        &mut self,
        creature: &str,
        revision: &str,
        content: [u8; 32],
        at: MovementLocalPosition,
        map_admits: impl FnOnce(&ChannelRuntimeV1, MovementLocalPosition) -> Option<bool>,
    ) -> Result<ExactActorRef, EncounterSpawnError> {
        self.admit_native_masterless_with_placement(
            creature, revision, content, at, false, map_admits,
        )
    }

    /// Only source-specific adapters supply the internal occupancy approval:
    /// an authorized forced center or freshly checked normal pushable occupants.
    /// Independent map, content and current-owner proofs remain required.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn admit_native_masterless_with_placement(
        &mut self,
        creature: &str,
        revision: &str,
        content: [u8; 32],
        at: MovementLocalPosition,
        source_occupied_allowed: bool,
        map_admits: impl FnOnce(&ChannelRuntimeV1, MovementLocalPosition) -> Option<bool>,
    ) -> Result<ExactActorRef, EncounterSpawnError> {
        use EncounterSpawnError as E;
        if content != self.content_pin().server_artifact_digest() {
            return Err(E::Native(CarrierError::ContentPinWorldMismatch));
        }
        // This reads the active loader-installed qualified table. A matching display name
        // cannot substitute for the exact child definition or revision.
        let policy = self.companion_policy(creature).map_err(E::Native)?;
        if policy.definition_key.as_str() != creature
            || policy.definition_revision.as_str() != revision
        {
            return Err(E::Native(CarrierError::CreatureTargetMismatch));
        }
        match map_admits(self, at) {
            None => return Err(E::MissingMap),
            Some(false) => return Err(E::RefusedMap),
            Some(true) => {}
        }
        // `CREATUREAI0-RL-04` (Codex 4242954089), as for native summons: it replaces the D57
        // envelope of 64 live creatures.
        if self.carrier.occupied_or_operator_reserved()
            >= CREATUREAI0_CREATURE_ACTORS_PER_CHANNEL_MAX
            || (!source_occupied_allowed && !self.native_summon_cell_free(at))
        {
            return Err(E::Native(CarrierError::CapacityExceeded));
        }
        let context = self.pinned_position_context();
        self.carrier
            .validate_position_context(context)
            .map_err(E::Native)?;
        // Existing carrier compare-commit behavior: either all physical fields are installed,
        // or every modified slot/free-list field is restored before returning a rejection.
        // Admission, position and policy touch only the selected free slot. Retain that
        // slot, not a copy of the whole Channel for every creature in a raid wave.
        let free_before = self.carrier.free_head;
        let selected = free_before.ok_or(E::Native(CarrierError::CapacityExceeded))?;
        let index = usize::try_from(selected)
            .map_err(|_| E::Native(CarrierError::CapacityArithmeticOverflow))?;
        let slot_before = self
            .carrier
            .slots
            .get(index)
            .filter(|slot| matches!(slot, Slot::VacantReusable { .. }))
            .ok_or(E::Native(CarrierError::InvalidSpawnDefinition))?
            .clone();
        let result = (|| {
            let actor = self.carrier.admit_creature(
                &self.continuity,
                ActorState(0),
                creature,
                policy.maximum_health,
            )?;
            self.carrier.initialize_position(
                &self.continuity,
                actor,
                context,
                LocalPosition {
                    x: at.x,
                    y: at.y,
                    floor: at.floor,
                },
            )?;
            let actor = ExactActorRef(actor);
            self.install_creature_policy(actor, creature)?;
            Ok(actor)
        })();
        if result.is_err() {
            self.carrier.slots[index] = slot_before;
            self.carrier.free_head = free_before;
            self.carrier.unindex_occupied(selected);
        }
        result.map_err(E::Native)
    }
    /// Source callback administrative removal: no lethal mint, corpse, loot or XP handoff.
    /// Exact occupied generation + source policy are current; immutable source pins are not grants.
    pub fn remove_native_encounter_subject(
        &mut self,
        current: &oteryn_gameplay_foundation::foundation::ScopeRuntimeFence,
        stamp: oteryn_gameplay_foundation::foundation::RuntimeWorkStamp,
        actor: ExactActorRef,
        expected_key: &str,
        expected_content: [u8; 32],
    ) -> Result<(), CarrierError> {
        let b = self.binding();
        if !current.is_current_for_scope(b.runtime_scope(), b.scope_generation())
            || !current.accepts_stamp(stamp)
        {
            return Err(CarrierError::WrongScope);
        }
        self.remove_native_masterless_subject(actor, expected_key, expected_content)
    }

    pub(super) fn native_masterless_subject_index(
        &self,
        actor: ExactActorRef,
        expected_key: &str,
        expected_content: [u8; 32],
        death: bool,
    ) -> Result<usize, CarrierError> {
        if self.content_pin().server_artifact_digest() != expected_content
            || (!death && !self.matches_live_creature_identity(actor, expected_key.as_bytes()))
        {
            return Err(CarrierError::CreatureTargetMismatch);
        }
        let index = self
            .carrier
            .validate_summon_actor(&self.continuity, actor)?;
        if death
            && !matches!(&self.carrier.slots[index], Slot::CreatureOccupied { health: 0, target_identity, .. }
            if target_identity.as_ref() == expected_key.as_bytes())
        {
            return Err(CarrierError::CreatureTargetMismatch);
        }
        Ok(index)
    }

    pub(super) fn preflight_native_masterless_removal(
        &self,
        actor: ExactActorRef,
        expected_key: &str,
        expected_content: [u8; 32],
    ) -> Result<usize, CarrierError> {
        self.preflight_native_masterless_removal_with_liveness(
            actor,
            expected_key,
            expected_content,
            false,
        )
    }

    pub(super) fn preflight_native_masterless_removal_with_liveness(
        &self,
        actor: ExactActorRef,
        expected_key: &str,
        expected_content: [u8; 32],
        death: bool,
    ) -> Result<usize, CarrierError> {
        let index =
            self.native_masterless_subject_index(actor, expected_key, expected_content, death)?;
        self.carrier.assert_slot_spell_unreserved(index)?;
        // Existing removal cascades intrinsic children. Preflight every fallible current-slot
        // check before entering it; no mutation can occur between checks in this owner turn.
        let mut count = 0;
        for link in self.carrier.native_summons.children(actor) {
            count += 1;
            if count > 16 {
                return Err(CarrierError::CapacityExceeded);
            }
            let child = self
                .carrier
                .validate_summon_actor(&self.continuity, link.child)?;
            self.carrier.assert_slot_spell_unreserved(child)?;
            if self.carrier.native_summons.has_children(link.child) {
                return Err(CarrierError::CreatureTargetMismatch);
            }
        }
        Ok(index)
    }

    pub(super) fn remove_native_masterless_subject(
        &mut self,
        actor: ExactActorRef,
        expected_key: &str,
        expected_content: [u8; 32],
    ) -> Result<(), CarrierError> {
        self.preflight_native_masterless_removal(actor, expected_key, expected_content)?;
        self.carrier.remove(&self.continuity, actor.0).map(|_| ())
    }
    pub(super) fn remove_native_raid_body_subject(
        &mut self,
        actor: ExactActorRef,
        key: &str,
        content: [u8; 32],
        death: bool,
    ) -> Result<(), CarrierError> {
        self.preflight_native_masterless_removal_with_liveness(actor, key, content, death)?;
        self.carrier.remove(&self.continuity, actor.0).map(|_| ())
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct HorseSpawns {
    keys: Vec<String>,
}

static HORSE_SPAWNS: std::sync::LazyLock<Result<HorseSpawns, serde_json::Error>> =
    std::sync::LazyLock::new(|| {
        serde_json::from_str(include_str!(
            "../../../../../content/creatures/horse-spawns.json"
        ))
    });

#[test]
fn horse_spawns_loads() -> Result<(), &'static serde_json::Error> {
    let data = HORSE_SPAWNS.as_ref()?;
    assert!(!data.keys.is_empty());
    assert!(data.keys.iter().all(|key| !key.is_empty()));
    Ok(())
}
