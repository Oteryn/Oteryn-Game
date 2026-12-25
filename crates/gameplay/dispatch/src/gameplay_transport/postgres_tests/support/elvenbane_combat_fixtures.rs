use super::annihilator_combat::{KNIGHT_POTION, PALADIN_POTION};
use super::{AdmittedSession, ComposedFreshAdmission, TestResult, fixture::debug};
use oteryn_gameplay_world::map::view::MapFacts;

use crate::foundation::MovementLocalPosition;
use oteryn_protocol_oteryn::attack::*;

const ORC_SHAMAN_SPAWN: MovementLocalPosition = MovementLocalPosition {
    x: 32590,
    y: 31647,
    floor: 4,
};

pub(super) async fn scenario(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    member: &mut AdmittedSession,
    pool: &sqlx::PgPool,
    all_defenders: bool,
    complete: bool,
    relog: bool,
) -> TestResult {
    let started = std::time::Instant::now();
    let version: i32 = sqlx::query_scalar("SELECT current_setting('server_version_num')::int")
        .fetch_one(pool)
        .await?;
    eprintln!("ELVENBANE_WIRE_COMBAT POSTGRES_CASE_OBSERVED server_version_num={version}");
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .visible_entities()
            .creatures
            .len(),
        6,
        "the normal source activation owner must realize all six native defenders"
    );
    super::elvenbane_route_fixtures::exploration(owner, member, pool, relog).await?;
    let target = {
        let runtime = owner.runtime.lock().await;
        runtime
            .visible_entities()
            .creatures
            .into_iter()
            .find(|row| {
                runtime
                    .creature_spawn_cell(row.actor)
                    .is_some_and(|at| (at.x, at.y, at.floor) == (32590, 31645, 5))
            })
            .ok_or("actual source Dragon")?
    };
    let potion = if all_defenders {
        PALADIN_POTION
    } else {
        KNIGHT_POTION
    };
    fight(
        owner,
        member,
        target.actor,
        target.generation,
        potion,
        1200,
        ChaseMode::Chase,
    )
    .await?;
    let fence = owner
        .current_quest_fence(member.game_session_id)
        .await
        .map_err(|()| "fence")?
        .ok_or("session")?;
    let tracks: Vec<(String,i64)> = sqlx::query_as("SELECT track_key,value FROM game_character_quest_tracks WHERE character_id=encode($1,'hex')::uuid AND track_key=ANY($2::text[]) ORDER BY track_key")
        .bind(fence.character_id.as_bytes().as_slice())
        .bind(vec!["oteryn:quest-progress/elvenbane/phase","oteryn:quest-progress/elvenbane/native-defenders/dragon"])
        .fetch_all(pool).await?;
    assert_eq!(
        tracks,
        vec![
            (
                "oteryn:quest-progress/elvenbane/native-defenders/dragon".into(),
                1
            ),
            ("oteryn:quest-progress/elvenbane/phase".into(), 3)
        ],
        "wire lethal damage must earn both exact-origin and recipe Dragon progress"
    );
    if relog {
        super::elvenbane_journey_fixtures::journal(owner, member, 3, 0).await?;
    }
    if all_defenders {
        upper_defenders(owner, member).await?;
        let goals = oteryn_gameplay_quests::quest::native_kill_goals::load().map_err(debug)?;
        let counters: Vec<_> = goals.iter().map(|goal| goal.counter.clone()).collect();
        let earned: i64 = sqlx::query_scalar("SELECT count(*) FROM game_character_quest_tracks WHERE character_id=encode($1,'hex')::uuid AND track_key=ANY($2::text[]) AND value=1")
            .bind(fence.character_id.as_bytes().as_slice()).bind(counters).fetch_one(pool).await?;
        assert_eq!(
            earned, 6,
            "all six source-native defenders must be earned through actual wire combat"
        );
        let mut expected: Vec<(String, i64)> =
            oteryn_gameplay_quests::quest::kill_objectives::OBJECTIVES
                .iter()
                .filter_map(|rule| rule.counter.map(|(key, cap)| (key.to_owned(), cap)))
                .collect();
        expected.sort();
        let keys: Vec<_> = expected.iter().map(|(key, _)| key.clone()).collect();
        let recipe: Vec<(String, i64)> = sqlx::query_as("SELECT track_key,value FROM game_character_quest_tracks WHERE character_id=encode($1,'hex')::uuid AND track_key=ANY($2::text[]) ORDER BY track_key")
            .bind(fence.character_id.as_bytes().as_slice()).bind(keys).fetch_all(pool).await?;
        assert_eq!(
            recipe, expected,
            "every actual upper source kill must also earn its recipe objective"
        );
    }
    if relog {
        super::elvenbane_journey_fixtures::journal(owner, member, 3, 4).await?;
    }
    if complete {
        super::elvenbane_treasure_fixtures::complete(owner, member, pool, relog).await?;
    }
    eprintln!(
        "ELVENBANE_WIRE_COMBAT POSTGRES_CASE_COMPLETED source_dragon=earned source_defenders=6 upper_defenders={all_defenders} elapsed_ms={}",
        started.elapsed().as_millis()
    );
    Ok(())
}

