//! Private phases for staging one atomic spell successor on cloned slots.

use super::*;

struct EffectStaging {
    next: ChannelActorCarrier,
    touched: Vec<usize>,
    player_effects: Vec<OwnerCombatEffect>,
    effect_receipts: Vec<EffectReceipt>,
    mirror: MirrorBatchDelta,
    cloak_blood: Vec<super::super::soul_war_native_health_events::CommittedCloakBloodEvent>,
}

impl ChannelRuntimeV1 {
    #[allow(
        clippy::expect_used,
        reason = "post-validation commit invariant; a fallible exit here would leave a partial owner write"
    )]
    pub(super) fn stage_spell_successor(
        &self,
        batch: &OwnerCombatBatch,
        caster_index: usize,
        binding: &[u8],
        key: BatchReplayKey,
        caster_state: &ActorCombatState,
    ) -> Result<StagedSpellBatch, Error> {
        // Only data is cloned. The original independently current continuity is borrowed by
        // every carrier operation below; no namespace grant/capability is cloned or reissued.
        let mut next = self.carrier.clone();
        state_mut(&mut next.slots[caster_index])?.pending_owner = None;
        let touched = vec![caster_index];
        let mut player_effects = Vec::new();
        let mut effect_receipts = Vec::new();
        player_effects
            .try_reserve(batch.effects.len())
            .map_err(|_| Error::AllocationFailed)?;
        effect_receipts
            .try_reserve(batch.effects.len())
            .map_err(|_| Error::AllocationFailed)?;
        let mut staging = EffectStaging {
            next,
            touched,
            player_effects,
            effect_receipts,
            mirror: MirrorBatchDelta::default(),
            cloak_blood: Vec::new(),
        };
        self.stage_spell_effects(batch, binding, batch.deferred.is_some(), &mut staging)?;
        let EffectStaging {
            mut next,
            mut touched,
            player_effects,
            effect_receipts,
            mut mirror,
            cloak_blood,
        } = staging;
        let receipt = CombatBatchReceipt {
            applied: true,
            caster: batch.caster,
            command: batch.command,
            effects: effect_receipts,
        };
        let updated_caster = state_mut(&mut next.slots[caster_index])?;
        let records = updated_caster.replay_records_mut(key);
        records
            .try_reserve(1)
            .map_err(|_| Error::AllocationFailed)?;
        if records.len() >= MAX_COMMAND_RECEIPTS {
            records.remove(0);
        }
        records.push(BatchRecord {
            character: batch.attacker,
            lease: batch.current_lease_generation,
            command: batch.command,
            key,
            original_batch: batch.clone(),
            charm_children: None,
            receipt: receipt.clone(),
        });
        match key {
            BatchReplayKey::Spell(_) => {
                let last = batch.effects.last().map_or(0, |e| e.sub_ordinal);
                let mark = (
                    batch.attacker,
                    batch.current_lease_generation,
                    batch.command.game_session_id(),
                    batch.command.command_id().get(),
                    last,
                );
                if updated_caster
                    .high_water
                    .is_none_or(|old| (mark.1, mark.3, mark.4) > (old.1, old.3, old.4))
                {
                    updated_caster.high_water = Some(mark);
                }
            }
            BatchReplayKey::PvpSwing { ordinal, target } => {
                // Keep every target of the latest swing even after a matching receipt ages out.
                let progress =
                    updated_caster
                        .pvp_swing_progress
                        .get_or_insert_with(|| PvpSwingProgress {
                            lease: batch.current_lease_generation,
                            command: batch.command,
                            ordinal,
                            targets: Vec::new(),
                        });
                if (progress.lease, progress.command, progress.ordinal)
                    != (batch.current_lease_generation, batch.command, ordinal)
                {
                    progress.lease = batch.current_lease_generation;
                    progress.command = batch.command;
                    progress.ordinal = ordinal;
                    progress.targets.clear();
                }
                if progress.targets.len() >= MAX_EFFECTS {
                    return Err(Error::TooManyEffects);
                }
                progress
                    .targets
                    .try_reserve(1)
                    .map_err(|_| Error::AllocationFailed)?;
                progress.targets.push(target);
            }
        }
        if let Some(authority) = &batch.deferred {
            updated_caster.deferred_high_water = authority.admission_sequence();
        }
        mirror.finish(&next)?;
        touched.sort_unstable();
        let originals = touched
            .iter()
            .map(|i| (*i, self.carrier.slots[*i].clone()))
            .collect();
        let mut replacements = touched
            .iter()
            .map(|i| {
                let mut slot = next.slots[*i].clone();
                if !matches!(slot, Slot::VacantReusable { .. }) {
                    state_mut(&mut slot)
                        .expect("qualified touched actor")
                        .pending_owner = None;
                }
                (*i, slot)
            })
            .collect();
        mirror.add_spare_replacements(&next, &mut replacements)?;
        let mut native_deaths = Vec::new();
        for notice in &next.native_deaths {
            if !self.carrier.native_deaths.contains(notice) {
                native_deaths
                    .try_reserve(1)
                    .map_err(|_| Error::AllocationFailed)?;
                native_deaths.push(notice.clone());
            }
        }
        Ok(StagedSpellBatch {
            reservation: caster_state.pending_owner.clone(),
            batch: batch.clone(),
            key,
            originals,
            replacements,
            companion_touch_indices: vec![],
            mirror,
            cloak_blood,
            native_deaths,
            relocation: None,
            player_preflight_bound: player_effects.is_empty()
                && batch.anchor.is_none()
                && !batch.effects.is_empty(),
            player_effects,
            receipt,
        })
    }

    fn stage_spell_effects(
        &self,
        batch: &OwnerCombatBatch,
        binding: &[u8],
        deferred: bool,
        staging: &mut EffectStaging,
    ) -> Result<(), Error> {
        let EffectStaging {
            next,
            touched,
            player_effects,
            effect_receipts,
            mirror,
            cloak_blood,
        } = staging;
        let digest: [u8; 32] = Sha256::digest(binding).into();
        for effect in &batch.effects {
            if mirror.retired(effect.target) {
                effect_receipts.push(EffectReceipt {
                    target: effect.target,
                    sub_ordinal: effect.sub_ordinal,
                    health: None,
                });
                continue;
            }
            // W17: the Channel-local Drome room has the same combat isolation as an
            // Instance. Qualified familiars inherit their exact current master's room.
            if self.is_tibiadrome(batch.caster) != self.is_tibiadrome(effect.target) {
                return Err(Error::InvalidBatch);
            }
            let index = self
                .carrier
                .validate_ref(&self.continuity, effect.target.0)?;
            if !matches!(&self.carrier.slots[index],Slot::Occupied{generation,..}|Slot::CreatureOccupied{generation,..}
                if *generation==effect.target.0.actor_local_generation.0)
            {
                return Err(Error::Owner(
                    oteryn_gameplay_domain::domain::carrier_values::CarrierError::StaleActorGeneration,
                ));
            }
            if state(&self.carrier.slots[index])?.pending_source.is_some() {
                return Err(Error::SnapshotChanged);
            }
            if state(&self.carrier.slots[index])?
                .pending_owner
                .as_ref()
                .is_some_and(|r| !r.matches(batch, binding))
            {
                return Err(Error::SnapshotChanged);
            }
            // Only the data clone loses its matched own reservation. The actual
            // original remains sealed while raw commit validates this proposed successor.
            state_mut(&mut next.slots[index])?.pending_owner = None;
            if !touched.contains(&index) {
                touched.push(index);
            }
            let hook_members = next
                .encounter_hooks
                .as_ref()
                .and_then(|hooks| hooks.linked_members(effect.target));
            let linked = self
                .carrier
                .linked_encounter_roster(effect.target)
                .or_else(|| hook_members.as_ref().map(|members| members.as_slice()));
            if matches!(
                effect.change,
                OwnerCombatChange::Damage { .. }
                    | OwnerCombatChange::DamageWithHealing { .. }
                    | OwnerCombatChange::Heal { .. }
            ) && let Some(members) = linked
            {
                // A previous effect in this same cast can have killed the whole pool.
                // Its linked lethal remains staged while later shard targets do no work.
                if matches!(next.slots[index], Slot::CreatureOccupied { health: 0, .. })
                    && matches!(
                        self.carrier.slots[index],
                        Slot::CreatureOccupied { health: 1.., .. }
                    )
                {
                    effect_receipts.push(EffectReceipt {
                        target: effect.target,
                        sub_ordinal: effect.sub_ordinal,
                        health: None,
                    });
                    continue;
                }
                for &actor in members.iter().filter(|actor| **actor != effect.target) {
                    let sibling = self.carrier.validate_ref(&self.continuity, actor.0)?;
                    let original = state(&self.carrier.slots[sibling])?;
                    if original.pending_source.is_some()
                        || original
                            .pending_owner
                            .as_ref()
                            .is_some_and(|r| !r.matches(batch, binding))
                    {
                        return Err(Error::SnapshotChanged);
                    }
                    state_mut(&mut next.slots[sibling])?.pending_owner = None;
                    if !touched.contains(&sibling) {
                        touched.push(sibling);
                    }
                }
            }
            let mut health_receipt = None;
            let primary = match effect.change {
                // Lua receives signed original components, before absolute
                // values and the final HP clamp (Crystal game.cpp:7934-7948).
                OwnerCombatChange::Damage { magnitude, .. } => {
                    magnitude.checked_neg().ok_or(Error::InvalidMagnitude)?
                }
                OwnerCombatChange::Heal { magnitude, .. } => magnitude,
                // Crystal game.cpp:7400-7401 sends absorbed healing through
                // combatChangeHealth(nullptr, ...): it has no attacker and no
                // health-change event. Only actual residual Player loss may
                // qualify the narrowly accepted Q6a hit rule.
                OwnerCombatChange::DamageWithHealing { damage, .. } => {
                    damage.checked_neg().ok_or(Error::InvalidMagnitude)?
                }
                _ => 0,
            };
            if primary != 0 && matches!(next.slots[index], Slot::CreatureOccupied { .. }) {
                let source = self.carrier.soul_war_health_context(
                    &self.continuity,
                    Some(batch.caster),
                    Some(batch.command),
                    Some(batch.now_ms),
                    super::super::soul_war_player_source::SoulWarPlayerSourceOrigin::Combat,
                    &self.content,
                )?;
                let occurrence = Sha256::new()
                    .chain_update(b"oteryn:cloak-health-event:v1")
                    .chain_update(digest)
                    .chain_update(effect.sub_ordinal.to_be_bytes())
                    .chain_update(effect.target.placement_identity())
                    .finalize()
                    .into();
                if let Some(event) = self.carrier.stage_cloak_blood_event(
                    &self.continuity,
                    &self.content,
                    effect.target,
                    &source,
                    primary,
                    0,
                    occurrence,
                )? {
                    cloak_blood
                        .try_reserve(1)
                        .map_err(|_| Error::AllocationFailed)?;
                    cloak_blood.push(event);
                }
            }
            if let Some(result) = mirror.try_stage(self, batch, effect, next, &digest)? {
                effect_receipts.push(EffectReceipt {
                    target: effect.target,
                    sub_ordinal: effect.sub_ordinal,
                    health: Some(result),
                });
                continue;
            }
            if matches!(next.slots[index], Slot::Occupied { .. }) {
                if usize::from(effect.sub_ordinal) >= MAX_EFFECTS {
                    return Err(Error::InvalidBatch);
                }
                let Slot::Occupied {
                    game_session_id: Some(_),
                    committed: true,
                    ..
                } = &next.slots[index]
                else {
                    return Err(Error::InvalidBatch);
                };
                if matches!(effect.change, OwnerCombatChange::MonsterAi(_)) {
                    return Err(Error::InvalidCondition);
                }
                player_effects.push(effect.clone());
            } else {
                health_receipt = self
                    .stage_creature_effect(batch, effect, index, next, &digest, deferred, linked)?;
                if matches!(effect.change, OwnerCombatChange::Heal { .. })
                    && let Some(result) = health_receipt
                    && let Some(members) = linked
                {
                    self.stage_linked_spell_heal(
                        next,
                        members,
                        effect.target,
                        result.health_before,
                        result.health_after,
                    )?;
                }
            }
            effect_receipts.push(EffectReceipt {
                target: effect.target,
                sub_ordinal: effect.sub_ordinal,
                health: health_receipt,
            });
        }
        // Apply the heal's dispel after staged condition replacements so they
        // cannot restore the condition from a pre-heal snapshot.
        let now = batch
            .now_us
            .map_or(batch.now_ms.saturating_mul(1000), |now| now.get());
        for (effect, receipt) in batch.effects.iter().zip(effect_receipts) {
            if matches!(effect.change, OwnerCombatChange::Heal { .. })
                && receipt.health.is_some_and(|health| health.applied)
                && !mirror.retired(effect.target)
            {
                let index = next.validate_ref(&self.continuity, effect.target.0)?;
                if matches!(&next.slots[index], Slot::CreatureOccupied { generation, health: 1.., .. }
                    if *generation == effect.target.0.actor_local_generation.0)
                {
                    Self::stage_creature_paralysis_dispel(&mut next.slots[index], now, false)?;
                }
            }
        }
        Ok(())
    }

    fn stage_linked_spell_heal(
        &self,
        next: &mut ChannelActorCarrier,
        members: &[ExactActorRef],
        target: ExactActorRef,
        before: i64,
        after: i64,
    ) -> Result<(), Error> {
        for &actor in members.iter().filter(|actor| **actor != target) {
            let sibling = next.validate_ref(&self.continuity, actor.0)?;
            let Slot::CreatureOccupied {
                generation,
                health,
                spell_combat,
                ..
            } = &mut next.slots[sibling]
            else {
                return Err(Error::InvalidBatch);
            };
            if *generation != actor.actor_local_generation()
                || *health != before
                || spell_combat.maximum_health < after
            {
                return Err(Error::SnapshotChanged);
            }
            *health = after;
        }
        Ok(())
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "explicit spell and linked roster inputs"
    )]
    fn stage_creature_effect(
        &self,
        batch: &OwnerCombatBatch,
        effect: &OwnerCombatEffect,
        index: usize,
        next: &mut ChannelActorCarrier,
        digest: &[u8; 32],
        deferred: bool,
        linked: Option<&[ExactActorRef]>,
    ) -> Result<Option<OwnerDamageResult>, Error> {
        let mut health_receipt = None;
        let health_source = || {
            self.carrier.soul_war_health_context(
                &self.continuity,
                Some(batch.caster),
                Some(batch.command),
                Some(batch.now_ms),
                super::super::soul_war_player_source::SoulWarPlayerSourceOrigin::Combat,
                &self.content,
            )
        };
        match &effect.change {
            OwnerCombatChange::CompanionMaster(assignment) => {
                if assignment.actor() != effect.target
                    || assignment.owner() != batch.caster
                    || assignment.session() != batch.command.game_session_id()
                    || batch.deferred.is_some()
                {
                    return Err(Error::InvalidCondition);
                }
                self.validate_companion_assignment(assignment)?;
                let Slot::CreatureOccupied {
                    companion: Some(companion),
                    ..
                } = &mut next.slots[index]
                else {
                    return Err(Error::InvalidCondition);
                };
                companion.master = Some(super::runtime_actor_companion::CompanionMaster {
                    actor: assignment.owner(),
                    session: assignment.session(),
                });
            }
            OwnerCombatChange::CompanionConditions(update) => {
                if update.expected.actor != effect.target {
                    return Err(Error::InvalidCondition);
                }
                self.validate_companion_snapshot(&update.expected)?;
                let before = &update.expected.state;
                let after = &update.next;
                if before.policy != after.policy
                    || before.master != after.master
                    || before.creation_speed_delta != after.creation_speed_delta
                    || before.outfit_look_type != after.outfit_look_type
                    || before.object_look_type != after.object_look_type
                    || before.expires_at_unix != after.expires_at_unix
                    || before.lifecycle_epoch != after.lifecycle_epoch
                    || before.party_protection != after.party_protection
                    || before.created_at_us != after.created_at_us
                    || before.familiar_defense != after.familiar_defense
                {
                    return Err(Error::InvalidCondition);
                }
                let Slot::CreatureOccupied {
                    companion: Some(companion),
                    ..
                } = &mut next.slots[index]
                else {
                    return Err(Error::InvalidCondition);
                };
                companion.conditions = after.conditions.clone();
            }
            OwnerCombatChange::Damage {
                target_atom,
                magnitude,
            } => {
                if *magnitude == 0 && deferred {
                    // A qualified immune chain hit still consumes its timer phase, but
                    // grants no HP change, contributor entry, Leech or charm hit hook.
                    let Slot::CreatureOccupied {
                        target_identity,
                        health,
                        ..
                    } = &next.slots[index]
                    else {
                        return Err(Error::Owner(oteryn_gameplay_domain::domain::carrier_values::CarrierError::NotCreature));
                    };
                    if target_identity.as_ref() != target_atom.as_bytes() {
                        return Err(Error::Owner(oteryn_gameplay_domain::domain::carrier_values::CarrierError::CreatureTargetMismatch));
                    }
                    if *health <= 0 {
                        return Err(Error::Owner(oteryn_gameplay_domain::domain::carrier_values::CarrierError::CreatureNotActionable));
                    }
                    health_receipt = Some(OwnerDamageResult {
                        applied: false,
                        health_before: *health,
                        health_after: *health,
                    });
                } else {
                    let source = health_source()?;
                    let (origin_sub_ordinal, origin_limit) =
                        if usize::from(effect.sub_ordinal) >= MAX_EFFECTS {
                            // Receipt ordinals stay in the original child range. Only the
                            // private creature-damage replay key separates admitted phases.
                            let phase = batch
                                .deferred
                                .as_ref()
                                .map_or(0, |authority| usize::from(authority.phase_ordinal()));
                            let origin = phase
                                .checked_add(1)
                                .and_then(|phase| phase.checked_mul(MAX_EFFECTS))
                                .and_then(|base| {
                                    base.checked_add(usize::from(effect.sub_ordinal) - MAX_EFFECTS)
                                })
                                .and_then(|origin| u16::try_from(origin).ok())
                                .filter(|origin| *origin < u16::MAX)
                                .ok_or(Error::TooManyEffects)?;
                            (origin, u16::MAX)
                        } else {
                            (effect.sub_ordinal, MAX_EFFECTS as u16)
                        };
                    let mut hit_binding = digest.to_vec();
                    hit_binding.extend_from_slice(&effect.sub_ordinal.to_be_bytes());
                    health_receipt = Some(next.commit_creature_damage_inner_limited_source(
                        &self.continuity,
                        effect.target.0,
                        OwnerDamageCommand {
                            target: target_atom.as_bytes(),
                            occurrence: &[],
                            binding: &hit_binding,
                            damage: *magnitude,
                        },
                        Some(AttackerCommand::new(
                            batch.attacker,
                            batch.current_lease_generation,
                            batch.command,
                            origin_sub_ordinal,
                        )),
                        false,
                        Some(origin_limit),
                        deferred,
                        Some(batch.now_ms),
                        Some(&source),
                        batch.now_us.map(|value| value.get()),
                    )?);
                }
            }
            OwnerCombatChange::DamageWithHealing {
                target_atom,
                damage,
                healing,
            } => {
                let source = health_source()?;
                if *damage < 0 || *healing <= 0 {
                    return Err(Error::InvalidMagnitude);
                }
                let before_health;
                let healed_health;
                {
                    let Slot::CreatureOccupied {
                        target_identity,
                        health,
                        spell_combat,
                        ..
                    } = &mut next.slots[index]
                    else {
                        return Err(Error::InvalidBatch);
                    };
                    if target_identity.as_ref() != target_atom.as_bytes() {
                        return Err(Error::Owner(oteryn_gameplay_domain::domain::carrier_values::CarrierError::CreatureTargetMismatch));
                    }
                    if *health <= 0 || spell_combat.maximum_health <= 0 {
                        return Err(Error::Owner(oteryn_gameplay_domain::domain::carrier_values::CarrierError::CreatureNotActionable));
                    }
                    // The absorbed-heal component has a NULL attacker. The
                    // positive residual below owns the sole Player health event.
                    before_health = *health;
                    healed_health = health
                        .saturating_add(*healing)
                        .min(spell_combat.maximum_health);
                    *health = healed_health;
                }
                if let Some(members) = linked {
                    self.stage_linked_spell_heal(
                        next,
                        members,
                        effect.target,
                        before_health,
                        healed_health,
                    )?;
                }
                if *damage > 0 {
                    let mut hit_binding = digest.to_vec();
                    hit_binding.extend_from_slice(&effect.sub_ordinal.to_be_bytes());
                    next.commit_creature_damage_inner_limited_source(
                        &self.continuity,
                        effect.target.0,
                        OwnerDamageCommand {
                            target: target_atom.as_bytes(),
                            occurrence: &[],
                            binding: &hit_binding,
                            damage: *damage,
                        },
                        Some(AttackerCommand::new(
                            batch.attacker,
                            batch.current_lease_generation,
                            batch.command,
                            effect.sub_ordinal,
                        )),
                        false,
                        Some(MAX_EFFECTS as u16),
                        deferred,
                        Some(batch.now_ms),
                        Some(&source),
                        batch.now_us.map(|value| value.get()),
                    )?;
                }
                let Slot::CreatureOccupied { health, .. } = &next.slots[index] else {
                    return Err(Error::InvalidBatch);
                };
                health_receipt = Some(OwnerDamageResult {
                    applied: true,
                    health_before: before_health,
                    health_after: *health,
                });
            }
            OwnerCombatChange::Heal {
                target_atom,
                magnitude,
            } => {
                let source = health_source()?;
                let Slot::CreatureOccupied {
                    target_identity,
                    health,
                    spell_combat,
                    companion,
                    ..
                } = &mut next.slots[index]
                else {
                    return Err(Error::InvalidBatch);
                };
                if target_identity.as_ref() != target_atom.as_bytes() {
                    return Err(Error::Owner(oteryn_gameplay_domain::domain::carrier_values::CarrierError::CreatureTargetMismatch));
                }
                if *magnitude <= 0 {
                    return Err(Error::InvalidMagnitude);
                }
                if *health <= 0 || spell_combat.maximum_health <= 0 {
                    return Err(Error::Owner(oteryn_gameplay_domain::domain::carrier_values::CarrierError::CreatureNotActionable));
                }
                if let Some(companion) = companion.as_ref() {
                    spell_combat.stage_hatred_incoming_health(&companion.policy, &source)?;
                }
                let before = *health;
                *health = before
                    .saturating_add(*magnitude)
                    .min(spell_combat.maximum_health);
                health_receipt = Some(OwnerDamageResult {
                    applied: true,
                    health_before: before,
                    health_after: *health,
                });
            }
            OwnerCombatChange::MonsterAi(ai) => {
                if !matches!(
                    next.slots[index],
                    Slot::CreatureOccupied { health: 1.., .. }
                ) {
                    return Err(Error::Owner(oteryn_gameplay_domain::domain::carrier_values::CarrierError::CreatureNotActionable));
                }
                if ai.forced_distance.is_none() && ai.challenged_to.is_none() {
                    return Err(Error::InvalidCondition);
                }
                if ai
                    .forced_distance
                    .is_some_and(|(_, expires)| expires <= batch.now_ms)
                {
                    return Err(Error::InvalidCondition);
                }
                if let Some((challenged, expires)) = ai.challenged_to {
                    self.carrier.validate_ref(&self.continuity, challenged.0)?;
                    if expires <= batch.now_ms {
                        return Err(Error::InvalidCondition);
                    }
                }
                let current = state_mut(&mut next.slots[index])?;
                let mut merged = current.monster_ai.clone().unwrap_or(MonsterAiState {
                    forced_distance: None,
                    challenged_to: None,
                });
                if ai.forced_distance.is_some() {
                    merged.forced_distance = ai.forced_distance;
                }
                if ai.challenged_to.is_some() {
                    merged.challenged_to = ai.challenged_to;
                }
                current.monster_ai = Some(merged);
            }
            OwnerCombatChange::DispelParalysis => {
                let now = batch
                    .now_us
                    .map_or(batch.now_ms.saturating_mul(1000), |now| now.get());
                Self::stage_creature_paralysis_dispel(&mut next.slots[index], now, true)?;
            }
            _ => return Err(Error::InvalidCondition),
        }
        Ok(health_receipt)
    }

    fn stage_creature_paralysis_dispel(
        slot: &mut Slot,
        now: u64,
        explicit: bool,
    ) -> Result<(), Error> {
        use oteryn_gameplay_domain::domain::condition::{ConditionType, ConflictKey};

        let Slot::CreatureOccupied {
            committed,
            companion,
            spell_combat,
            ..
        } = slot
        else {
            return Err(Error::InvalidCondition);
        };
        if explicit || committed.conditions.has_type(ConditionType::Paralysis) {
            committed
                .conditions
                .remove_type_at(ConditionType::Paralysis, now)?;
        }
        if let Some(companion) = companion
            && (explicit
                || companion
                    .conditions
                    .get(ConflictKey::Speed)
                    .is_some_and(|condition| {
                        condition.definition().condition_type() == ConditionType::Paralysis
                    }))
        {
            if !companion.conditions.accepts_time(now) {
                return Err(Error::InvalidCondition);
            }
            companion.conditions.remove_type(ConditionType::Paralysis);
        }
        spell_combat.paralysed = false;
        Ok(())
    }
}

