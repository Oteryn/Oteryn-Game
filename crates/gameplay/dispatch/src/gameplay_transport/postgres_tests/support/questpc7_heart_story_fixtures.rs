use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use super::fixture::{Harness, debug};

use super::{AdmittedSession, ComposedFreshAdmission, TestResult};

use oteryn_gameplay_quests::quest::world_callbacks::Position;

use super::questpc7_ferumbras_fixtures::{guardian, step, use_at, value, walk};

use oteryn_gameplay_quests::quest::world_callbacks::Callback;

use oteryn_protocol_oteryn::world_object::UseDisposition;

use oteryn_protocol_oteryn::world_spatial::StepDirection;

const QUEST: &str = "oteryn:quest.heart_of_destruction_quest";

const TRACK: &str = "oteryn:quest-progress/questpc7/heart/programme";

fn track(name: &str) -> String {
    format!("oteryn:quest-progress/questpc7/heart/{name}")
}

fn callbacks() -> TestResult<Vec<Callback>> {
    Ok(oteryn_gameplay_quests::quest::world_callbacks::load()
        .map_err(debug)?
        .into_iter()
        .filter(|c| c.quest == QUEST && c.key.starts_with("oteryn:quest-callback/questpc7-heart-"))
        .collect())
}

fn callback<'a>(rows: &'a [Callback], name: &str) -> TestResult<&'a Callback> {
    rows.iter()
        .find(|c| c.key == format!("oteryn:quest-callback/questpc7-heart-{name}"))
        .ok_or_else(|| format!("missing native Grimvale interaction {name}").into())
}

pub(super) fn objects() -> TestResult<Vec<(Position, u16)>> {
    let rows = callbacks()?;
    let mut cells = std::collections::BTreeMap::new();
    for c in &rows {
        for p in c.selector.position.into_iter().chain(c.teleport) {
            for x in p.x - 2..=p.x + 2 {
                for y in p.y - 2..=p.y + 2 {
                    cells.entry((x, y, p.floor)).or_insert(100);
                }
            }
        }
    }
    for c in &rows {
        let p = c.selector.position.ok_or("position")?;
        cells.insert(
            (p.x, p.y, p.floor),
            c.selector.appearance.ok_or("appearance")?,
        );
    }
    for o in oteryn_gameplay_quests::quest::death_objectives::load()
        .map_err(debug)?
        .iter()
        .filter(|o| o.quest == QUEST)
    {
        let guardian = o.guardian.as_ref().ok_or("guardian")?;
        let wave_positions = guardian.linked_waves.iter().flat_map(|waves| {
            waves.companions.iter().chain(std::iter::once(&waves.gate)).map(|spawn| spawn.position)
        });
        for p in guardian.positions().chain(wave_positions) {
            cells.entry((p.x, p.y, p.floor)).or_insert(100);
        }
    }
    Ok(cells
        .into_iter()
        .map(|((x, y, floor), appearance)| (Position { x, y, floor }, appearance))
        .collect())
}

/// Binds the authored waves to a boss that the test placed, as the guardian owner does.
async fn bind_waves(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    boss: crate::foundation::ExactActorRef,
    waves: &oteryn_gameplay_quests::quest::death_objectives::LinkedWaves,
) -> TestResult {
    let spawn = |child: &oteryn_gameplay_quests::quest::death_objectives::WaveSpawn| {
        (
            child.creature.clone(),
            super::quest_world_callbacks_fixtures::local(child.position),
        )
    };
    owner
        .runtime
        .lock()
        .await
        .bind_linked_waves(
            boss,
            oteryn_gameplay_entities::LinkedWavePlan {
                thresholds: waves.thresholds.clone(),
                companions: waves.companions.iter().map(spawn).collect(),
                gate: spawn(&waves.gate),
                heal: waves.heal,
            },
        )
        .map_err(debug)?;
    Ok(())
}

