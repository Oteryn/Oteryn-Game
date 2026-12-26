//! One retained outgoing-charm decision beside the original numerical cast.
use super::super::super::attack::charm_combat;
use super::*;
use crate::foundation::runtime_actor_spell_types::{
    MAX_EFFECTS, OwnerCombatChange, OwnerCombatEffect,
};
use crate::spell::delayed_execution::SpellCharmDamage;
use oteryn_gameplay_combat_rules::elite_bounty;
use oteryn_gameplay_entities::carrier::runtime_actor_spell::SpellCharmChild;
use oteryn_gameplay_progression::charm_effects::{
    CharmAttackerFacts, CharmDamageKind, CharmEffectOutcome, CharmElement, CharmHitSource,
    CharmHookEvent, CharmStateRead,
};
use oteryn_simulation_determinism::{DecisionOccurrenceId, GameplayDecisionRoot};
use sha2::{Digest, Sha256};

#[derive(Debug)]
pub(super) struct PreparedOutgoingCharms {
    pub(super) batch: OwnerCombatBatch,
    fatal_holds: Vec<(ExactActorRef, u64)>,
    pub(super) damage: Vec<SpellCharmDamage>,
    pub(super) children:
        Option<oteryn_gameplay_entities::carrier::runtime_actor_spell::QualifiedSpellChildren>,
}

pub(super) fn hit_occurrence(
    batch: &OwnerCombatBatch,
    target: ExactActorRef,
    ordinal: u16,
) -> DecisionOccurrenceId {
    let hash = Sha256::new()
        .chain_update(b"oteryn:spell-charm-hit:v1")
        .chain_update(batch.caster.placement_identity())
        .chain_update(batch.command.game_session_id().as_bytes())
        .chain_update(batch.command.command_id().get().to_be_bytes())
        .chain_update(target.placement_identity())
        .chain_update(ordinal.to_be_bytes())
        .finalize();
    let mut bytes = [0; 16];
    bytes.copy_from_slice(&hash[..16]);
    DecisionOccurrenceId::from_bytes(bytes)
}

/// The occupied tiles beside each creature a Carnage kill can start from. They can lie outside
/// the spell area, so the cast reads them next to its own footprint.
pub(super) fn carnage_tiles(
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    actor: ExactActorRef,
    roster: &[(
        ExactActorRef,
        MovementPositionSnapshot,
        Option<GameSessionId>,
    )],
    in_footprint: impl Fn(&TilePosition) -> bool,
) -> BTreeSet<TilePosition> {
    let Some(charms) = roster
        .iter()
        .find(|(present, _, _)| *present == actor)
        .and_then(|(_, _, session)| *session)
        .and_then(|session| states.charm_state(runtime, actor, session))
    else {
        return BTreeSet::new();
    };
    let creatures = || {
        roster
            .iter()
            .filter(|(_, _, session)| session.is_none())
            .map(|(creature, at, _)| (*creature, tile(at.position())))
    };
    let mut tiles = BTreeSet::new();
    for (creature, origin) in creatures().filter(|(_, at)| in_footprint(at)) {
        let carnage = runtime.companion_snapshot(creature).is_ok_and(|snapshot| {
            charms
                .assignments_for_race(&snapshot.state.policy.definition_key)
                .is_ok_and(|assigned| {
                    assigned
                        .iter()
                        .any(|charm| charm.charm_key == charm_combat::CARNAGE_KEY)
                })
        });
        if carnage {
            tiles.extend(creatures().map(|(_, at)| at).filter(|at| {
                at.floor == origin.floor
                    && at.x.abs_diff(origin.x) + at.y.abs_diff(origin.y) == 1
                    && !in_footprint(at)
            }));
        }
    }
    tiles
}

