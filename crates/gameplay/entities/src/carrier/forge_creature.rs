//! Forge classification lives in the existing spawn and actor owners.
use super::*;
use oteryn_gameplay_domain::domain::echo_warden::EchoVariant;
use oteryn_gameplay_domain::domain::forge_creature::{
    FIENDISH_RESPAWN_MICROS, FIENDISH_SIMULTANEOUS_MAX, ForgeCreature, ForgeSpawnCandidate,
    INFLUENCED_SIMULTANEOUS_MAX, plan_fiendish_tick,
};
use sha2::{Digest, Sha256};
use std::time::Duration;

const FIENDISH_LIFETIME: Duration = Duration::from_hours(1);
const FIENDISH_WARNING: Duration = Duration::from_mins(15);
// The owner stores both deadlines in the existing Forge population slot. Its
// high bit distinguishes a live reversion from a slain fiend's replacement.
const LIVE_DEADLINE: u64 = 1 << (u64::BITS - 1);

pub struct LiveFiend {
    pub actor: ExactActorRef,
    pub position: MovementLocalPosition,
    pub reverts_at: u64,
}

impl LiveFiend {
    pub fn warning(&self, now: u64) -> Option<Duration> {
        let remaining = Duration::from_micros(self.reverts_at.checked_sub(now)?);
        (!remaining.is_zero() && remaining < FIENDISH_WARNING).then_some(remaining)
    }
}

// Canary's Game::updateForgeableMonsters maintenance cadence, in owner semantic time.
pub(super) const POPULATION_TICK_MICROS: u64 = 10_000_000;

impl ChannelRuntimeV1 {
    /// Echo's influenced family uses the existing Forge stack draw and modifier owner.
    pub(super) fn apply_echo_influenced(
        &mut self,
        actor: ExactActorRef,
    ) -> Result<(), CarrierError> {
        let stacks = 1 + (self.forge_roll(actor) % 5) as u8;
        let kind = ForgeCreature::new_influenced(stacks).ok_or(CarrierError::InvalidDamage)?;
        self.apply_forge_classification(actor, kind)
    }

    fn forge_roll(&self, actor: ExactActorRef) -> u64 {
        let mut hash = Sha256::new();
        hash.update(b"FORGECREATURE/spawn/v1");
        hash.update(self.content.server_artifact_digest());
        hash.update(actor.placement_identity());
        hash.update(actor.actor_local_generation().to_be_bytes());
        let bytes: [u8; 32] = hash.finalize().into();
        u64::from_be_bytes(bytes[..8].try_into().unwrap_or_default())
    }

    pub(super) fn apply_forge_classification(
        &mut self,
        actor: ExactActorRef,
        kind: ForgeCreature,
    ) -> Result<(), CarrierError> {
        self.assert_actor_spell_unreserved(actor)?;
        let snapshot = self.companion_snapshot(actor)?;
        if snapshot.state.master.is_some() || snapshot.state.policy.forge_difficulty.is_none() {
            return Err(CarrierError::InvalidCreatureTarget);
        }
        // Echo's aura can enlist an ordinary spawn before the Forge population owner
        // classifies it. Crystal echo_warden.lua:85-88 floors its current maximum;
        // Monster::applyStacks (monster.cpp:2752-2757) then scales that maximum and
        // fills health. Rebuilding from the immutable species policy loses the aura.
        let echo_minion = self.echo_variant(actor) == Some(EchoVariant::Minion);
        let base_maximum = if echo_minion {
            snapshot.maximum_health
        } else {
            snapshot.state.policy.maximum_health
        };
        let maximum = i64::try_from(
            (i128::from(base_maximum) * i128::from(kind.health_percent()) + 99) / 100,
        )
        .map_err(|_| CarrierError::DamageOverflow)?;
        let current = if echo_minion {
            maximum
        } else {
            i64::try_from(
                i128::from(snapshot.health) * i128::from(maximum)
                    / i128::from(snapshot.maximum_health),
            )
            .map_err(|_| CarrierError::DamageOverflow)?
            .max(1)
        };
        let index = self.carrier.validate_ref(&self.continuity, actor.0)?;
        let Slot::CreatureOccupied {
            health,
            spell_combat,
            ..
        } = &mut self.carrier.slots[index]
        else {
            return Err(CarrierError::NotCreature);
        };
        *health = current;
        spell_combat.maximum_health = maximum;
        spell_combat.forge = Some(kind);
        Ok(())
    }