pub(super) async fn fight(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    member: &mut AdmittedSession,
    target: crate::foundation::ExactActorRef,
    generation: u64,
    potion: &str,
    heal_at_missing: u32,
    chase: ChaseMode,
) -> TestResult {
    fight_and_locate(
        owner,
        member,
        target,
        generation,
        potion,
        heal_at_missing,
        chase,
    )
    .await
    .map(|_| ())
}

pub(super) async fn fight_and_locate(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    member: &mut AdmittedSession,
    target: crate::foundation::ExactActorRef,
    generation: u64,
    potion: &str,
    heal_at_missing: u32,
    chase: ChaseMode,
) -> TestResult<MovementLocalPosition> {
    assert_full_health(owner, target).await?;
    finish_and_locate(
        owner,
        member,
        target,
        generation,
        potion,
        heal_at_missing,
        chase,
    )
    .await
}

pub(super) async fn assert_full_health(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    target: crate::foundation::ExactActorRef,
) -> TestResult {
    let initial = owner
        .runtime
        .lock()
        .await
        .companion_snapshot(target)
        .map_err(debug)?;
    assert_eq!(
        initial.health, initial.maximum_health,
        "full native policy health before attacks"
    );
    Ok(())
}

/// [`fight_and_locate`] for a target that an earlier, interrupted fight may have wounded.
pub(super) async fn finish_and_locate(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    member: &mut AdmittedSession,
    target: crate::foundation::ExactActorRef,
    generation: u64,
    potion: &str,
    heal_at_missing: u32,
    chase: ChaseMode,
) -> TestResult<MovementLocalPosition> {
    let death_position = lethal_position(
        owner,
        member,
        target,
        generation,
        potion,
        heal_at_missing,
        chase,
    )
    .await?;
    let outcome = owner.drain_kill_rewards(member.game_session_id).await;
    assert!(
        matches!(
            outcome,
            crate::gameplay_transport::kill_reward::DrainOutcome::Drained
        ),
        "ordinary native XP/corpse/loot settlement: {outcome:?}"
    );
    Ok(death_position)
}

pub(super) async fn fight_until_lethal(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    member: &mut AdmittedSession,
    target: crate::foundation::ExactActorRef,
    generation: u64,
    potion: &str,
    heal_at_missing: u32,
    chase: ChaseMode,
) -> TestResult {
    assert_full_health(owner, target).await?;
    lethal_position(
        owner,
        member,
        target,
        generation,
        potion,
        heal_at_missing,
        chase,
    )
    .await
    .map(|_| ())
}

async fn lethal_position(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    member: &mut AdmittedSession,
    target: crate::foundation::ExactActorRef,
    generation: u64,
    potion: &str,
    heal_at_missing: u32,
    chase: ChaseMode,
) -> TestResult<MovementLocalPosition> {
    ComposedFreshAdmission::with_fixture_attack_turns(Box::pin(fight_using_owner_turns(
        owner,
        member,
        target,
        generation,
        potion,
        heal_at_missing,
        chase,
    )))
    .await
}

