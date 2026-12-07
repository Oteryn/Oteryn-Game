//! Assert the authored Drome facts on the composed wave's opponents.
use super::{TestResult, debug};
use crate::foundation::{ChannelRuntimeV1, ExactActorRef};

pub(super) use oteryn_gameplay_content::content::native_gameplay::test_support::drome_wave::fixture_policies;
use oteryn_gameplay_entities::ConditionType;

const EXPECTED: [(&str, i64); 5] = [
    ("oteryn:creature.domestikion", 1100),
    ("oteryn:creature.hoodinion", 1173),
    ("oteryn:creature.mearidion", 1246),
    ("oteryn:creature.murmillion", 1613),
    ("oteryn:creature.scissorion", 1393),
];

pub(super) fn assert_wave(
    runtime: &ChannelRuntimeV1,
    targets: &[ExactActorRef],
    wave: u32,
) -> TestResult {
    for &target in targets {
        let snapshot = runtime.companion_snapshot(target).map_err(debug)?;
        let key = &snapshot.state.policy.definition_key;
        let (_, expected) = EXPECTED
            .iter()
            .find(|(native, _)| *native == key.as_str())
            .ok_or_else(|| {
                format!("Drome spawned an opponent outside the five native keys: {key}")
            })?;
        let policy = &snapshot.state.policy;
        assert!(
            policy
                .condition_immunities
                .contains(&ConditionType::Paralysis),
            "{key}"
        );
        assert!(
            !policy.flags.illusionable && !policy.summonable && !policy.convinceable,
            "{key}"
        );
        assert_eq!(
            (snapshot.health, snapshot.maximum_health),
            (*expected, *expected),
            "{key} in wave {wave}"
        );
    }
    Ok(())
}

pub(super) fn assert_outfits(
    runtime: &ChannelRuntimeV1,
    targets: &[ExactActorRef],
) -> TestResult {
    const SOURCE: &str = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../tools/content-schema/native-gameplay/tibiadrome-source-profile.json"
    ));
    let source: serde_json::Value = serde_json::from_str(SOURCE)?;
    let pool = source["pool"].as_array().ok_or("Drome source pool")?;
    assert_eq!(pool.len(), EXPECTED.len());
    let mut outfits = std::collections::BTreeMap::new();
    for row in pool {
        let name = row["name"].as_str().ok_or("Drome name")?;
        let key = format!("oteryn:creature.{}", name.to_ascii_lowercase());
        let look = row["look_type"].as_u64().ok_or("Drome look type")?;
        let policy = runtime.companion_policy(&key).map_err(debug)?;
        assert_eq!(policy.outfit_appearance().map(u64::from), Some(look), "{key}");
        assert!(outfits.insert(key, look).is_none());
    }
    for &target in targets {
        let actor = runtime.companion_snapshot(target).map_err(debug)?;
        assert_eq!(
            Some(&u64::from(actor.state.outfit_look_type)),
            outfits.get(&actor.state.policy.definition_key),
            "the spawned opponent must carry its native outfit"
        );
    }
    Ok(())
}