impl ChannelRuntimeV1 {
    /// Join retained physical leaves to the existing source successor and replay
    /// ledger. No extra client effect budget, namespace or HP owner is created.
    pub fn stage_spell_batch_with_children(
        &self,
        batch: &OwnerCombatBatch,
        proof: &QualifiedSpellChildren,
    ) -> Result<StagedSpellBatch, Error> {
        if batch != &proof.batch
            || (batch.deferred.is_some() && !self.qualified_deferred_batch(batch))
        {
            return Err(Error::CommandConflict);
        }
        let mut staged = self.stage_spell_batch_inner(batch)?;
        if !staged.will_apply() {
            let caster = self
                .carrier
                .validate_ref(&self.continuity, batch.caster.0)?;
            let phase = batch
                .deferred
                .as_ref()
                .map_or(0, |authority| authority.phase_ordinal());
            let record = state(&self.carrier.slots[caster])?
                .records
                .iter()
                .find(|record| {
                    record.command == batch.command && record.key == BatchReplayKey::Spell(phase)
                })
                .ok_or(Error::InvalidBatch)?;
            if record.charm_children.as_ref() != Some(&proof.child_binding) {
                return Err(Error::CommandConflict);
            }
            return Ok(staged);
        }
        for before in &proof.damage_preimages {
            if self.companion_snapshot(before.actor)? != *before {
                return Err(Error::SnapshotChanged);
            }
        }
        let mut next = self.carrier.clone();
        for (index, replacement) in &staged.replacements {
            next.slots[*index] = replacement.clone();
        }
        let mut staging = EffectStaging {
            next,
            touched: staged.originals.iter().map(|(index, _)| *index).collect(),
            player_effects: staged.player_effects,
            effect_receipts: staged.receipt.effects,
            mirror: staged.mirror,
            cloak_blood: staged.cloak_blood,
        };
        let mut leaves = batch.clone();
        let binding = canonical_binding(batch)?;
        for (index, child) in proof.children.iter().enumerate() {
            match child {
                SpellCharmChild::Damage(effect) => {
                    if !self.contains_live_creature(effect.target) {
                        return Err(Error::InvalidBatch);
                    }
                    leaves.effects = vec![effect.clone()];
                    self.stage_spell_effects(
                        &leaves,
                        &binding,
                        batch.deferred.is_some(),
                        &mut staging,
                    )?;
                }
                SpellCharmChild::Paralysis {
                    target,
                    root,
                    occurrence,
                } => {
                    let slot = self.carrier.validate_ref(&self.continuity, target.0)?;
                    if self.is_tibiadrome(batch.caster) != self.is_tibiadrome(*target)
                        || state(&self.carrier.slots[slot])?.pending_source.is_some()
                        || state(&self.carrier.slots[slot])?
                            .pending_owner
                            .as_ref()
                            .is_some_and(|reservation| !reservation.matches(batch, &binding))
                    {
                        return Err(Error::SnapshotChanged);
                    }
                    state_mut(&mut staging.next.slots[slot])?.pending_owner = None;
                    let expected = proof
                        .paralysis
                        .iter()
                        .find(|(ordinal, _)| *ordinal == index)
                        .ok_or(Error::InvalidCondition)?;
                    self.stage_spell_charm_paralysis(
                        &mut staging.next,
                        batch,
                        *target,
                        &oteryn_simulation_determinism::GameplayDecisionRoot::from_bytes(*root),
                        *occurrence,
                        Some(&expected.1),
                    )
                    .map_err(|_| Error::InvalidCondition)?;
                    if !staging.touched.contains(&slot) {
                        staging.touched.push(slot);
                    }
                    staging.effect_receipts.push(EffectReceipt {
                        target: *target,
                        sub_ordinal: u16::try_from(MAX_EFFECTS + index)
                            .map_err(|_| Error::TooManyEffects)?,
                        health: None,
                    });
                }
            }
        }
        let caster_index = self
            .carrier
            .validate_ref(&self.continuity, batch.caster.0)?;
        staged.receipt.effects = staging.effect_receipts;
        let record = state_mut(&mut staging.next.slots[caster_index])?
            .records
            .iter_mut()
            .find(|record| {
                record.command == batch.command
                    && record.key
                        == BatchReplayKey::Spell(
                            batch
                                .deferred
                                .as_ref()
                                .map_or(0, |authority| authority.phase_ordinal()),
                        )
            })
            .ok_or(Error::InvalidBatch)?;
        record.charm_children = Some(proof.child_binding);
        record.receipt = staged.receipt.clone();
        staging.touched.sort_unstable();
        staged.originals = staging
            .touched
            .iter()
            .map(|index| (*index, self.carrier.slots[*index].clone()))
            .collect();
        staged.replacements = staging
            .touched
            .iter()
            .map(|index| (*index, staging.next.slots[*index].clone()))
            .collect();
        staging.mirror.finish(&staging.next)?;
        staging
            .mirror
            .add_spare_replacements(&staging.next, &mut staged.replacements)?;
        for notice in &staging.next.native_deaths {
            if !self.carrier.native_deaths.contains(notice)
                && !staged.native_deaths.contains(notice)
            {
                staged
                    .native_deaths
                    .try_reserve(1)
                    .map_err(|_| Error::AllocationFailed)?;
                staged.native_deaths.push(notice.clone());
            }
        }
        staged.mirror = staging.mirror;
        staged.cloak_blood = staging.cloak_blood;
        staged.player_effects = staging.player_effects;
        Ok(staged)
    }
}