async fn fight_using_owner_turns(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    member: &mut AdmittedSession,
    target: crate::foundation::ExactActorRef,
    generation: u64,
    potion: &str,
    heal_at_missing: u32,
    chase: ChaseMode,
) -> TestResult<MovementLocalPosition> {
    let player = member.runtime_actor.ok_or("player")?;
    super::annihilator_combat::command(
        owner,
        member,
        COMMAND_TYPE_FIGHT_MODES_INTENT,
        encode_fight_modes_intent(&FightModes {
            fight_mode: FightMode::Offensive,
            chase,
            ..FightModes::DEFAULT
        }),
    )
    .await?;
    let entity = oteryn_protocol_oteryn::world_spatial_entities::EntityRef {
        identity: target.placement_identity(),
        generation,
    };
    let attack = encode_attack_target_intent(Some(&entity)).map_err(debug)?;
    if chase == ChaseMode::Chase {
        // The target may have walked out of view since the test placed the player. A player
        // walks up to it before selecting it.
        let (player_at, target_at) = {
            let runtime = owner.runtime.lock().await;
            (
                runtime
                    .read_actor_position(player)
                    .map_err(debug)?
                    .position(),
                runtime
                    .read_actor_position(target)
                    .map_err(debug)?
                    .position(),
            )
        };
        if player_at.floor == target_at.floor
            && (player_at.x.abs_diff(target_at.x) > 7 || player_at.y.abs_diff(target_at.y) > 5)
        {
            super::desert_earned_route_fixtures::walk_to_adjacent(owner, member, target_at).await?;
        }
    }
    super::annihilator_combat::command(
        owner,
        member,
        COMMAND_TYPE_ATTACK_TARGET_INTENT,
        attack.clone(),
    )
    .await?;
    let mut death_position = None;
    let mut dealt_damage = false;
    let mut last_target_at = None;
    let mut swings_without_damage = 0;
    for _ in 0..512 {
        // A target that flees out of view is dropped, and the chase ends with it. A player
        // walks up to it and selects it again.
        if chase == ChaseMode::Chase && swings_without_damage >= 16 {
            swings_without_damage = 0;
            let (player_at, target_at) = {
                let runtime = owner.runtime.lock().await;
                (
                    runtime
                        .read_actor_position(player)
                        .map_err(debug)?
                        .position(),
                    runtime
                        .read_actor_position(target)
                        .map_err(debug)?
                        .position(),
                )
            };
            if player_at.floor == target_at.floor {
                let dx = player_at.x.abs_diff(target_at.x);
                let dy = player_at.y.abs_diff(target_at.y);
                if dx.max(dy) > 1 {
                    super::desert_earned_route_fixtures::walk_to_adjacent(owner, member, target_at)
                        .await?;
                }
                super::annihilator_combat::command(
                    owner,
                    member,
                    COMMAND_TYPE_ATTACK_TARGET_INTENT,
                    attack.clone(),
                )
                .await?;
            }
        }
        if chase == ChaseMode::Stand {
            // The Shaman can retreat again after the first hit. Follow its live
            // position with wire steps so the next shot has no intervening tile.
            let (player_at, target_at) = {
                let runtime = owner.runtime.lock().await;
                (
                    runtime
                        .read_actor_position(player)
                        .map_err(debug)?
                        .position(),
                    runtime
                        .read_actor_position(target)
                        .map_err(debug)?
                        .position(),
                )
            };
            let dx = player_at.x.abs_diff(target_at.x);
            let dy = player_at.y.abs_diff(target_at.y);
            if dx.max(dy) > 1 {
                super::desert_earned_route_fixtures::walk_to_adjacent(owner, member, target_at)
                    .await
                    .map_err(|error| {
                        format!("approaching the Orc Shaman at {target_at:?}: {error}")
                    })?;
            }
        } else {
            // The connection scheduler normally drives chase separately from swings.
            owner.chase_step_now(player, member.game_session_id).await;
        }
        owner
            .refresh_attack_weapon(player, member.game_session_id)
            .await;
        let before = {
            let runtime = owner.runtime.lock().await;
            // Keep the pre-swing position: a lethal hit may retire the slot.
            if let Ok(at) = runtime.read_actor_position(target) {
                last_target_at = Some(at.position());
            }
            runtime
                .companion_snapshot(target)
                .map(|s| s.health)
                .unwrap_or(0)
        };
        owner.drain_auto_attacks().await;
        let after = owner
            .runtime
            .lock()
            .await
            .companion_snapshot(target)
            .map(|s| s.health)
            .unwrap_or(0);
        dealt_damage |= after < before;
        swings_without_damage = if after < before {
            0
        } else {
            swings_without_damage + 1
        };
        owner.drain_monster_melee().await;
        let runtime = owner.runtime.lock().await;
        let states = owner.states.spell_states.lock().await;
        assert!(
            !states.is_dead(player),
            "native defenders killed the participant"
        );
        let state = states
            .get(&runtime, player, member.game_session_id)
            .ok_or("player state")?;
        let max_health = state.character_facts().max_health;
        let heal = max_health - state.health >= heal_at_missing.max(max_health / 2);
        drop(states);
        let remaining = runtime
            .companion_snapshot(target)
            .map(|s| s.health)
            .unwrap_or(0);
        if remaining == 0 {
            death_position = runtime
                .read_actor_position(target)
                .map(|at| at.position())
                .ok()
                .or(last_target_at);
        }
        drop(runtime);
        if remaining == 0 {
            assert!(
                owner
                    .states
                    .attack
                    .lock()
                    .await
                    .kills()
                    .has_session(member.game_session_id),
                "native lethal damage must emit the real reward occurrence"
            );
            break;
        }
        if heal {
            owner.clock_origin = owner
                .clock_origin
                .checked_sub(std::time::Duration::from_secs(2))
                .ok_or("potion cooldown")?;
            super::annihilator_combat::heal(owner, member, potion).await?;
        }
        owner.clock_origin = owner
            .clock_origin
            .checked_sub(std::time::Duration::from_millis(
                crate::ai_think::CREATURE_THINK_INTERVAL_MILLIS,
            ))
            .ok_or("clock")?;
    }
    assert!(
        death_position.is_some() && dealt_damage,
        "actual wire attacks must kill the full-health source defender"
    );
    death_position.ok_or_else(|| "lethal attack position missing".into())
}