pub(super) async fn assert_combat(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    harness: &super::Harness,
    player: ExactActorRef,
    session: crate::foundation::GameSessionId,
    record: &crate::durability::tibiadrome::Record,
    selection: [oteryn_gameplay_entities::runtime_actor_carrier::tibiadrome_modifiers::DromeModifier;
        2],
    targets: &[ExactActorRef],
) -> TestResult {
    use super::super::srx3_native_source_cast_fixtures::settle_monster_melee_at;
    use oteryn_gameplay_entities::runtime_actor_carrier::tibiadrome_modifiers::DromeCreatureRole;

    let mut now = owner.owner_now().get();
    {
        let mut runtime = owner.runtime.lock().await;
        for &target in targets {
            runtime.remove_arena_opponent(target).map_err(debug)?;
        }
    }
    for role in DromeCreatureRole::ALL {
        let (opponent, mana, field_at) = {
            let mut runtime = owner.runtime.lock().await;
            let at = runtime
                .read_actor_position(player)
                .map_err(debug)?
                .position();
            let cell = [(0, -1), (1, 0), (0, 1), (-1, 0)]
                .into_iter()
                .map(|(dx, dy)| crate::foundation::MovementLocalPosition {
                    x: at.x + dx,
                    y: at.y + dy,
                    floor: at.floor,
                })
                .find(|cell| {
                    crate::gameplay_transport::arena_match::walkable(owner, &runtime, *cell)
                        && runtime.native_summon_cell_free(*cell)
                })
                .ok_or("walkable cell next to the Drome participant")?;
            let opponent = runtime
                .spawn_arena_opponent(role.key(), cell, |_, _| Some(true))
                .map_err(debug)?;
            runtime
                // The lowest authored Death Missile roll at wave 24 exceeds its
                // wave-zero cap, so a live cast can distinguish scaled damage.
                .scale_tibiadrome_opponent(
                    opponent,
                    if role == DromeCreatureRole::Mearidion { 24 } else { record.wave },
                )
                .map_err(debug)?;
            runtime
                .bind_tibiadrome_modifiers(opponent, record.run, selection)
                .map_err(debug)?;
            assert!(
                runtime
                    .begin_drome_native_wave(opponent, now)
                    .map_err(debug)?
            );
            let mut states = owner.states.spell_states.lock().await;
            states
                .apply_health_gain(&runtime, player, session, 10_000)
                .ok_or("Drome health")?;
            let vitals = states
                .get(&runtime, player, session)
                .ok_or("Drome player")?
                .vitals();
            (opponent, vitals.mana, at)
        };
        if role == DromeCreatureRole::Domestikion {
            seed_magic_wall(owner, harness, field_at).await?;
        }
        let mut damage = false;
        let mut mana_drain = false;
        let mut invisible = false;
        let mut revealed_by_attack = false;
        let mut paralyze = false;
        for _ in 0..26 {
            let before = {
                let runtime = owner.runtime.lock().await;
                let mut states = owner.states.spell_states.lock().await;
                states
                    .apply_health_gain(&runtime, player, session, 10_000)
                    .ok_or("Drome health")?;
                states
                    .get(&runtime, player, session)
                    .ok_or("Drome player")?
                    .vitals()
            };
            now += 500_000;
            settle_monster_melee_at(owner, now).await?;
            let runtime = owner.runtime.lock().await;
            let states = owner.states.spell_states.lock().await;
            let after = states
                .get(&runtime, player, session)
                .ok_or("Drome player")?
                .vitals();
            let hit = after.health < before.health;
            assert!(
                after.health > 0,
                "{} unexpectedly defeated the test player",
                role.key()
            );
            damage |= hit;
            mana_drain |= after.mana < mana;
            let hidden = runtime
                .actor_conditions(opponent, None)
                .map_err(debug)?
                .invisible_at(now);
            revealed_by_attack |= invisible && !hidden && hit;
            invisible |= hidden;
            paralyze |= states
                .get(&runtime, player, session)
                .ok_or("Drome player")?
                .owned_conditions()
                .speed_delta()
                < 0;
        }
        assert!(damage, "{} delivered no native damage", role.key());
        {
            let states = owner.states.spell_states.lock().await;
            // Entry 0 is delegated to the melee owner and the last entry goes to
            // the Item owner. These entries must reach the real spell owner.
            let spells = match role {
                DromeCreatureRole::Domestikion => 4,
                DromeCreatureRole::Hoodinion => 5,
                DromeCreatureRole::Mearidion => 3,
                DromeCreatureRole::Murmillion => 2,
                DromeCreatureRole::Scissorion => 1,
            };
            for entry in 1..=spells {
                if (role, entry) == (DromeCreatureRole::Hoodinion, 2) {
                    let chain = states
                        .monster_chains
                        .as_ref()
                        .and_then(|chains| chains.retained_attack_hit_for_test(opponent, entry))
                        .ok_or("Hoodinion's fire chain delivered no hit")?;
                    assert!(chain.targets.iter().any(|(target, hit)| {
                        *target == player
                            && hit.as_ref().is_ok_and(|hit| {
                                hit.damage.is_some_and(|damage| damage.applied > 0)
                            })
                    }));
                    continue;
                }
                let cast = states
                    .monster_spells
                    .retained_attack_outcome_for_test(opponent, entry)
                    .ok_or_else(|| format!("{} did not execute native spell {entry}", role.key()))?;
                assert!(cast.requested > 0, "{} spell {entry}", role.key());
                if (role, entry) == (DromeCreatureRole::Mearidion, 1) {
                    assert!(
                        cast.requested > 250,
                        "the wave-24 death missile must exceed the unscaled 250 damage cap"
                    );
                }
            }
        }
        if role == DromeCreatureRole::Domestikion {
            assert!(mana_drain, "Domestikion drained no mana");
            let removed: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM game_spell_item_receipts
                 WHERE spell_production_key = 'oteryn:ability.creature.domestikion.clear-fields'
                 AND operation_count = 1)",
            )
            .fetch_one(&harness.pool)
            .await?;
            assert!(
                removed,
                "the native field-clearing cast did not retire its wall"
            );
        }
        if role == DromeCreatureRole::Scissorion {
            assert!(
                invisible && revealed_by_attack,
                "Scissorion did not hide and reveal on attack"
            );
        }
        if role == DromeCreatureRole::Murmillion {
            assert!(
                paralyze,
                "Murmillion did not paralyze the current participant"
            );
        }
        owner
            .runtime
            .lock()
            .await
            .remove_arena_opponent(opponent)
            .map_err(debug)?;
    }
    Ok(())
}

async fn seed_magic_wall(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    harness: &super::Harness,
    at: crate::foundation::MovementLocalPosition,
) -> TestResult {
    let (ground, generation) = {
        let runtime = owner.runtime.lock().await;
        let room = owner.rooms().gate_monster_ai().ok_or("Drome combat room")?;
        (
            crate::durability::native_world_items::SpellGroundTarget::for_native_tile_read(
                room, &runtime, at,
            )?,
            runtime.binding().scope_generation().get().to_string(),
        )
    };
    let mut tx = harness.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "WITH seeded AS (
             INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,
                definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id)
             VALUES('00000000-0000-7000-8000-00000000d20e',encode($1,'hex')::uuid,
                'Item','oteryn:item.tibia.i2128','definition-r1',1,1,'00000000-0000-7000-8000-00000000d20e')
             RETURNING item_instance_id
         )
         INSERT INTO game_item_ground_locations(item_instance_id,world_id,channel_id,
            runtime_scope_ownership_generation,spatial_position,corpse_ref,map_revision,
            content_revision,native_room_placement_context,stack_ordinal)
         SELECT item_instance_id,encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3::text::numeric,
            $4,convert_to('W17 wall fixture','UTF8'),$5,$6,$7,nextval('game_item_ground_stack_ordinal_seq')
         FROM seeded",
    )
    .bind(owner.world_id.as_bytes().as_slice())
    .bind(owner.channel_id.as_bytes().as_slice())
    .bind(generation)
    .bind(ground.spatial_position)
    .bind(ground.map_revision)
    .bind(ground.content_revision)
    .bind(ground.placement_context)
    .execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}