/// The facts of [`carnage_tiles`]. They only decide Carnage: the spell's own targets and sight
/// never see them, and a tile without geometry facts takes no Carnage damage.
#[allow(
    clippy::too_many_arguments,
    reason = "the existing fenced tile reader's inputs"
)]
pub(super) async fn read_carnage_tiles(
    reads: &mut CastReads<'_, '_>,
    authority: &SpellItemAuthority,
    room: &QualifiedNativeEntryRoom,
    runtime: &ChannelRuntimeV1,
    objects: &LocalObjectRuntime,
    positions: BTreeSet<TilePosition>,
) -> Result<BTreeMap<TilePosition, TileFlags>, SpellCastDisposition> {
    let mut facts = BTreeMap::new();
    for position in positions {
        if let Some((flags, _)) =
            projectile_tile(reads, authority, room, runtime, objects, position).await?
        {
            facts.insert(position, flags);
        }
    }
    Ok(facts)
}

impl PreparedNativeCombatCast {
    pub(super) fn prepare_outgoing_charms(
        &mut self,
        runtime: &ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        content: &NativeGameplayState,
        catalogue: &crate::content::charm_source::CanonicalCharmCatalogue,
        talisman: &crate::durability::task_board::BountyTalismanSnapshot,
    ) -> Result<(), Error> {
        self.outgoing_charms = PreparedOutgoingCharms::prepare(
            runtime,
            states,
            content,
            catalogue,
            talisman,
            &self.batch,
            &self.before,
            &self.creatures,
            &self.tile_facts,
        )?;
        Ok(())
    }
}

