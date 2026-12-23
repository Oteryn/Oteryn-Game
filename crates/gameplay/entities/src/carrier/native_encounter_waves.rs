//! HP-triggered native encounter waves, scoped to the exact admitted boss.
use super::soul_war_health::{HealthSourceContext, HealthSourceKind, source_rule_draw};
use super::*;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkedWavePlan {
    pub thresholds: Vec<u8>,
    pub companions: Vec<(String, MovementLocalPosition)>,
    pub gate: (String, MovementLocalPosition),
    pub heal: (u32, u32),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct LinkedWaves {
    plan: Arc<LinkedWavePlan>,
    stage: usize,
    gate: Option<ExactActorRef>,
    content: [u8; 32],
}

fn wave_due(threshold: Option<&u8>, health: u64, maximum: u64, gate_alive: bool) -> bool {
    !gate_alive
        && maximum > 0
        && health > 0
        && threshold.is_some_and(|&limit| {
            u128::from(health) * 100 <= u128::from(maximum) * u128::from(limit)
        })
}

impl ChannelRuntimeV1 {
    pub fn bind_linked_waves(
        &mut self,
        boss: ExactActorRef,
        plan: LinkedWavePlan,
    ) -> Result<(), CarrierError> {
        self.owner_fence()?;
        if plan.thresholds.is_empty()
            || plan.thresholds.len() > 8
            || plan
                .thresholds
                .iter()
                .any(|limit| !(1..100).contains(limit))
            || plan.thresholds.windows(2).any(|pair| pair[0] <= pair[1])
            || plan.companions.len() > 7
            || plan.heal.0 == 0
            || plan.heal.1 < plan.heal.0
        {
            return Err(CarrierError::PlanConflict);
        }
        for (key, _) in plan.companions.iter().chain(std::iter::once(&plan.gate)) {
            self.companion_policy(key)?;
        }
        let content = self.content_pin().server_artifact_digest();
        let index = self.carrier.validate_ref(&self.continuity, boss.0)?;
        self.carrier.assert_slot_spell_unreserved(index)?;
        let Slot::CreatureOccupied {
            spell_combat,
            health,
            ..
        } = &mut self.carrier.slots[index]
        else {
            return Err(CarrierError::NotCreature);
        };
        if spell_combat.linked_waves.is_some() || *health <= 0 {
            return Err(CarrierError::PlanConflict);
        }
        spell_combat.linked_waves = Some(LinkedWaves {
            plan: Arc::new(plan),
            stage: 0,
            gate: None,
            content,
        });
        Ok(())
    }

    pub fn tick_linked_waves(
        &mut self,
        map_admits: impl Fn(MovementLocalPosition) -> bool,
    ) -> Result<(), CarrierError> {
        self.owner_fence()?;
        let content = self.content_pin().server_artifact_digest();
        let mut actors = Vec::new();
        for &index in &self.carrier.occupied {
            if let Slot::CreatureOccupied {
                generation,
                spell_combat,
                health,
                ..
            } = &self.carrier.slots[index as usize]
                && *health > 0
                && (spell_combat.linked_waves.is_some()
                    || spell_combat.linked_wave_parent.is_some())
            {
                actors
                    .try_reserve(1)
                    .map_err(|_| CarrierError::AllocationFailed)?;
                actors.push(ExactActorRef(ActorRef::from_scoped_owner_parts(
                    self.binding.runtime_scope(),
                    self.binding.scope_generation(),
                    ActorLocalId(index + 1),
                    ActorLocalGeneration(*generation),
                )));
            }
        }
        actors.sort_unstable_by_key(|actor| actor.actor_local_id());
        for actor in actors {
            let index = self.carrier.validate_ref(&self.continuity, actor.0)?;
            let Slot::CreatureOccupied {
                spell_combat,
                health,
                ..
            } = &self.carrier.slots[index]
            else {
                continue;
            };
            if let Some((parent, pin)) = spell_combat.linked_wave_parent
                && (pin != content || self.live_creature_health(parent).is_none())
            {
                self.remove_encounter_actor(actor)?;
                continue;
            }
            let Some(waves) = &spell_combat.linked_waves else {
                continue;
            };
            #[cfg(any(test, feature = "test-support"))]
            eprintln!(
                "diag linked_wave stage={} health={health} maximum={} gate_alive={} content_match={} slot_reserved={}",
                waves.stage,
                spell_combat.maximum_health,
                waves
                    .gate
                    .is_some_and(|gate| self.live_creature_health(gate).is_some()),
                waves.content == content,
                self.carrier.assert_slot_spell_unreserved(index).is_err(),
            );
            if waves.content != content
                || !wave_due(
                    waves.plan.thresholds.get(waves.stage),
                    u64::try_from(*health).unwrap_or_default(),
                    u64::try_from(spell_combat.maximum_health).unwrap_or_default(),
                    waves
                        .gate
                        .is_some_and(|gate| self.live_creature_health(gate).is_some()),
                )
                || self.carrier.assert_slot_spell_unreserved(index).is_err()
            {
                continue;
            }
            let plan = Arc::clone(&waves.plan);
            let children = plan.companions.iter().chain(std::iter::once(&plan.gate));
            if !children.clone().all(|(_, at)| map_admits(*at)) {
                #[cfg(any(test, feature = "test-support"))]
                eprintln!("diag linked_wave skipped=child_cell_not_admitted");
                continue;
            }
            let mut spawned = Vec::with_capacity(plan.companions.len() + 1);
            for (key, at) in children {
                let policy = self.companion_policy(key)?;
                // The source uses forced placement on authored, existing map cells.
                let admitted = self.admit_native_masterless_with_placement(
                    key,
                    &policy.definition_revision,
                    content,
                    *at,
                    true,
                    |_, _| Some(true),
                );
                #[cfg(any(test, feature = "test-support"))]
                if let Err(error) = &admitted {
                    eprintln!(
                        "diag linked_wave skipped=child_admission_error child={key:?} error={error:?}"
                    );
                }
                let Ok(child) = admitted else {
                    for child in spawned.drain(..) {
                        self.remove_encounter_actor(child)?;
                    }
                    break;
                };
                let child_index = self.carrier.validate_ref(&self.continuity, child.0)?;
                let Slot::CreatureOccupied { spell_combat, .. } =
                    &mut self.carrier.slots[child_index]
                else {
                    return Err(CarrierError::NotCreature);
                };
                spell_combat.linked_wave_parent = Some((actor, content));
                spawned.push(child);
            }
            if spawned.len() == plan.companions.len() + 1
                && let Slot::CreatureOccupied { spell_combat, .. } = &mut self.carrier.slots[index]
                && let Some(waves) = &mut spell_combat.linked_waves
            {
                waves.stage += 1;
                waves.gate = spawned.last().copied();
            }
        }
        Ok(())
    }
}

impl ChannelActorCarrier {
    pub(super) fn has_linked_waves(&self, index: usize) -> bool {
        matches!(&self.slots[index], Slot::CreatureOccupied { spell_combat, .. }
            if spell_combat.linked_waves.is_some())
    }

    pub(super) fn linked_wave_preheal(
        &self,
        continuity: &NamespaceContinuityGuard,
        actor: ActorRef,
        source: &HealthSourceContext,
        binding: &[u8],
        occurrence: u64,
    ) -> Result<i64, CarrierError> {
        let index = self.validate_ref(continuity, actor)?;
        let Slot::CreatureOccupied { spell_combat, .. } = &self.slots[index] else {
            return Ok(0);
        };
        if !source.invoke_health_change || !matches!(source.kind, HealthSourceKind::Player(_)) {
            return Ok(0);
        }
        let Some(waves) = &spell_combat.linked_waves else {
            return Ok(0);
        };
        let Some(gate) = waves.gate.filter(|_| waves.content == source.content) else {
            return Ok(0);
        };
        if !self
            .validate_ref(continuity, gate.0)
            .ok()
            .is_some_and(|index| {
                matches!(&self.slots[index], Slot::CreatureOccupied { health, spell_combat, .. }
                if *health > 0
                && spell_combat.linked_wave_parent == Some((ExactActorRef(actor), waves.content)))
            })
        {
            return Ok(0);
        }
        let (minimum, maximum) = waves.plan.heal;
        const DOMAIN: &[u8] = b"linked-wave-preheal";
        let mut domain = [0; DOMAIN.len() + size_of::<u64>()];
        domain[..DOMAIN.len()].copy_from_slice(DOMAIN);
        domain[DOMAIN.len()..].copy_from_slice(&occurrence.to_be_bytes());
        let draw = source_rule_draw(binding, actor, &domain, maximum - minimum + 1)?;
        Ok(i64::from(minimum + draw))
    }
}

#[cfg(test)]
mod tests {
    use super::wave_due;

    #[test]
    fn linked_wave_threshold_is_inclusive_and_waits_for_its_gate() {
        assert!(wave_due(Some(&80), 80, 100, false));
        assert!(!wave_due(Some(&80), 81, 100, false));
        assert!(!wave_due(Some(&80), 20, 100, true));
        assert!(wave_due(Some(&60), 20, 100, false));
        assert!(!wave_due(None, 20, 100, false));
        assert!(!wave_due(Some(&10), 0, 100, false));
    }
}