    /// The closest still-live Forge incarnation and its owner-clock reversion deadline.
    pub fn nearest_fiendish(&self, caster: MovementLocalPosition, now: u64) -> Option<LiveFiend> {
        self.forge_fiends
            .iter()
            .filter_map(|(actor, deadline)| {
                let due = deadline.filter(|due| due & LIVE_DEADLINE != 0)? & !LIVE_DEADLINE;
                let target = self.companion_snapshot(*actor).ok()?;
                (target.forge == Some(ForgeCreature::Fiendish) && now < due).then_some(LiveFiend {
                    actor: *actor,
                    position: target.position,
                    reverts_at: due,
                })
            })
            .min_by_key(|fiend| {
                let target = fiend.position;
                caster
                    .x
                    .abs_diff(target.x)
                    .max(caster.y.abs_diff(target.y))
                    .max(u32::from(caster.floor.abs_diff(target.floor)))
            })
    }

    fn revert_fiendish(&mut self, actor: ExactActorRef, maximum: i64) -> Result<(), CarrierError> {
        self.assert_actor_spell_unreserved(actor)?;
        let index = self.carrier.validate_ref(&self.continuity, actor.0)?;
        let Slot::CreatureOccupied {
            health,
            spell_combat,
            ..
        } = &mut self.carrier.slots[index]
        else {
            return Err(CarrierError::NotCreature);
        };
        *health = maximum;
        spell_combat.maximum_health = maximum;
        spell_combat.forge = None;
        Ok(())
    }

    /// Only native spawn admission calls this, before publishing the new incarnation.
    pub(super) fn classify_influenced_birth(
        &mut self,
        actor: ExactActorRef,
    ) -> Result<(), CarrierError> {
        let roll = self.forge_roll(actor);
        // Global describes a low chance but does not publish a normal-world rate.
        const SPAWN_CHANCE_DENOMINATOR: u64 = 32;
        if roll % SPAWN_CHANCE_DENOMINATOR != 0
            || !self.companion_snapshot(actor).is_ok_and(|snapshot| {
                snapshot.state.master.is_none()
                    && snapshot.state.policy.forge_difficulty.is_some()
                    && snapshot.forge.is_none()
            })
        {
            return Ok(());
        }
        let mut births = std::mem::take(&mut self.forge_influenced_births);
        births.retain(|&birth| self.companion_snapshot(birth).is_ok());
        self.forge_influenced_births = births;
        if self.forge_influenced_births.len() < usize::from(INFLUENCED_SIMULTANEOUS_MAX) {
            let stacks = 1 + ((roll / SPAWN_CHANCE_DENOMINATOR) % 5) as u8;
            self.apply_forge_classification(actor, ForgeCreature::Influenced(stacks))?;
            self.forge_influenced_births.push(actor);
        }
        Ok(())
    }

    pub fn was_born_influenced(&self, actor: ExactActorRef) -> bool {
        self.forge_influenced_births.contains(&actor)
    }