async fn exercise_waves(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    boss: crate::foundation::ExactActorRef,
    objective: &oteryn_gameplay_quests::quest::death_objectives::DeathObjective,
) -> TestResult {
    use crate::foundation::{CommandId, CommandRef, OwnerDamageCommand};
    let plan = objective
        .guardian
        .as_ref()
        .and_then(|guardian| guardian.linked_waves.as_ref())
        .ok_or("authored linked waves")?;
    let mut runtime = owner.runtime.lock().await;
    let player = admitted.runtime_actor.ok_or("player")?;
    let session = admitted.game_session_id;
    let now = owner.owner_now().get();
    let maximum = runtime
        .companion_policy(&objective.creature)
        .map_err(debug)?
        .maximum_health;
    let attack = |runtime: &mut crate::foundation::ChannelRuntimeV1,
                  target,
                  key: &str,
                  damage,
                  command|
     -> TestResult<_> {
        runtime
            .borrow_exact_actor_commit_at_us(now)
            .commit_swing_damage_for_bound_attacker(
                target,
                player,
                CommandRef::new(session, CommandId::new(command).map_err(debug)?),
                1,
                OwnerDamageCommand {
                    target: key.as_bytes(),
                    occurrence: session.as_bytes(),
                    binding: b"questpc7-heart-linked-waves",
                    damage,
                },
            )
            .map_err(debug)
    };
    let gate_actors = |runtime: &crate::foundation::ChannelRuntimeV1| -> TestResult<Vec<_>> {
        Ok(runtime
            .current_live_creature_census()
            .map_err(debug)?
            .into_iter()
            .filter(|actor| {
                runtime.matches_live_creature_identity(*actor, plan.gate.creature.as_bytes())
            })
            .collect())
    };
    let tick = |runtime: &mut crate::foundation::ChannelRuntimeV1| {
        crate::gameplay_transport::encounter_phases::tick_linked_waves(
            runtime,
            &owner.movement_cells,
        );
    };
    tick(&mut runtime);
    assert!(gate_actors(&runtime)?.is_empty());
    for (stage, threshold) in plan.thresholds.iter().enumerate() {
        let command = 28_000 + u64::try_from(stage)? * 3;
        let before = i64::try_from(runtime.live_creature_health(boss).ok_or("live boss")?)?;
        let at_threshold = maximum * i64::from(*threshold) / 100;
        let hit = attack(
            &mut runtime,
            boss,
            &objective.creature,
            before - at_threshold,
            command,
        )?;
        assert_eq!(
            (hit.health_before, hit.health_after),
            (before, at_threshold)
        );
        tick(&mut runtime);
        let [gate] = gate_actors(&runtime)?
            .try_into()
            .map_err(|_| "one wave gate")?;
        assert_eq!(
            runtime.read_actor_position(gate).map_err(debug)?.position(),
            super::quest_world_callbacks_fixtures::local(plan.gate.position)
        );
        for spawn in &plan.companions {
            assert!(
                runtime
                    .positioned_melee_census()
                    .map_err(debug)?
                    .iter()
                    .any(|(actor, at, _)| {
                        at.position()
                            == super::quest_world_callbacks_fixtures::local(spawn.position)
                            && runtime
                                .matches_live_creature_identity(*actor, spawn.creature.as_bytes())
                    })
            );
        }
        tick(&mut runtime);
        assert_eq!(gate_actors(&runtime)?, vec![gate]);
        let healed = attack(&mut runtime, boss, &objective.creature, 1, command + 1)?;
        assert!(
            ((at_threshold + i64::from(plan.heal.0)).min(maximum)
                ..=(at_threshold + i64::from(plan.heal.1)).min(maximum))
                .contains(&healed.health_before)
        );
        assert_eq!(healed.health_after, healed.health_before - 1);
        let replay = attack(&mut runtime, boss, &objective.creature, 1, command + 1)?;
        assert!(!replay.applied);
        assert_eq!(
            runtime.live_creature_health(boss),
            Some(u64::try_from(healed.health_after)?)
        );
        if stage == 0 {
            let environmental = runtime
                .borrow_exact_actor_commit_at_us(now)
                .commit_damage(
                    boss,
                    OwnerDamageCommand {
                        target: objective.creature.as_bytes(),
                        occurrence: b"questpc7-heart-environment",
                        binding: b"questpc7-heart-environment\0damage",
                        damage: 1,
                    },
                )
                .map_err(debug)?;
            assert!(environmental.applied);
            assert_eq!(environmental.health_before, healed.health_after);
            assert_eq!(environmental.health_after, healed.health_after - 1);
        }
        let gate_health = i64::try_from(runtime.live_creature_health(gate).ok_or("live gate")?)?;
        assert_eq!(
            attack(
                &mut runtime,
                gate,
                &plan.gate.creature,
                gate_health,
                command + 2
            )?
            .health_after,
            0
        );
    }
    assert!(gate_actors(&runtime)?.is_empty());
    Ok(())
}