async fn upper_defenders(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    member: &mut AdmittedSession,
) -> TestResult {
    use oteryn_gameplay_quests::quest::world_callbacks::Position;
    use oteryn_protocol_oteryn::world_object::{UseDisposition, WorldObjectTarget};
    use oteryn_protocol_oteryn::world_spatial::StepDirection::North;
    super::desert_earned_route_fixtures::walk_to(
        owner,
        member,
        Position {
            x: 32593,
            y: 31644,
            floor: -5,
        },
    )
    .await?;
    let ladder = {
        let map = owner.bundle_map().ok_or("source map")?;
        let key = crate::map::view::placement_key(
            crate::map::overlay::TilePos {
                x: 32593,
                y: 31643,
                floor: -5,
            },
            1,
        )
        .ok_or("source upper ladder")?;
        let mut placement = map.overlay.base().digest().to_vec();
        placement.extend_from_slice(&key.to_be_bytes());
        WorldObjectTarget {
            placement,
            expected_revision: map.facts.object_revision(key),
        }
    };
    assert_eq!(
        super::annihilator_route_fixtures::use_target(owner, member, &ladder).await?,
        UseDisposition::Committed,
        "ascend the actual source ladder through ordinary USE"
    );
    for floor in [4, 3] {
        if floor == 3 {
            super::desert_earned_route_fixtures::walk_to(
                owner,
                member,
                Position {
                    x: 32588,
                    y: 31644,
                    floor: -4,
                },
            )
            .await?;
            super::desert_earned_route_fixtures::step(owner, member, North).await?;
        }
        let targets = {
            let runtime = owner.runtime.lock().await;
            let at = runtime
                .read_actor_position(member.runtime_actor.ok_or("player")?)
                .map_err(debug)?
                .position();
            assert_eq!(
                at.floor, floor,
                "normal source ladder/stairs must reach each defender floor"
            );
            let mut targets: Vec<_> = runtime
                .visible_entities()
                .creatures
                .into_iter()
                .filter_map(|row| {
                    let origin = runtime.creature_spawn_cell(row.actor)?;
                    (origin.floor == floor).then_some((row, origin))
                })
                .collect();
            // Pull the Shaman on arrival. Fighting the Mage first gives the
            // Shaman time to fill both approaches with native snake summons.
            targets.sort_by_key(|(row, origin)| {
                (*origin != ORC_SHAMAN_SPAWN, row.actor.placement_identity())
            });
            assert_eq!(
                targets.len(),
                if floor == 4 { 2 } else { 3 },
                "exact original native source cohort"
            );
            targets
        };
        for (target, origin) in targets {
            let chase = if origin == ORC_SHAMAN_SPAWN {
                ChaseMode::Stand
            } else {
                ChaseMode::Chase
            };
            fight(
                owner,
                member,
                target.actor,
                target.generation,
                PALADIN_POTION,
                1200,
                chase,
            )
            .await?;
        }
    }
    Ok(())
}