    pub(super) fn drive_forge_population(&mut self, now: u64) -> Result<(), CarrierError> {
        let mut reverted = Vec::new();
        // These entries are bounded by the existing fiend population cap.
        for index in 0..self.forge_fiends.len() {
            let (actor, Some(deadline)) = self.forge_fiends[index] else {
                continue;
            };
            if deadline & LIVE_DEADLINE == 0 {
                continue;
            }
            let Ok(snapshot) = self.companion_snapshot(actor) else {
                let replacement = now
                    .saturating_add(FIENDISH_RESPAWN_MICROS)
                    .min(LIVE_DEADLINE - 1);
                self.forge_fiends[index].1 = Some(replacement);
                self.forge_next_tick_micros = self.forge_next_tick_micros.min(replacement);
                continue;
            };
            if now >= deadline & !LIVE_DEADLINE && !self.actor_spell_reserved(actor) {
                self.revert_fiendish(actor, snapshot.state.policy.maximum_health)?;
                self.forge_fiends[index].1 = None;
                self.forge_next_tick_micros = now;
                reverted.push(actor);
            }
        }
        if now < self.forge_next_tick_micros {
            return Ok(());
        }
        self.forge_fiends.retain(|(_, due)| {
            due.is_some_and(|deadline| deadline & LIVE_DEADLINE != 0 || now < deadline)
        });
        let available =
            usize::from(FIENDISH_SIMULTANEOUS_MAX).saturating_sub(self.forge_fiends.len());
        let mut candidates = Vec::new();
        let mut actors = Vec::new();
        let mut existing = Vec::new();
        // Only native spawn points participate: summons, raid callbacks and encounter children
        // have no ordinary spawn point and cannot become Forge creatures.
        for source in &self.carrier.spawns {
            for (ordinal, cell) in source.cells.iter().enumerate() {
                let Some(actor) = cell.live else { continue };
                if reverted.contains(&actor) {
                    continue;
                }
                let Ok(snapshot) = self.companion_snapshot(actor) else {
                    continue;
                };
                let identity = (u64::from(source.source.0) << 8) | ordinal as u64;
                let eligible = snapshot.state.master.is_none()
                    && snapshot.state.policy.forge_difficulty.is_some()
                    && !matches!(snapshot.forge, Some(ForgeCreature::Influenced(_)));
                candidates.push(ForgeSpawnCandidate {
                    spawn_identity: identity,
                    eligible,
                    alive: true,
                });
                actors.push((identity, actor));
                if snapshot.forge == Some(ForgeCreature::Fiendish) {
                    existing.push(identity);
                }
            }
        }
        let seed = u64::from_be_bytes(
            self.content.server_artifact_digest()[..8]
                .try_into()
                .unwrap_or_default(),
        );
        let plan = plan_fiendish_tick(now, seed, &existing, &candidates);
        let reverts_at = now
            .saturating_add(FIENDISH_LIFETIME.as_micros() as u64)
            .min(LIVE_DEADLINE - 1);
        let mut selected = 0;
        for identity in &plan.selected {
            if selected < available
                && !existing.contains(identity)
                && let Some((_, actor)) = actors.iter().find(|(id, _)| id == identity)
            {
                self.apply_forge_classification(*actor, ForgeCreature::Fiendish)?;
                self.forge_fiends
                    .push((*actor, Some(reverts_at | LIVE_DEADLINE)));
                selected += 1;
            }
        }
        let next_scan = now.saturating_add(POPULATION_TICK_MICROS);
        self.forge_next_tick_micros = self
            .forge_fiends
            .iter()
            .filter_map(|(_, due)| due.map(|deadline| deadline & !LIVE_DEADLINE))
            .filter(|deadline| now < *deadline)
            .min()
            .unwrap_or(next_scan)
            .min(next_scan);
        Ok(())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::super::runtime_actor_companion::{
        CompiledCreaturePolicies, CompiledCreaturePolicy, CreatureFlags,
    };
    use super::*;

    fn forge_population_fixture() -> ChannelRuntimeV1 {
        let mut current = super::super::tests::runtime(32);
        let pin = current.content_pin().clone();
        let policy = CompiledCreaturePolicy {
            definition_key: "oteryn:creature.rat".into(),
            definition_revision: "fixture:1".into(),
            display_name: "fixture Rat".into(),
            maximum_health: 100,
            forge_difficulty: Some(4),
            base_speed: 110,
            outfit_look_type: 21,
            object_look_type: None,
            summonable: false,
            convinceable: false,
            mana_cost: None,
            is_familiar: false,
            condition_immunities: vec![],
            defense: Some(1),
            armor: Some(1),
            mitigation: None,
            resistances: vec![],
            damage_immunities: vec![],
            healing_from_damage: vec![],
            preferred_distance: Some(1),
            reward_boss: Some(false),
            blocked_by_nearby_players: false,
            flags: CreatureFlags {
                attackable: true,
                illusionable: false,
                health_hidden: false,
            },
        };

        current
            .install_companion_policies(
                CompiledCreaturePolicies::from_active_artifact(
                    pin.server_artifact_digest(),
                    vec![policy],
                )
                .unwrap(),
            )
            .unwrap();
        let points = (2..12)
            .map(|x| {
                (
                    (x, 0, 0),
                    60_000,
                    "oteryn:creature.rat".to_owned(),
                    100,
                    false,
                )
            })
            .collect();
        current
            .begin_activation_spawn_sources(vec![(points, 5_000)])
            .unwrap();
        assert_eq!(
            current
                .realize_activation_spawn_window(0)
                .unwrap()
                .remaining,
            0
        );
        current
    }

    #[test]
    fn fiendish_creature_reverts_after_one_hour() {
        let mut runtime = forge_population_fixture();
        let selected_at = POPULATION_TICK_MICROS;
        runtime
            .drive_spawn_respawns(selected_at, |_, _| false)
            .unwrap();
        let actors: Vec<_> = runtime
            .spawn_point_creatures()
            .into_iter()
            .filter_map(|(_, _, actor)| actor)
            .filter(|actor| {
                runtime.companion_snapshot(*actor).unwrap().forge == Some(ForgeCreature::Fiendish)
            })
            .collect();
        assert!(!actors.is_empty());
        let reverts_at = selected_at + std::time::Duration::from_hours(1).as_micros() as u64;
        let caster = runtime.companion_snapshot(actors[0]).unwrap().position;
        let warning = Duration::from_mins(15);
        let warns_at = reverts_at - warning.as_micros() as u64;
        let target = runtime.nearest_fiendish(caster, warns_at - 1).unwrap();
        assert_eq!(target.reverts_at, reverts_at);
        assert_eq!(target.position, caster);
        assert_eq!(target.warning(warns_at - 1), None);
        assert_eq!(target.warning(warns_at), None);
        assert_eq!(
            target.warning(warns_at + 1),
            Some(warning - Duration::from_micros(1))
        );
        runtime
            .drive_spawn_respawns(reverts_at - 1, |_, _| false)
            .unwrap();
        assert!(
            actors
                .iter()
                .all(|actor| runtime.companion_snapshot(*actor).unwrap().forge
                    == Some(ForgeCreature::Fiendish))
        );
        runtime
            .drive_spawn_respawns(reverts_at, |_, _| false)
            .unwrap();
        for actor in actors {
            let snapshot = runtime.companion_snapshot(actor).unwrap();
            assert_ne!(snapshot.forge, Some(ForgeCreature::Fiendish));
            assert_eq!(
                snapshot.maximum_health,
                snapshot.state.policy.maximum_health
            );
        }
    }

    #[test]
    fn forge_creature_native_spawn_scales_health_retains_marker_and_replaces_incarnation() {
        let mut current = forge_population_fixture();
        let birth_markers: Vec<_> = current
            .spawn_point_creatures()
            .into_iter()
            .filter_map(|(_, _, actor)| actor)
            .map(|actor| (actor, current.companion_snapshot(actor).unwrap().forge))
            .collect();
        assert!(
            birth_markers
                .iter()
                .any(|(_, marker)| matches!(marker, Some(ForgeCreature::Influenced(_))))
        );
        current.drive_forge_population(9_999_999).unwrap();
        for &(actor, marker) in &birth_markers {
            assert_eq!(current.companion_snapshot(actor).unwrap().forge, marker);
        }
        current.drive_forge_population(10_000_000).unwrap();
        let fiends: Vec<_> = current
            .spawn_point_creatures()
            .into_iter()
            .filter_map(|(_, _, a)| a)
            .filter(|a| {
                current.companion_snapshot(*a).unwrap().forge == Some(ForgeCreature::Fiendish)
            })
            .collect();
        assert_eq!(fiends.len(), 4);
        for &actor in &fiends {
            assert_eq!(
                current.encounter_source_damage(actor, 20, 0).unwrap(),
                (55, false)
            );
        }
        for (actor, marker) in birth_markers {
            let snapshot = current.companion_snapshot(actor).unwrap();
            if let Some(ForgeCreature::Influenced(stacks)) = snapshot.forge {
                assert_eq!(snapshot.forge, marker);
                assert!(current.was_born_influenced(actor));
                let expected = [27, 29, 31, 33, 35][usize::from(stacks - 1)];
                assert_eq!(
                    current.encounter_source_damage(actor, 20, 0).unwrap(),
                    (expected, false)
                );
            }
        }
        let actor = fiends[0];
        let before = current.companion_snapshot(actor).unwrap();
        assert_eq!((before.health, before.maximum_health), (360, 360));
        let session = super::super::tests::session(42);
        let reservation = current.reserve_fresh_session(session).unwrap();
        let owner = current.commit_fresh_session(reservation).unwrap();
        assert!(
            current
                .prepare_companion_assignment(owner, session, &before)
                .is_err()
        );
        assert!(
            current
                .compare_assign_companion(owner, session, &before)
                .is_err()
        );
        current.set_test_creature_health(actor, 180).unwrap();
        current.drive_forge_population(10_000_001).unwrap();
        let retained = current.companion_snapshot(actor).unwrap();
        assert_eq!(
            (retained.health, retained.maximum_health, retained.forge),
            (180, 360, Some(ForgeCreature::Fiendish))
        );
        let digest = current.content_pin().server_artifact_digest();
        let healed = current
            .commit_source_creature_heal_batch(
                digest,
                &[(actor, "oteryn:creature.rat".into(), 100, 500)],
            )
            .unwrap();
        assert_eq!(healed[0].health_after, 360);
        assert_eq!(
            current
                .read_source_creature_health(actor, "oteryn:creature.rat", 100)
                .unwrap(),
            360
        );
        current.set_test_creature_health(actor, 180).unwrap();
        let registration = current
            .bind_creature_self_heal(
                "oteryn:creature.rat",
                "oteryn:ability.rat_heal",
                100,
                500,
                500,
            )
            .unwrap();
        let mut ledger = super::super::creature_heal::CreatureSelfHealLedger::default();
        assert_eq!(
            current
                .commit_creature_self_heal(&mut ledger, &registration, actor, 1, 500)
                .unwrap()
                .health_after,
            360
        );
        current.set_test_creature_health(actor, 0).unwrap();
        current
            .drive_spawn_respawns(10_001_000, |_, _| true)
            .unwrap();
        current
            .drive_spawn_respawns(71_001_000, |_, _| true)
            .unwrap();
        current
            .drive_spawn_respawns(71_001_000 + spawn::SPAWN_WARNING_MICROS, |_, _| true)
            .unwrap();
        assert!(current.companion_snapshot(actor).is_err());
        let replacement = current
            .spawn_point_creatures()
            .into_iter()
            .filter_map(|(_, _, actor)| actor)
            .filter_map(|actor| current.companion_snapshot(actor).ok())
            .find(|snapshot| snapshot.forge.is_none())
            .unwrap();
        assert_eq!((replacement.health, replacement.maximum_health), (100, 100));
        let live_fiends = |runtime: &ChannelRuntimeV1| {
            runtime
                .spawn_point_creatures()
                .into_iter()
                .filter_map(|(_, _, actor)| actor)
                .filter(|actor| {
                    runtime.companion_snapshot(*actor).unwrap().forge
                        == Some(ForgeCreature::Fiendish)
                })
                .collect::<Vec<_>>()
        };
        current.drive_forge_population(280_000_999).unwrap();
        let vacancy = live_fiends(&current);
        let survivors: Vec<_> = fiends
            .iter()
            .copied()
            .filter(|fiend| *fiend != actor)
            .collect();
        assert_eq!(vacancy, survivors);
        current.drive_forge_population(280_001_000).unwrap();
        let after = live_fiends(&current);
        assert_eq!(after.len(), 4);
        assert!(survivors.iter().all(|survivor| after.contains(survivor)));
        assert!(!after.contains(&actor));
        assert_eq!(
            after.iter().filter(|fiend| !fiends.contains(fiend)).count(),
            1
        );
    }
}