async fn carried(h: &Harness, item: u32) -> TestResult<i64> {
    Ok(sqlx::query_scalar("SELECT coalesce(sum(i.quantity),0)::bigint FROM game_item_instances i JOIN game_item_container_entries e USING(item_instance_id) WHERE e.character_id=encode($1,'hex')::uuid AND i.lifecycle=1 AND i.definition_production_key=$2").bind(super::fixture::id(41).as_slice()).bind(format!("oteryn:item.tibia.i{item}")).fetch_one(&h.pool).await?)
}

async fn facts(h: &Harness) -> TestResult<(i64, i64, Option<String>)> {
    let achievement:i64=sqlx::query_scalar("SELECT count(*) FROM game_account_achievements WHERE achievement_key='oteryn:achievement/ender_of_the_end'").fetch_one(&h.pool).await?;
    let completed:Option<String>=sqlx::query_scalar::<_,Option<String>>("SELECT completed_character_revision::text FROM game_character_quest_states WHERE character_id=encode($1,'hex')::uuid AND quest_key=$2").bind(super::fixture::id(41).as_slice()).bind(QUEST).fetch_optional(&h.pool).await?.flatten();
    Ok((carried(h, 22721).await?, achievement, completed))
}

async fn at(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    a: &AdmittedSession,
    p: Position,
) -> TestResult {
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(a.runtime_actor.ok_or("actor")?)
            .map_err(debug)?
            .position(),
        super::quest_world_callbacks_fixtures::local(p),
        "exact native destination"
    );
    Ok(())
}

async fn click(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    c: &Callback,
) -> TestResult<UseDisposition> {
    use_at(
        owner,
        a,
        c.selector.position.ok_or("position")?,
        c.selector.appearance.ok_or("appearance")?,
    )
    .await
}

async fn passage(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    c: &Callback,
) -> TestResult {
    walk(owner, a, c.selector.position.ok_or("position")?).await?;
    at(owner, a, c.teleport.ok_or("teleport")?).await
}

// Independent native-service fixtures, not production map edits or quest-state seeds.
pub(super) fn native_items() -> [(Position, u32); 2] {
    [
        (
            Position {
                x: 33025,
                y: 31368,
                floor: -8,
            },
            25060,
        ),
        (
            Position {
                x: 32201,
                y: 32303,
                floor: -6,
            },
            25060,
        ),
    ]
}

async fn stock(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    a: &AdmittedSession,
    item: &str,
    count: u16,
    nonce: u64,
) -> TestResult {
    let f = owner
        .current_quest_fence(a.game_session_id)
        .await
        .map_err(|()| "fence")?
        .ok_or("fence")?;
    super::quest_world_callbacks_fixtures::input_item(
        owner,
        f.item_fence(),
        &oteryn_gameplay_quests::quest::world_callbacks::Offering {
            position: Position {
                x: 33025,
                y: 31367,
                floor: -8,
            },
            item: item.into(),
            count,
        },
        nonce,
        true,
    )
    .await
}

async fn money(h: &Harness) -> TestResult<i64> {
    Ok(sqlx::query_scalar("SELECT coalesce(sum(i.quantity*CASE i.definition_production_key WHEN 'oteryn:item.tibia.i3031' THEN 1 WHEN 'oteryn:item.tibia.i3035' THEN 100 WHEN 'oteryn:item.tibia.i3043' THEN 10000 ELSE 0 END),0)::bigint FROM game_item_instances i JOIN game_item_container_entries e USING(item_instance_id) WHERE e.character_id=encode($1,'hex')::uuid AND i.lifecycle=1").bind(super::fixture::id(41).as_slice()).fetch_one(&h.pool).await?)
}