impl PreparedOutgoingCharms {
    #[allow(
        clippy::too_many_arguments,
        reason = "the same direct and due physical owner inputs"
    )]
    fn prepare(
        runtime: &ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        content: &NativeGameplayState,
        catalogue: &crate::content::charm_source::CanonicalCharmCatalogue,
        talisman: &crate::durability::task_board::BountyTalismanSnapshot,
        batch: &OwnerCombatBatch,
        before: &PlayerSpellState,
        creatures: &[crate::foundation::CompanionSnapshot],
        tile_facts: &BTreeMap<TilePosition, TileFlags>,
    ) -> Result<Option<Self>, Error> {
        if states
            .charm_state(runtime, batch.caster, batch.command.game_session_id())
            .is_none()
            || !batch.effects.iter().any(|effect| {
                runtime.contains_live_creature(effect.target)
                    && matches!(
                        effect.change,
                        OwnerCombatChange::Damage { magnitude: 1.., .. }
                            | OwnerCombatChange::DamageWithHealing { damage: 1.., .. }
                    )
            })
        {
            return Ok(None);
        }
        let root = GameplayDecisionRoot::from_bytes(content.source_digest());
        let primary = runtime.stage_spell_batch(batch)?;
        let facts = before.character_facts();
        let vitals = before.vitals();
        let mut joined = PreparedOutgoingCharms {
            batch: batch.clone(),
            fatal_holds: Vec::new(),
            damage: Vec::new(),
            children: None,
        };
        let mut children = Vec::new();
        for receipt in primary.preview_effect_receipts() {
            let Some(health) = receipt
                .health
                .filter(|health| health.applied && health.health_before > health.health_after)
            else {
                continue;
            };
            let Ok(creature) = runtime.companion_snapshot(receipt.target) else {
                continue;
            };
            if creature.state.master.is_some() || creature.state.policy.is_familiar {
                continue;
            }
            let occurrence = hit_occurrence(batch, receipt.target, receipt.sub_ordinal);
            let outcomes = charm_combat::evaluate(
                states,
                runtime,
                catalogue,
                batch.caster,
                batch.command.game_session_id(),
                &creature.state.policy.definition_key,
                &root,
                occurrence,
                CharmHookEvent::committed_hit(
                    &health,
                    CharmHitSource::CharacterAttack,
                    CharmAttackerFacts {
                        level: facts.level,
                        max_health: u64::from(vitals.max_health),
                        max_mana: u64::from(vitals.max_mana),
                    },
                    u64::try_from(creature.maximum_health).map_err(|_| Error::InvalidMagnitude)?,
                ),
            );
            for outcome in &outcomes {
                match charm_combat::effect(outcome) {
                    Some(CharmEffectOutcome::ProcDamage { damage, amount })
                        if health.health_after > 0 =>
                    {
                        joined.append_damage(
                            runtime,
                            &mut children,
                            receipt.target,
                            (outcome.charm_key.as_str(), damage, amount),
                            &root,
                            occurrence,
                            talisman,
                        )?;
                    }
                    Some(CharmEffectOutcome::ParalyseCreature { duration_ms })
                        if duration_ms == charm_combat::paralysis_duration_ms()
                            && health.health_after > 0 =>
                    {
                        if children.len() >= MAX_EFFECTS {
                            return Err(Error::TooManyEffects);
                        }
                        children.push(SpellCharmChild::Paralysis {
                            target: receipt.target,
                            root: content.source_digest(),
                            occurrence,
                        });
                    }
                    Some(CharmEffectOutcome::PreventCreatureFlee { duration_ms })
                        if health.health_after > 0 =>
                    {
                        let until = batch
                            .now_us
                            .ok_or(Error::InvalidBatch)?
                            .get()
                            .checked_add(u64::from(duration_ms) * 1000)
                            .ok_or(Error::InvalidCondition)?;
                        let ai = &mut states.monster_melee.creature_ai;
                        if ai.state(receipt.target).is_none() {
                            let definition = crate::content::ProjectV2DefinitionRef {
                                family: crate::content::ProjectV2Family::Creature,
                                key: creature.state.policy.definition_key.clone(),
                                revision: creature.state.policy.definition_revision.clone(),
                            };
                            ai.admit_native_creature(
                                runtime,
                                content,
                                receipt.target,
                                &definition,
                                batch.now_us.ok_or(Error::InvalidBatch)?.get(),
                            )
                            .map_err(|_| Error::InvalidCondition)?;
                        }
                        joined.fatal_holds.push((receipt.target, until));
                    }
                    Some(CharmEffectOutcome::AreaDamageAroundKill { damage, amount })
                        if health.health_after == 0 =>
                    {
                        // Only primary-source deaths enter here. Generated leaves never
                        // evaluate another hook, including Carnage on an elemental kill.
                        for candidate in creatures {
                            let at = candidate.position;
                            let origin = creature.position;
                            let tile = TilePosition {
                                x: at.x,
                                y: at.y,
                                floor: at.floor,
                            };
                            let legal = tile_facts.get(&tile).is_some_and(|flags| {
                                flags.present
                                    && !flags.floor_change
                                    && !flags.solid
                                    && !flags.protection
                            });
                            if candidate.actor != receipt.target
                                && candidate.health > 0
                                && candidate.state.master.is_none()
                                && !candidate.state.policy.is_familiar
                                && crate::monster_summon::current_source_creature_role(
                                    runtime,
                                    candidate.actor,
                                )
                                .is_ok_and(|role| role.is_ordinary())
                                && candidate.state.policy.flags.attackable
                                && legal
                                && runtime.is_tibiadrome(candidate.actor)
                                    == runtime.is_tibiadrome(batch.caster)
                                && at.floor == origin.floor
                                && ((at.x == origin.x && at.y.abs_diff(origin.y) == 1)
                                    || (at.y == origin.y && at.x.abs_diff(origin.x) == 1))
                            {
                                let child_occurrence =
                                    hit_occurrence(batch, candidate.actor, receipt.sub_ordinal);
                                joined.append_damage(
                                    runtime,
                                    &mut children,
                                    candidate.actor,
                                    (outcome.charm_key.as_str(), damage, amount),
                                    &root,
                                    child_occurrence,
                                    talisman,
                                )?;
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        joined.set_children(runtime, children)?;
        Ok(Some(joined))
    }
}

impl PreparedOutgoingCharms {
    fn set_children(
        &mut self,
        runtime: &ChannelRuntimeV1,
        children: Vec<SpellCharmChild>,
    ) -> Result<(), Error> {
        let mut binding: Value =
            serde_json::from_slice(&self.batch.binding).map_err(|_| Error::InvalidBatch)?;
        binding
            .as_object_mut()
            .ok_or(Error::InvalidBatch)?
            .remove("source_charm_children");
        self.batch.binding = serde_json::to_vec(&binding).map_err(|_| Error::InvalidBatch)?;
        self.children = if children.is_empty() {
            None
        } else {
            Some(oteryn_gameplay_entities::carrier::runtime_actor_spell::QualifiedSpellChildren::bind(runtime, &mut self.batch, children)?)
        };
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn append_damage(
        &mut self,
        runtime: &ChannelRuntimeV1,
        children: &mut Vec<SpellCharmChild>,
        target: ExactActorRef,
        proc: (&str, CharmDamageKind, u64),
        root: &GameplayDecisionRoot,
        occurrence: DecisionOccurrenceId,
        talisman: &crate::durability::task_board::BountyTalismanSnapshot,
    ) -> Result<(), Error> {
        let (key, damage, amount) = proc;
        // Ask the actual staged physical owner, including every prior child and
        // native HP callback. There is no parallel HP simulation or mutable runtime.
        self.set_children(runtime, children.clone())?;
        let preview = match &self.children {
            Some(proof) => runtime.stage_spell_batch_with_children(&self.batch, proof)?,
            None => runtime.stage_spell_batch(&self.batch)?,
        };
        if preview
            .preview_effect_receipts()
            .iter()
            .rev()
            .find(|effect| effect.target == target && effect.health.is_some())
            .and_then(|effect| effect.health)
            .is_some_and(|health| health.health_after == 0)
        {
            return Ok(());
        }
        let snapshot = runtime.companion_snapshot(target)?;
        let mut amount = u32::try_from(amount).map_err(|_| Error::InvalidMagnitude)?;
        if damage.reduced_by_armor {
            let draw = oteryn_simulation_determinism::deterministic_decision_u64(
                root,
                occurrence,
                "charm.spell-armor",
                0,
            )
            .map_err(|_| Error::InvalidMagnitude)?;
            amount = oteryn_gameplay_combat_rules::resolution::player_armor_mitigated(
                crate::combat_attack::AttackConstants::checked_in()
                    .ok_or(Error::InvalidMagnitude)?,
                amount,
                snapshot.state.policy.armor.ok_or(Error::InvalidMagnitude)?,
                draw,
            );
        }
        if !damage.ignores_resistances {
            let element = match damage.element {
                CharmElement::Physical => "physical",
                CharmElement::Fire => "fire",
                CharmElement::Earth => "earth",
                CharmElement::Energy => "energy",
                CharmElement::Ice => "ice",
                CharmElement::Holy => "holy",
                CharmElement::Death => "death",
            };
            amount = u32::try_from(
                oteryn_gameplay_combat_rules::resolution::creature_damage_response(
                    &snapshot.state.policy,
                    i64::from(amount),
                    element,
                )
                .ok_or(Error::InvalidMagnitude)?,
            )
            .map_err(|_| Error::InvalidMagnitude)?;
        }
        if talisman.elite(&snapshot.state.policy.definition_key) {
            amount = elite_bounty::outgoing(amount);
        }
        if amount == 0 {
            return Ok(());
        }
        if children.len() >= MAX_EFFECTS {
            return Err(Error::TooManyEffects);
        }
        let sub_ordinal =
            u16::try_from(MAX_EFFECTS + children.len()).map_err(|_| Error::TooManyEffects)?;
        children.push(SpellCharmChild::Damage(OwnerCombatEffect {
            target,
            sub_ordinal,
            change: OwnerCombatChange::Damage {
                target_atom: runtime.creature_spell_target_atom(target)?,
                magnitude: i64::from(amount),
            },
        }));
        self.damage.push(SpellCharmDamage {
            target,
            sub_ordinal,
            element: damage.element,
            key: key.to_owned(),
        });
        Ok(())
    }

    pub(super) fn validate_fatal_holds(&self, states: &ChannelSpellStates) -> Result<(), Error> {
        if self
            .fatal_holds
            .iter()
            .any(|(actor, _)| states.monster_melee.creature_ai.state(*actor).is_none())
        {
            return Err(Error::SnapshotChanged);
        }
        Ok(())
    }

    pub(super) fn install_fatal_holds(&self, states: &mut ChannelSpellStates) {
        for (actor, until) in &self.fatal_holds {
            states
                .monster_melee
                .creature_ai
                .apply_fatal_hold(*actor, *until);
        }
    }
}

/// SQL-qualified cardinal candidate tiles, retained alongside the first due numbers.
#[allow(
    clippy::too_many_arguments,
    reason = "the existing fenced tile reader's inputs"
)]
pub(in crate::gameplay_transport) async fn due_candidates(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
    runtime: &ChannelRuntimeV1,
    room: &QualifiedNativeEntryRoom,
    objects: &LocalObjectRuntime,
    batch: &OwnerCombatBatch,
) -> Result<Vec<(crate::foundation::CompanionSnapshot, bool)>, SpellCastDisposition> {
    // Only the creatures straight beside a hit creature can take a Carnage kill's damage, so
    // nobody else is read, and nobody else's later step makes the due batch stale.
    let mut beside = BTreeMap::new();
    for effect in &batch.effects {
        let Ok(hit) = runtime.companion_snapshot(effect.target) else {
            continue;
        };
        let origin = hit.position;
        let around = runtime
            .positioned_actors_near(origin, 1)
            .map_err(|_| SpellCastDisposition::Rejected)?;
        for (actor, at, session) in around.iter() {
            let at = at.position();
            if session.is_none()
                && at.floor == origin.floor
                && at.x.abs_diff(origin.x) + at.y.abs_diff(origin.y) == 1
            {
                beside.insert(actor.actor_local_id(), *actor);
            }
        }
    }
    let mut candidates = Vec::with_capacity(beside.len());
    for actor in beside.into_values() {
        let snapshot = runtime
            .companion_snapshot(actor)
            .map_err(|_| SpellCastDisposition::Rejected)?;
        let at = snapshot.position;
        let flags = read_tile(
            tx,
            authority,
            room,
            runtime,
            objects,
            TilePosition {
                x: at.x,
                y: at.y,
                floor: at.floor,
            },
        )
        .await?;
        let legal = flags.present && !flags.floor_change && !flags.solid && !flags.protection;
        candidates.push((snapshot, legal));
    }
    Ok(candidates)
}

/// Called only after the real timer has sealed this exact due batch.
pub(in crate::gameplay_transport) fn prepare_due_children(
    runtime: &ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    content: &NativeGameplayState,
    catalogue: &crate::content::charm_source::CanonicalCharmCatalogue,
    batch: &OwnerCombatBatch,
    inputs: &crate::spell::delayed_execution::DueSpellAugments,
) -> Result<crate::spell::delayed_execution::DueSpellChildren, Error> {
    if !runtime.qualified_deferred_batch(batch) {
        return Err(Error::InvalidBatch);
    }
    let before = states
        .get(runtime, batch.caster, batch.command.game_session_id())
        .ok_or(Error::SnapshotChanged)?
        .clone();
    let mut creatures = Vec::new();
    let mut tiles = BTreeMap::new();
    for (snapshot, legal) in &inputs.candidates {
        if runtime.companion_snapshot(snapshot.actor)? != *snapshot {
            return Err(Error::SnapshotChanged);
        }
        creatures.push(snapshot.clone());
        let at = snapshot.position;
        tiles.insert(
            TilePosition {
                x: at.x,
                y: at.y,
                floor: at.floor,
            },
            TileFlags {
                present: *legal,
                protection: false,
                solid: false,
                floor_change: false,
                projectile: false,
            },
        );
    }
    Ok(PreparedOutgoingCharms::prepare(
        runtime,
        states,
        content,
        catalogue,
        &inputs.talisman,
        batch,
        &before,
        &creatures,
        &tiles,
    )?
    .map_or_else(Default::default, |prepared| {
        crate::spell::delayed_execution::DueSpellChildren {
            proof: prepared.children,
            fatal_holds: prepared.fatal_holds,
            damage: prepared.damage,
        }
    }))
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::*;
    use crate::durability::task_board::BountyTalismanSnapshot;
    use crate::foundation::runtime_actor_spell_types::SpellOccurrenceBinding;
    use crate::foundation::{CharacterLease, CommandId, CommandRef};
    use oteryn_gameplay_quests::quest::task_board::full::{
        BountyStatus, BountyTask, TaskBoardData,
    };

    #[test]
    fn elite_spell_charm_child_scales_damage_only_for_the_task_race() -> Result<(), Error> {
        let (mut runtime, bindings, attributes) =
            crate::spell_magnitude_owner_tests::native_weapon_damage_fixture(None);
        let source = attributes.binding;
        let target = &bindings[1];
        runtime.bind_attacker_lease(
            source.actor,
            source.session,
            CharacterLease::new(source.character, source.lease_generation)
                .map_err(|_| Error::InvalidBatch)?,
        )?;
        let mut prepared = PreparedOutgoingCharms {
            batch: OwnerCombatBatch {
                caster: source.actor,
                attacker: source.character,
                current_lease_generation: source.lease_generation,
                command: CommandRef::new(
                    source.session,
                    CommandId::new(1).map_err(|_| Error::InvalidBatch)?,
                ),
                occurrence: SpellOccurrenceBinding {
                    id: "spell-batch:elite-charm".into(),
                    revisions: ["rules:1", "content:1", "world:1", "formula:1", "sim:1"]
                        .map(str::to_owned),
                },
                binding: b"{}".to_vec(),
                anchor: None,
                now_us: Some(SemanticTimeMicros::from_micros(100_000)),
                now_ms: 100,
                effects: vec![OwnerCombatEffect {
                    target: target.actor,
                    sub_ordinal: 0,
                    change: OwnerCombatChange::Damage {
                        target_atom: target.target_atom.clone(),
                        magnitude: 1,
                    },
                }],
                deferred: None,
            },
            fatal_holds: vec![],
            damage: vec![],
            children: None,
        };
        let mut board = TaskBoardData::default();
        board.bounty.state = BountyStatus::Active;
        for (race, expected) in [("fixture:qualified", 7), ("fixture:other", 10)] {
            board.bounty.active = Some(BountyTask {
                content_generation: None,
                rarity_bonus_raised_grade: None,
                race: race.into(),
                required: 25,
                current: 0,
                elite: true,
                dust: 0,
                experience: 0,
                points: 0,
                grade: 0,
                difficulty: 0,
                slot: 0,
            });
            let talisman = BountyTalismanSnapshot::from_board(&board, &BTreeMap::new(), false);
            let mut children = vec![];
            prepared.append_damage(
                &runtime,
                &mut children,
                target.actor,
                (
                    "fixture:charm",
                    CharmDamageKind {
                        element: CharmElement::Physical,
                        ignores_resistances: true,
                        reduced_by_armor: false,
                    },
                    10,
                ),
                &GameplayDecisionRoot::from_bytes([1; 32]),
                DecisionOccurrenceId::from_bytes([2; 16]),
                &talisman,
            )?;
            assert!(
                matches!(
                    children.as_slice(),
                    [SpellCharmChild::Damage(OwnerCombatEffect {
                        change: OwnerCombatChange::Damage { magnitude, .. },
                        ..
                    })] if *magnitude == expected
                ),
                "{race}: expected {expected} damage, got {children:?}"
            );
        }
        Ok(())
    }
}
