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

/// Half-second rounds of one opponent's fight.
const MINIMUM_ROUNDS: usize = 26;
const MAXIMUM_ROUNDS: usize = 240;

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
                    .begin_drome_native_wave(opponent, now, at)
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
        let mut was_hidden = false;
        let mut revealed_by_attack = false;
        let mut paralyze = false;
        // Entry 0 is delegated to the melee owner and the last entry goes to
        // the Item owner. These entries must reach the real spell owner.
        let spells = match role {
            DromeCreatureRole::Domestikion => 4,
            DromeCreatureRole::Hoodinion => 5,
            DromeCreatureRole::Mearidion => 3,
            DromeCreatureRole::Murmillion => 2,
            DromeCreatureRole::Scissorion => 1,
        };
        for round in 0..MAXIMUM_ROUNDS {
            // A beam misses while the opponent stands diagonally to the player, and so
            // does the plus-shaped field-clearing area. Its steps follow the content
            // digest, so the fight goes on until every authored effect had its turn.
            let effects_seen = match role {
                DromeCreatureRole::Domestikion => {
                    round >= MINIMUM_ROUNDS
                        && mana_drain
                        && wall_state(&harness.pool).await? == RETIRED_WALL
                }
                DromeCreatureRole::Murmillion => paralyze,
                DromeCreatureRole::Scissorion => invisible && revealed_by_attack,
                DromeCreatureRole::Hoodinion | DromeCreatureRole::Mearidion => true,
            };
            if round >= MINIMUM_ROUNDS && damage && effects_seen {
                let states = owner.states.spell_states.lock().await;
                let every_spell_was_cast = (1..=spells).all(|entry| {
                    if (role, entry) == (DromeCreatureRole::Hoodinion, 2) {
                        states.monster_chains.as_ref().is_some_and(|chains| {
                            chains
                                .retained_attack_hit_for_test(opponent, entry)
                                .is_some()
                        })
                    } else {
                        states
                            .monster_spells
                            .retained_attack_outcome_for_test(opponent, entry)
                            .is_some()
                    }
                });
                if every_spell_was_cast {
                    break;
                }
            }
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
            revealed_by_attack |= was_hidden && !hidden && hit;
            was_hidden = hidden;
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
                if role == DromeCreatureRole::Scissorion {
                    assert_eq!(
                        cast.source_critical.map(|event| event.bonus_basis_points),
                        Some(2500),
                        "Scissorion's poison hit must carry its native critical policy"
                    );
                }
            }
        }
        if role == DromeCreatureRole::Domestikion {
            assert!(mana_drain, "Domestikion drained no mana");
            assert_eq!(
                wall_state(&harness.pool).await?,
                RETIRED_WALL,
                "the native field-clearing cast did not retire its wall"
            );
        }
        if role == DromeCreatureRole::Scissorion {
            assert!(invisible, "Scissorion did not become invisible in combat");
            assert!(revealed_by_attack, "Scissorion's attack did not reveal it");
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

const WALL: &str = "00000000-0000-7000-8000-00000000d20e";

/// Lifecycle, quantity, revision, still on the ground, field-clearing receipts.
type WallState = (i16, i64, i64, bool, i64);
const RETIRED_WALL: WallState = (2, 0, 2, false, 1);

async fn wall_state(pool: &sqlx::PgPool) -> Result<WallState, sqlx::Error> {
    sqlx::query_as(
        "SELECT i.lifecycle,i.quantity,i.state_revision::bigint,
            EXISTS (SELECT 1 FROM game_item_ground_locations g
                WHERE g.item_instance_id=i.item_instance_id),
            (SELECT count(*) FROM game_spell_item_receipts r
             JOIN game_spell_item_lines l USING(transaction_id)
             WHERE r.spell_production_key='oteryn:ability.creature.domestikion.clear-fields'
               AND l.operation_kind=2 AND l.item_instance_id=i.item_instance_id)
         FROM game_item_instances i WHERE i.item_instance_id=$1::text::uuid",
    )
    .bind(WALL)
    .fetch_one(pool)
    .await
}

async fn seed_magic_wall(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    harness: &super::Harness,
    at: crate::foundation::MovementLocalPosition,
) -> TestResult {
    let policy = owner
        .active_generation
        .and_then(|active| active.native_gameplay())
        .and_then(|native| native.item_policy_for_source_id(2128))
        .ok_or("native Magic Wall policy")?;
    let (blocks_movement, blocks_projectile) =
        oteryn_gameplay_items::native_world_items::source_barrier_collision(policy)
            .ok_or("native Magic Wall collision")?;
    let (ground, generation, content_digest) = {
        let runtime = owner.runtime.lock().await;
        let room = owner.rooms().gate_monster_ai().ok_or("Drome combat room")?;
        (
            crate::durability::native_world_items::SpellGroundTarget::for_native_tile_read(
                room, &runtime, at,
            )?,
            runtime.binding().scope_generation().get().to_string(),
            runtime.content_pin().server_artifact_digest(),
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
             VALUES($8::text::uuid,encode($1,'hex')::uuid,
                'Item','oteryn:item.tibia.i2128','definition-r1',1,1,$8::text::uuid)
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
    .bind(WALL)
    .execute(&mut *tx).await?;
    // Seed the wall's original placement line, which the native tile reader
    // uses to qualify movement and projectile flags for live Ground Items.
    sqlx::query(
        "INSERT INTO game_spell_item_lines(transaction_id,ordinal,operation_kind,item_instance_id,
            definition_family,definition_production_key,definition_revision,quantity_before,
            quantity_after,state_revision_before,world_id,channel_id,spatial_position,
            map_revision,content_revision,placement_context,content_generation_digest,
            blocks_movement,blocks_projectile,immovable_block_solid)
         SELECT i.minted_transaction_id,1,1,i.item_instance_id,i.definition_family,
            i.definition_production_key,i.definition_revision_ref,0,1,0,g.world_id,g.channel_id,
            g.spatial_position,g.map_revision,g.content_revision,g.native_room_placement_context,
            $2,$3,$4,false
         FROM game_item_instances i JOIN game_item_ground_locations g USING(item_instance_id)
         WHERE i.item_instance_id=$1::text::uuid",
    )
    .bind(WALL)
    .bind(content_digest.as_slice())
    .bind(blocks_movement)
    .bind(blocks_projectile)
    .execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}