async fn imbue(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
) -> TestResult<oteryn_protocol_oteryn::imbuement::ImbuementResult> {
    use oteryn_protocol_oteryn::imbuement::{ImbuementAction, ImbuementResult};
    let reference = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .and_then(|n| n.item_index())
        .and_then(|i| i.definition_ref("Item", "oteryn:item.tibia.i3264", "definition-r1"))
        .ok_or("native sword reference")?;
    let f = owner
        .current_quest_fence(a.game_session_id)
        .await
        .map_err(|()| "fence")?
        .ok_or("fence")?;
    a.item_fence = Some(f.item_fence());
    let (next, status, reply) = super::imbuement_fixtures::exchange(
        owner,
        reference,
        *a,
        a.continuity.next_command_id,
        Some(ImbuementAction::Apply {
            slot: 0,
            imbuement: 2,
        }),
        true,
    )
    .await?;
    *a = next;
    assert_ne!(
        status,
        oteryn_protocol_oteryn::CommandStatus::DuplicateReplay
    );
    let result = reply.ok_or("native imbuement reply")?.result;
    assert!(
        matches!(
            result,
            ImbuementResult::RequirementNotMet | ImbuementResult::Ok
        ),
        "unexpected service result {result:?}"
    );
    Ok(result)
}

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    use oteryn_protocol_oteryn::imbuement::{CAPABILITY_IMBUE_V1, ImbuementResult};
    let version: String = sqlx::query_scalar("SHOW server_version")
        .fetch_one(&h.pool)
        .await?;
    eprintln!("QUESTPC7_HEART_STORY POSTGRES_STARTED version={version}");
    super::questpc7_native_deaths_fixtures::prepare_native_hunter(owner, a).await?;
    let rows = callbacks()?;
    let entry = callback(&rows, "entry")?;
    let mut selected = a.continuity.selected_capabilities.as_slice().to_vec();
    selected.extend([3, 4, 6, 11, 12, 14, 15, 18, CAPABILITY_IMBUE_V1]);
    selected.sort_unstable();
    selected.dedup();
    let offered = crate::gameplay_transport::appearance_change::offer::offered(
        owner.offered_capabilities(),
        owner.appearance_available(),
    );
    a.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(&offered, &selected)
            .ok_or("native capabilities")?;
    assert_eq!(value(owner, a, TRACK).await?, -1);
    assert_eq!(facts(h).await?, (0, 0, None));
    // Normal service inputs use fenced native MINT and custody; no Heart tool/reward/progress is seeded.
    stock(owner, a, "oteryn:item.tibia.i3264", 1, 28100).await?;
    stock(owner, a, "oteryn:item.tibia.i3043", 25, 28101).await?;
    let recipe =
        oteryn_gameplay_items::imbuement::imbuement_recipe(1, 3).ok_or("Powerful Strike")?;
    assert_eq!(recipe.apply_gold, 250000);
    for (i, (key, count)) in recipe.materials.iter().enumerate() {
        stock(
            owner,
            a,
            key,
            u16::try_from(*count)?,
            28102 + u64::try_from(i)?,
        )
        .await?;
    }
    // Shrine access itself is given, so the refusal below is about the Powerful Strike knowledge.
    let character = a.item_fence.ok_or("item fence")?.character_id;
    super::imbuement_fixtures::seed_shrine_knowledge(&h.pool, character.as_bytes()).await?;
    let before_money = money(h).await?;
    assert_eq!(
        imbue(owner, a).await?,
        ImbuementResult::RequirementNotMet,
        "a source shrine, valid sword, all materials and fee cannot substitute for earned knowledge"
    );
    assert_eq!(money(h).await?, before_money);
    let initial: i64 = sqlx::query_scalar("SELECT count(*) FROM game_item_imbuements")
        .fetch_one(&h.pool)
        .await?;
    assert_eq!(initial, 0);
    for (key, count) in recipe.materials {
        let id: u32 = key.rsplit('i').next().ok_or("id")?.parse()?;
        assert_eq!(carried(h, id).await?, i64::from(*count));
    }
    let premium = owner.premium_coordinator;
    owner.premium_coordinator = None;
    walk(owner, a, entry.selector.position.ok_or("entry")?).await?;
    assert_eq!(value(owner, a, TRACK).await?, -1);
    owner.premium_coordinator = premium;
    step(owner, a, StepDirection::West).await?;
    passage(owner, a, entry).await?;
    assert_eq!(value(owner, a, TRACK).await?, 0);
    let device = callback(&rows, "destabilizer")?;
    assert_eq!(click(owner, a, device).await?, UseDisposition::Committed);
    at(owner, a, device.teleport.ok_or("Anomaly approach")?).await?;
    assert_eq!(value(owner, a, TRACK).await?, 1);
    for (i, name) in [
        "anomaly",
        "rupture",
        "realityquake",
        "eradicator",
        "outburst",
        "world_devourer",
    ]
    .iter()
    .enumerate()
    {
        owner.refresh_quest_session(a.game_session_id, false).await;
        let objective = oteryn_gameplay_quests::quest::death_objectives::load()
            .map_err(debug)?
            .iter()
            .find(|o| o.key == format!("oteryn:quest-death/questpc7-heart-{name}"))
            .ok_or("objective")?;
        let post = objective.guardian.as_ref().ok_or("guardian")?;
        // Only the Outburst has no lever; the boss rooms own the other fights.
        let target = if *name == "outburst" {
            guardian(owner, post.position)
                .await?
                .ok_or_else(|| format!("native {name}"))?
        } else {
            super::questpc7_ferumbras_fixtures::admit_room_boss(
                owner,
                &objective.creature,
                post.position,
            )
            .await?
        };
        if let Some(waves) = &post.linked_waves {
            bind_waves(owner, target, waves).await?;
        }
        if objective.guardian.as_ref().is_some_and(|guardian| guardian.linked_waves.is_some()) {
            exercise_waves(owner, a, target, objective).await?;
        }
        super::questpc7_native_deaths_fixtures::lethal_creature(
            owner,
            a,
            target,
            29000 + u64::try_from(i)?,
            &format!("oteryn:creature.{name}"),
        )
        .await?;
        assert_eq!(value(owner, a, &track(&format!("boss_{i}"))).await?, 1);
        passage(owner, a, callback(&rows, &format!("passage-{i}"))?).await?;
        assert_eq!(
            value(owner, a, &track("passages")).await?,
            i64::try_from(i + 1)?
        );
    }
    assert_eq!(value(owner, a, TRACK).await?, 2);
    assert_eq!(facts(h).await?, (0, 0, None));
    let [yana] = super::classic_quests_fixtures::install(owner, a, ["oteryn:npc.yana"]).await?;
    let mut sequence = a.continuity.next_command_id;
    let premium = owner.premium_coordinator;
    owner.premium_coordinator = None;
    super::questpc7_outfit_items_fixtures::talk(owner, a, yana, &mut sequence, "worth").await?;
    assert_eq!(facts(h).await?, (0, 0, None));
    assert_eq!(value(owner, a, TRACK).await?, 2);
    owner.premium_coordinator = premium;
    let mut sequence = a.continuity.next_command_id;
    super::questpc7_outfit_items_fixtures::talk(owner, a, yana, &mut sequence, "worth").await?;
    assert_eq!(value(owner, a, TRACK).await?, 3);
    let earned = facts(h).await?;
    assert_eq!((earned.0, earned.1), (5, 1));
    assert!(earned.2.is_some());
    let mut sequence = a.continuity.next_command_id;
    super::questpc7_outfit_items_fixtures::talk(owner, a, yana, &mut sequence, "worth").await?;
    assert_eq!(facts(h).await?, earned, "repeat cannot duplicate rewards");
    let premium = owner.premium_coordinator;
    owner.premium_coordinator = None;
    assert_eq!(imbue(owner, a).await?, ImbuementResult::RequirementNotMet);
    assert_eq!(money(h).await?, before_money);
    owner.premium_coordinator = premium;
    assert_eq!(
        imbue(owner, a).await?,
        ImbuementResult::Ok,
        "earned native Powerful Strike applies through the real shrine writer"
    );
    assert_eq!(money(h).await?, before_money - 250000);
    for (key, _) in recipe.materials {
        let id: u32 = key.rsplit('i').next().ok_or("id")?.parse()?;
        assert_eq!(carried(h, id).await?, 0);
    }
    let applied: (i16, i16, i64) =
        sqlx::query_as("SELECT slot,category,remaining_ms FROM game_item_imbuements")
            .fetch_one(&h.pool)
            .await?;
    assert_eq!(applied, (0, 0, 72_000_000));
    assert_eq!(facts(h).await?, earned);
    eprintln!(
        "QUESTPC7_HEART_STORY six native bosses, five tokens, achievement, completion and real250000-gold Powerful Strike with earned knowledge PASS"
    );
    Ok(())
}
