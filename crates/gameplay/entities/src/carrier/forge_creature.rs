//! Forge classification lives in the existing spawn and actor owners.
use super::*;
use oteryn_gameplay_domain::domain::echo_warden::EchoVariant;
use oteryn_gameplay_domain::domain::forge_creature::{
    FIENDISH_RESPAWN_MICROS, FIENDISH_SIMULTANEOUS_MAX, ForgeCreature, ForgeSpawnCandidate,
    INFLUENCED_SIMULTANEOUS_MAX, OVERLOAD_FIENDISH_SIMULTANEOUS_MAX, plan_fiendish_tick,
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
const OVERLOAD_FIENDISH_RESPAWN_MICROS: u64 = 5_000_000;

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
        let maximum = if spell_combat.echo == Some(EchoVariant::Minion) {
            u64::try_from(maximum)
                .ok()
                .and_then(|base| EchoVariant::Minion.health(base))
                .and_then(|health| i64::try_from(health).ok())
                .ok_or(CarrierError::DamageOverflow)?
        } else {
            maximum
        };
        *health = maximum;
        spell_combat.maximum_health = maximum;
        spell_combat.forge = None;
        Ok(())
    }

    /// Set the classified spawn for an exact combat scenario without advancing the population.
    #[cfg(any(test, feature = "test-support"))]
    pub fn classify_forge_spawn_for_test(
        &mut self,
        actor: ExactActorRef,
        kind: ForgeCreature,
    ) -> Result<(), CarrierError> {
        self.apply_forge_classification(actor, kind)
    }

    pub(super) fn drive_forge_population(&mut self, now: u64) -> Result<(), CarrierError> {
        let overload =
            oteryn_gameplay_foundation::scheduled_events::current_rates().exaltation_overload;
        let respawn_delay = if overload {
            OVERLOAD_FIENDISH_RESPAWN_MICROS
        } else {
            FIENDISH_RESPAWN_MICROS
        };
        let mut replacement_due = false;
        let mut reverted = Vec::new();
        // These entries are bounded by the existing fiend population cap.
        for index in 0..self.forge_fiends.len() {
            let (actor, Some(deadline)) = self.forge_fiends[index] else {
                continue;
            };
            if deadline & LIVE_DEADLINE == 0 {
                replacement_due |= now >= deadline;
                continue;
            }
            let Ok(snapshot) = self.companion_snapshot(actor) else {
                let replacement = now.saturating_add(respawn_delay).min(LIVE_DEADLINE - 1);
                self.forge_fiends[index].1 = Some(replacement);
                if !overload {
                    self.forge_next_tick_micros = self.forge_next_tick_micros.min(replacement);
                }
                continue;
            };
            if now >= deadline & !LIVE_DEADLINE && !self.actor_spell_reserved(actor) {
                self.revert_fiendish(actor, snapshot.state.policy.maximum_health)?;
                self.forge_fiends[index].1 = None;
                self.forge_next_tick_micros = now;
                reverted.push(actor);
            }
        }
        let population_tick_due = now >= self.forge_next_tick_micros;
        if !population_tick_due && !replacement_due {
            return Ok(());
        }
        let holds_slot = |due: Option<u64>| {
            due.is_some_and(|deadline| deadline & LIVE_DEADLINE != 0 || now < deadline)
        };
        let held = self
            .forge_fiends
            .iter()
            .filter(|(_, due)| holds_slot(*due))
            .count();
        let population_cap = if overload {
            OVERLOAD_FIENDISH_SIMULTANEOUS_MAX
        } else {
            FIENDISH_SIMULTANEOUS_MAX
        };
        let available = usize::from(population_cap).saturating_sub(held);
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
                let Ok((1.., state, combat, _)) = self.companion_slot(actor) else {
                    continue;
                };
                let identity = (u64::from(source.source.0) << 8) | ordinal as u64;
                let eligible = state.master.is_none()
                    && state.policy.forge_difficulty.is_some()
                    && !matches!(combat.forge, Some(ForgeCreature::Influenced(_)));
                candidates.push(ForgeSpawnCandidate {
                    spawn_identity: identity,
                    eligible,
                    alive: true,
                });
                actors.push((identity, actor));
                if combat.forge == Some(ForgeCreature::Fiendish) {
                    existing.push(identity);
                }
            }
        }
        let seed = u64::from_be_bytes(
            self.content.server_artifact_digest()[..8]
                .try_into()
                .unwrap_or_default(),
        );
        let plan = plan_fiendish_tick(now, seed, &existing, &candidates, population_cap);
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
                if let Some(index) = self
                    .forge_fiends
                    .iter()
                    .position(|(_, due)| !holds_slot(*due))
                {
                    self.forge_fiends.remove(index);
                }
                self.forge_fiends
                    .push((*actor, Some(reverts_at | LIVE_DEADLINE)));
                selected += 1;
            }
        }
        // Keep due slots through a failed classification so the next owner turn retries.
        self.forge_fiends.retain(|(_, due)| holds_slot(*due));
        // During Overload, an early fiend replacement leaves the influenced tick on schedule.
        if overload && !population_tick_due {
            return Ok(());
        }
        let influenced_per_tick = if overload { 2 } else { 1 };
        let influenced_count = actors
            .iter()
            .filter(|(_, actor)| {
                self.companion_slot(*actor)
                    .is_ok_and(|(health, _, combat, _)| {
                        health > 0 && matches!(combat.forge, Some(ForgeCreature::Influenced(_)))
                    })
            })
            .count();
        let mut influenced: Vec<_> = actors
            .iter()
            .filter(|(_, actor)| {
                self.companion_slot(*actor)
                    .is_ok_and(|(health, state, combat, _)| {
                        health > 0
                            && state.master.is_none()
                            && state.policy.forge_difficulty.is_some()
                            && combat.forge.is_none()
                    })
            })
            .map(|(_, actor)| (self.forge_roll(*actor), *actor))
            .collect();
        influenced.sort_unstable_by_key(|(roll, _)| *roll);
        for (roll, actor) in influenced.into_iter().take(
            usize::from(INFLUENCED_SIMULTANEOUS_MAX)
                .saturating_sub(influenced_count)
                .min(influenced_per_tick),
        ) {
            if let Some(kind) = ForgeCreature::new_influenced(1 + (roll % 5) as u8) {
                self.apply_forge_classification(actor, kind)?;
            }
        }
        let next_scan = now.saturating_add(POPULATION_TICK_MICROS);
        self.forge_next_tick_micros = if overload {
            next_scan
        } else {
            self.forge_fiends
                .iter()
                .filter_map(|(_, due)| due.map(|deadline| deadline & !LIVE_DEADLINE))
                .filter(|deadline| now < *deadline)
                .min()
                .unwrap_or(next_scan)
                .min(next_scan)
        };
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

    fn forge_population_fixture(points: u16) -> ChannelRuntimeV1 {
        let mut current = super::super::tests::runtime(16.max(usize::from(points) * 2));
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
        let points = (2..(2 + i32::from(points)))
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
    fn exaltation_overload_spawn_drive_doubles_influence_and_replaces_fiend_at_five_seconds()
    -> Result<(), String> {
        use oteryn_gameplay_foundation::scheduled_events::{Schedule, test_clock};

        let schedule = Schedule::parse(
            r#"{"events":[{"name":"Exaltation Overload","startdate":"01/01/2030","enddate":"01/02/2030"}]}"#,
        )
        .map_err(|error| format!("{error:?}"))?;
        let _clock = test_clock::set(schedule, 1_893_456_000);
        let mut current = forge_population_fixture(12);
        let forge_actors = |current: &ChannelRuntimeV1| {
            current
                .spawn_point_creatures()
                .into_iter()
                .filter_map(|(_, _, actor)| actor)
                .filter_map(|actor| {
                    let kind = current.companion_snapshot(actor).ok()?.forge?;
                    Some((actor, kind))
                })
                .collect::<Vec<_>>()
        };
        let influenced = |current: &ChannelRuntimeV1| {
            forge_actors(current)
                .into_iter()
                .filter(|(_, kind)| matches!(kind, ForgeCreature::Influenced(_)))
                .count()
        };
        let fiends = |current: &ChannelRuntimeV1| {
            forge_actors(current)
                .into_iter()
                .filter_map(|(actor, kind)| (kind == ForgeCreature::Fiendish).then_some(actor))
                .collect::<Vec<_>>()
        };

        current
            .drive_spawn_respawns(10_000_000, |_, _| true)
            .map_err(|error| format!("{error:?}"))?;
        assert_eq!(influenced(&current), 2);
        let before = fiends(&current);
        assert_eq!(
            before.len(),
            usize::from(OVERLOAD_FIENDISH_SIMULTANEOUS_MAX)
        );
        let killed = *before.first().ok_or("missing fiendish creature")?;
        current
            .set_test_creature_health(killed, 0)
            .map_err(|error| format!("{error:?}"))?;
        current
            .drive_spawn_respawns(10_001_000, |_, _| true)
            .map_err(|error| format!("{error:?}"))?;
        current
            .drive_spawn_respawns(15_000_999, |_, _| true)
            .map_err(|error| format!("{error:?}"))?;
        assert_eq!(fiends(&current).len(), before.len() - 1);
        current
            .drive_spawn_respawns(15_001_000, |_, _| true)
            .map_err(|error| format!("{error:?}"))?;
        let replaced = fiends(&current);
        assert_eq!(replaced.len(), before.len());
        assert!(!replaced.contains(&killed));
        assert_eq!(influenced(&current), 2);

        current
            .drive_spawn_respawns(20_000_000, |_, _| true)
            .map_err(|error| format!("{error:?}"))?;
        assert_eq!(influenced(&current), 4);
        Ok(())
    }

    #[test]
    fn fiendish_creature_reverts_after_one_hour() {
        let mut runtime = forge_population_fixture(6);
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
    fn forge_creature_native_spawn_fills_health_retains_damage_and_replaces_incarnation() {
        let mut current = forge_population_fixture(6);
        for (_, _, actor) in current.spawn_point_creatures() {
            let snapshot = current.companion_snapshot(actor.unwrap()).unwrap();
            assert_eq!(
                (snapshot.health, snapshot.maximum_health, snapshot.forge),
                (100, 100, None)
            );
        }
        current.drive_forge_population(9_999_999).unwrap();
        assert!(
            current
                .spawn_point_creatures()
                .into_iter()
                .all(|(_, _, actor)| {
                    current
                        .companion_snapshot(actor.unwrap())
                        .unwrap()
                        .forge
                        .is_none()
                })
        );
        for (_, _, actor) in current.spawn_point_creatures() {
            current
                .set_test_creature_health(actor.unwrap(), 50)
                .unwrap();
        }
        current
            .drive_spawn_respawns(10_000_000, |_, _| true)
            .unwrap();
        let fiends: Vec<_> = current
            .spawn_point_creatures()
            .into_iter()
            .filter_map(|(_, _, a)| a)
            .filter(|a| {
                current.companion_snapshot(*a).unwrap().forge == Some(ForgeCreature::Fiendish)
            })
            .collect();
        assert_eq!(fiends.len(), 3);
        let influenced: Vec<_> = current
            .spawn_point_creatures()
            .into_iter()
            .filter_map(|(_, _, actor)| actor)
            .filter_map(|actor| current.companion_snapshot(actor).ok())
            .filter(|snapshot| matches!(snapshot.forge, Some(ForgeCreature::Influenced(_))))
            .collect();
        assert_eq!(
            influenced.len(),
            1,
            "one influenced creature per owner interval"
        );
        for snapshot in influenced {
            let kind = snapshot.forge.unwrap();
            assert_eq!(snapshot.maximum_health, i64::from(kind.health_percent()));
            assert_eq!(snapshot.health, snapshot.maximum_health);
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
        let point = current
            .spawn_point_creatures()
            .into_iter()
            .find(|(_, _, live)| *live == Some(actor))
            .unwrap()
            .0;
        let surviving = fiends[1];
        current.set_test_creature_health(surviving, 180).unwrap();
        current.set_test_creature_health(actor, 0).unwrap();
        current
            .drive_spawn_respawns(10_001_000, |_, _| true)
            .unwrap();
        current
            .drive_spawn_respawns(10_001_000 + spawn::OWNER_WINDOW_MICROS, |_, _| true)
            .unwrap();
        let warning = current.pending_respawn(point).unwrap().due_micros;
        current.drive_spawn_respawns(warning, |_, _| true).unwrap();
        assert_eq!(current.companion_snapshot(surviving).unwrap().health, 180);
        let admission = current.pending_respawn(point).unwrap().due_micros;
        current
            .drive_spawn_respawns(admission, |_, _| true)
            .unwrap();
        assert!(current.companion_snapshot(actor).is_err());
        let replacement = current
            .spawn_point_creatures()
            .into_iter()
            .find(|(spawn, _, _)| *spawn == point)
            .and_then(|(_, _, actor)| actor)
            .unwrap();
        let replacement = current.companion_snapshot(replacement).unwrap();
        assert_eq!(replacement.forge, None);
        assert_eq!((replacement.health, replacement.maximum_health), (100, 100));
        current.drive_forge_population(280_000_000).unwrap();
        assert_eq!(
            current
                .spawn_point_creatures()
                .into_iter()
                .filter_map(|(_, _, a)| a)
                .filter(|a| current.companion_snapshot(*a).unwrap().forge
                    == Some(ForgeCreature::Fiendish))
                .count(),
            2
        );
        current.drive_forge_population(280_001_000).unwrap();
        assert_eq!(
            current
                .spawn_point_creatures()
                .into_iter()
                .filter_map(|(_, _, a)| a)
                .filter(|a| current.companion_snapshot(*a).unwrap().forge
                    == Some(ForgeCreature::Fiendish))
                .count(),
            3
        );
    }
}
