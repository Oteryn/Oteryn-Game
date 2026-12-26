//! One retained outgoing-charm decision beside the original numerical cast.
use super::*;
#[cfg(test)]
#[allow(unused_imports)]
use crate::foundation::runtime_actor_spell_types::{OwnerCombatChange, OwnerCombatEffect};
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_entities::carrier::runtime_actor_spell::SpellCharmChild;
#[cfg(test)]
use oteryn_gameplay_progression::charm_effects::CharmStateRead;
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_progression::charm_effects::{CharmDamageKind, CharmElement};
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_simulation_determinism::{DecisionOccurrenceId, GameplayDecisionRoot};
use sha2::Digest;

#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::native_combat_cast::outgoing_charms::PreparedOutgoingCharms;
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::native_combat_cast::outgoing_charms::{prepare_due_children};
pub(super) use oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::native_combat_cast::outgoing_charms::{carnage_tiles};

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
