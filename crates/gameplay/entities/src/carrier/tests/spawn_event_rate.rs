#[test]
fn rapid_respawn_schedules_eligible_home_spawns_at_additive_rates()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_gameplay_content::content::daily_boost::DailyBoostSelection;
    use oteryn_gameplay_content::content::native_gameplay::callback_native_policy_fixture_at;
    use oteryn_gameplay_foundation::scheduled_events::{Schedule, content_schedule, test_clock};

    const RAT: &str = "canary:creature/rat";
    const BOSS: &str = "oteryn:creature.morgaroth";
    const CORRUPTOR: &str = "oteryn:creature.the_corruptor";
    const MUGLEX: &str = "oteryn:creature.muglex_clan_assassin";
    // Tibia news 8881, at Oteryn's August server saves (06:00 Berlin).
    const START: i64 = 1_786_075_200;
    const END: i64 = 1_786_334_400;
    // Tibia news 9068, at Oteryn's December opening server save.
    const DECEMBER_START: i64 = 1_796_360_400;
    const LEGACY_START: i64 = 1_893_456_000;
    let legacy = Schedule::parse(
        r#"{"events":[{"name":"Rapid Respawn Weekend","startdate":"01/01/2030",
            "enddate":"01/02/2030","ingame":{"spawnrate":500}}]}"#,
    )
    .map_err(|err| format!("{err:?}"))?;
    let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../content/spells.manifest.json");
    let spawns: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(
        manifest.with_file_name("world/spawns/spawns-12000-13999.json"),
    )?)?;
    let home_spawn = |key: &str| -> Result<_, Box<dyn std::error::Error>> {
        let home = spawns["records"]
            .as_array()
            .ok_or("spawn records")?
            .iter()
            .filter_map(|record| record["declaration"]["points"].as_array())
            .flatten()
            .find(|point| point["creature"] == key)
            .ok_or("Dawnport home spawn")?;
        let cell = &home["cell"];
        let position = (
            i32::try_from(cell["x"].as_i64().ok_or("spawn x")?)?,
            i32::try_from(cell["y"].as_i64().ok_or("spawn y")?)?,
            i16::try_from(cell["floor"].as_i64().ok_or("spawn floor")?)?,
        );
        let delay = home["respawn_ms"].as_u64().ok_or("spawn delay")? * 1_000;
        Ok((position, delay))
    };
    let native = callback_native_policy_fixture_at(&manifest).map_err(|err| format!("{err:?}"))?;
    let policies = native.policies();
    let mut mismatches = Vec::new();
    for (now, key, improved, boosted, factor) in [
        (START - 1, RAT, false, false, 1),
        (START, RAT, false, false, 5),
        (START, RAT, true, false, 7),
        (START, RAT, false, true, 7),
        (END - 1, RAT, true, true, 9),
        (END - 1, BOSS, false, false, 1),
        (END, RAT, true, true, 4),
        (DECEMBER_START - 1, MUGLEX, true, false, 1),
        (DECEMBER_START, CORRUPTOR, true, false, 1),
        (DECEMBER_START, "oteryn:creature.despair", true, false, 1),
        (
            DECEMBER_START,
            "oteryn:creature.makeshift_home",
            true,
            false,
            1,
        ),
        (DECEMBER_START, MUGLEX, false, false, 5),
        (DECEMBER_START, MUGLEX, true, false, 7),
        (LEGACY_START, RAT, true, false, 7),
        (LEGACY_START, RAT, false, true, 7),
        (LEGACY_START, RAT, true, true, 9),
        (LEGACY_START, BOSS, false, false, 1),
    ] {
        let schedule = if now == LEGACY_START {
            &legacy
        } else {
            content_schedule()
        };
        let _clock = test_clock::set(schedule.clone(), now);
        let blocked_retry = now == LEGACY_START && improved && boosted;
        let world = WorldId::decode(&uuid_v7(20))?;
        let pin = ChannelContentPin::from_activation(
            world,
            1,
            policies.source_digest(),
            [2; 32],
            [3; 32],
            [4; 32],
            (0, 0, 7),
        );
        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            world,
            ChannelId::decode(&uuid_v7(21))?,
            node(22),
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            8,
            pin,
        )?;
        runtime.install_companion_policies(policies.clone())?;
        let health = runtime.companion_policy(key)?.maximum_health;
        let (position, delay) = if matches!(key, CORRUPTOR | MUGLEX) {
            home_spawn(key)?
        } else {
            ((DEN.x, DEN.y, DEN.floor), SPAWN_DELAY)
        };
        runtime.realize_spawn_definitions(vec![
            SpawnDefinition::new(vec![position], 1, delay, SPAWN_RETRY, key.into(), health)?
                .with_blockable(blocked_retry),
        ])?;
        if boosted {
            runtime.install_daily_boost(DailyBoostSelection {
                reset_epoch: 0,
                creature: RAT.into(),
                boss: BOSS.into(),
            })?;
        }
        runtime.apply_cyclopedia_respawn(
            |_| improved,
            |key| policies.cyclopedia_respawn_eligible(key),
        )?;
        let (point, _, live) = runtime.spawn_point_creatures()[0];
        kill_creature(&mut runtime, live.ok_or("live home spawn")?);
        runtime.drive_spawn_respawns(0, reference_view)?;
        let actual = runtime.pending_respawn(point).map(|p| p.due_micros);
        let expected = delay / factor;
        if actual != Some(expected) {
            mismatches.push((now, key, improved, boosted, expected, actual));
        }
        if blocked_retry {
            place_player(
                &mut runtime,
                40,
                MovementLocalPosition {
                    x: 0,
                    y: 0,
                    floor: DEN.floor,
                },
            );
            let due = delay / factor;
            assert_eq!(
                runtime.drive_spawn_respawns(due, reference_view)?.blocked,
                1
            );
            assert_eq!(
                runtime.pending_respawn(point).map(|p| p.due_micros),
                Some(due + delay / factor)
            );
        }
    }
    assert!(mismatches.is_empty(), "{mismatches:?}");
    Ok(())
}

const EVENT_TEST_RAT: &str = "canary:creature/rat";

fn event_test_runtime(blockable: bool) -> Result<ChannelRuntimeV1, Box<dyn std::error::Error>> {
    use oteryn_gameplay_content::content::native_gameplay::callback_native_policy_fixture_at;

    let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../content/spells.manifest.json");
    let native = callback_native_policy_fixture_at(&manifest).map_err(|err| format!("{err:?}"))?;
    let definition = SpawnDefinition::new(
        vec![(DEN.x, DEN.y, DEN.floor), (DEN.x, DEN.y - 1, DEN.floor)],
        2,
        SPAWN_DELAY,
        SPAWN_RETRY,
        EVENT_TEST_RAT.into(),
        20,
    )?;
    let mut runtime = spawned_runtime(definition.with_blockable(blockable));
    let mut policies = native.policies().clone();
    policies.bind_qualified_outer_artifact(runtime.content_pin().server_artifact_digest())?;
    runtime.install_companion_policies(policies)?;
    Ok(runtime)
}

/// W05d: a scheduled event spawn rate scales the respawn delay the real drive schedules
/// (`delay * 100 / rate`, Crystal `spawn_monster.cpp:443-458`) only inside its window.
#[test]
fn w05d_an_event_spawn_rate_scales_the_scheduled_respawn_only_inside_its_window()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_gameplay_foundation::scheduled_events::{Schedule, test_clock};
    // 2030-01-01T00:00:00Z and 2030-01-02T23:59:59Z.
    const START: i64 = 1_893_456_000;
    const END: i64 = 1_893_628_799;
    let due_at = |schedule: &Schedule, now| -> Result<_, Box<dyn std::error::Error>> {
        let _clock = test_clock::set(schedule.clone(), now);
        let mut runtime = event_test_runtime(false)?;
        let dead = den_creature(&runtime).expect("live rat");
        kill_creature(&mut runtime, dead);
        runtime
            .drive_spawn_respawns(1_000, reference_view)
            .expect("drive");
        let point = runtime.spawn_point_creatures()[0].0;
        Ok(runtime.pending_respawn(point).map(|p| p.due_micros))
    };
    assert_eq!(
        due_at(
            oteryn_gameplay_foundation::scheduled_events::content_schedule(),
            START - 1
        )?,
        Some(1_000 + SPAWN_DELAY)
    );
    for (rate, factor) in [(200, 2), (500, 5)] {
        let schedule = Schedule::parse(&format!(
            r#"{{"events":[{{"name":"w05d","startdate":"01/01/2030","enddate":"01/02/2030",
                "ingame":{{"spawnrate":{rate}}}}}]}}"#,
        ))
        .expect("schedule");
        for now in [START - 1, END + 1] {
            assert_eq!(due_at(&schedule, now)?, Some(1_000 + SPAWN_DELAY), "outside");
        }
        for now in [START, END] {
            assert_eq!(
                due_at(&schedule, now)?,
                Some(1_000 + SPAWN_DELAY / factor),
                "edge",
            );
        }
    }
    Ok(())
}

#[test]
fn rapid_respawn_stacks_with_either_home_spawn_boost() -> Result<(), Box<dyn std::error::Error>> {
    use oteryn_gameplay_foundation::scheduled_events::{Schedule, test_clock};
    let schedule = Schedule::parse(
        r#"{"events":[{"name":"Rapid Respawn","startdate":"01/01/2030","enddate":"01/02/2030",
        "ingame":{"spawnrate":500}}]}"#,
    )
    .expect("schedule");
    let _clock = test_clock::set(schedule, 1_893_456_000);
    for (improved, boosted) in [(true, false), (false, true)] {
        let mut runtime = event_test_runtime(false)?;
        runtime
            .apply_cyclopedia_respawn(|_| improved, |_| true)
            .expect("area");
        if boosted {
            runtime
                .install_daily_boost(
                    oteryn_gameplay_content::content::daily_boost::DailyBoostSelection {
                        reset_epoch: 0,
                        creature: EVENT_TEST_RAT.into(),
                        boss: "test:boss".into(),
                    },
                )
                .expect("boost");
        }
        let dead = den_creature(&runtime).expect("rat");
        kill_creature(&mut runtime, dead);
        runtime
            .drive_spawn_respawns(0, reference_view)
            .expect("observe");
        let point = runtime.spawn_point_creatures()[0].0;
        assert_eq!(
            runtime.pending_respawn(point).map(|p| p.due_micros),
            Some(SPAWN_DELAY / 7),
            "improved={improved}, boosted={boosted}",
        );
    }
    Ok(())
}

#[test]
fn initial_blocked_and_skipped_respawns_compose_all_rates() -> Result<(), Box<dyn std::error::Error>>
{
    use oteryn_gameplay_foundation::scheduled_events::{Schedule, test_clock};
    for (rate, factor) in [(200, 6), (500, 9)] {
        let schedule = Schedule::parse(&format!(
            r#"{{"events":[{{"name":"boost","startdate":"01/01/2030","enddate":"01/02/2030",
                "ingame":{{"spawnrate":{rate}}}}}]}}"#,
        ))
        .expect("schedule");
        let _clock = test_clock::set(schedule, 1_893_456_000);
    for blockable in [true, false] {
        let mut runtime = event_test_runtime(blockable)?;
        runtime
            .install_daily_boost(
                oteryn_gameplay_content::content::daily_boost::DailyBoostSelection {
                    reset_epoch: 0,
                    creature: EVENT_TEST_RAT.into(),
                    boss: "test:boss".into(),
                },
            )
            .expect("boost");
        runtime
            .apply_cyclopedia_respawn(|_| true, |_| true)
            .expect("area");
        let dead = den_creature(&runtime).expect("rat");
        kill_creature(&mut runtime, dead);
        if blockable {
            place_player(
                &mut runtime,
                40,
                MovementLocalPosition {
                    x: 0,
                    y: 0,
                    floor: 7,
                },
            );
        } else {
            place_creature(&mut runtime, DEN);
        }
        runtime
            .drive_spawn_respawns(0, reference_view)
            .expect("observe");
        let point = runtime.spawn_point_creatures()[0].0;
        let delay = SPAWN_DELAY / factor;
        assert_eq!(
            runtime.pending_respawn(point).map(|p| p.due_micros),
            Some(delay)
        );
        let mut now = delay;
        let report = runtime
            .drive_spawn_respawns(now, reference_view)
            .expect("due");
        if blockable {
            assert_eq!(report.blocked, 1);
        } else {
            assert_eq!(report.warnings, vec![DEN]);
            now += spawn::SPAWN_WARNING_MICROS;
            for _ in 0..spawn::OCCUPANCY_RETRIES_MAX {
                assert_eq!(
                    runtime
                        .drive_spawn_respawns(now, reference_view)
                        .expect("occupied")
                        .retried,
                    1
                );
                now += SPAWN_RETRY;
                runtime
                    .drive_spawn_respawns(now, reference_view)
                    .expect("retry");
                now += spawn::SPAWN_WARNING_MICROS;
            }
            assert_eq!(
                runtime
                    .drive_spawn_respawns(now, reference_view)
                    .expect("skip")
                    .skipped,
                1
            );
        }
        assert_eq!(
            runtime.pending_respawn(point).map(|p| p.due_micros),
            Some(now + delay)
        );
    }
    }
    Ok(())
}

#[test]
fn rapid_respawn_excludes_a_world_change_boss_on_a_home_point() {
    use oteryn_gameplay_content::content::native_gameplay::callback_native_policy_fixture_at;
    use oteryn_gameplay_foundation::scheduled_events::{Schedule, test_clock};

    let schedule = Schedule::parse(
        r#"{"events":[{"name":"Rapid Respawn","startdate":"01/01/2030","enddate":"01/02/2030",
        "ingame":{"spawnrate":500}}]}"#,
    )
    .expect("schedule");
    let _clock = test_clock::set(schedule, 1_893_456_000);
    let mut runtime = spawned_runtime(den_definition());
    let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../content/spells.manifest.json");
    let native = callback_native_policy_fixture_at(&manifest).expect("source Creature profiles");
    let mut policies = native.policies().clone();
    policies
        .bind_qualified_outer_artifact(runtime.content_pin().server_artifact_digest())
        .expect("policy pin");
    runtime
        .install_companion_policies(policies)
        .expect("policies");

    let boss_key = "oteryn:creature.mad_mage";
    let policy = runtime.companion_policy(boss_key).expect("Mad Mage");
    assert_eq!(policy.reward_boss, Some(true));
    assert_eq!(
        runtime.project_world_spawn_points(|_, cell| {
            (cell.y == DEN.y).then(|| WorldSpawnProjection {
                change_key: "their_masters_voice.mage".into(),
                generation: 1,
                creature: Some((boss_key.into(), policy.maximum_health, true)),
            })
        }),
        Ok(1)
    );
    let report = runtime
        .drive_spawn_respawns(0, reference_view)
        .expect("project boss");
    assert_eq!(report.admitted.len(), 1);
    kill_creature(&mut runtime, report.admitted[0]);
    let now = spawn::OWNER_WINDOW_MICROS;
    runtime
        .drive_spawn_respawns(now, reference_view)
        .expect("observe boss death");
    let point = runtime.spawn_point_creatures()[0].0;
    assert_eq!(
        runtime.pending_respawn(point).map(|p| p.due_micros),
        Some(now + SPAWN_DELAY)
    );
}

#[test]
fn rapid_respawn_keeps_source_boss_and_special_home_deadlines()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_gameplay_content::content::native_gameplay::callback_native_policy_fixture_at;
    use oteryn_gameplay_foundation::scheduled_events::{content_schedule, test_clock};

    // Tibia news 9068, at Oteryn's December opening server save.
    let _clock = test_clock::set(content_schedule().clone(), 1_796_360_400);
    let content = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../content");
    let native = callback_native_policy_fixture_at(&content.join("spells.manifest.json"))
        .map_err(|err| format!("{err:?}"))?;
    let mut mismatches = Vec::new();
    for (name, shard) in [
        ("blood_guardian", "08000-09999"),
        ("bone_capsule", "50000-51999"),
        ("cart_packed_with_gold", "crystal-201189f8"),
        ("demon_goblin", "46000-47999"),
        ("salamander_trainer", "32000-33999"),
        ("spider_queen", "42000-43999"),
        ("sun_marked_goanna", "08000-09999"),
        ("wild_fire_magic", "44000-45999"),
        ("wild_fury_magic", "44000-45999"),
        ("wild_nature_magic", "44000-45999"),
        ("wild_water_magic", "44000-45999"),
    ] {
        let key = format!("oteryn:creature.{name}");
        let spawns: serde_json::Value = serde_json::from_reader(std::fs::File::open(
            content.join(format!("world/spawns/spawns-{shard}.json")),
        )?)?;
        let home = spawns["records"]
            .as_array()
            .ok_or("spawn records")?
            .iter()
            .filter_map(|record| record["declaration"]["points"].as_array())
            .flatten()
            .find(|point| {
                point["creature"].as_str() == Some(key.as_str()) && point["boss_policy"].is_null()
            })
            .ok_or_else(|| format!("missing home spawn for {key}"))?;
        let cell = &home["cell"];
        let position = (
            i32::try_from(cell["x"].as_u64().ok_or("spawn x")?)?,
            i32::try_from(cell["y"].as_u64().ok_or("spawn y")?)?,
            -i16::try_from(cell["floor"].as_u64().ok_or("spawn floor")?)?,
        );
        let respawn_ms = home["respawn_ms"].as_u64().ok_or("spawn delay")?;
        let mut runtime = runtime(8);
        let mut policies = native.policies().clone();
        policies.bind_qualified_outer_artifact(runtime.content_pin().server_artifact_digest())?;
        runtime.install_companion_policies(policies)?;
        let policy = runtime.companion_policy(&key)?;
        let health = policy.maximum_health;
        let point = ActivationSpawnPoint {
            position,
            respawn_ms,
            creature: key.clone(),
            initial_health: u64::try_from(health)?,
            blockable: policy.blocked_by_nearby_players,
            eligibility: runtime.bundle_spawn_eligibility(&key),
        };
        assert_eq!(
            runtime.begin_activation_spawn_sources(vec![(vec![point], 5_000)])?,
            1
        );
        assert_eq!(runtime.realize_activation_spawn_window(0)?.realized, 1);
        let (point, _, live) = runtime.spawn_point_creatures()[0];
        let hit = runtime.borrow_exact_actor_commit().commit_damage(
            live.ok_or("live home spawn")?,
            OwnerDamageCommand {
                target: key.as_bytes(),
                occurrence: b"kill",
                binding: b"kill\0rapid-respawn-source-exclusion.v1",
                damage: health,
            },
        )?;
        assert_eq!((hit.health_before, hit.health_after), (health, 0), "{key}");
        runtime.drive_spawn_respawns(0, reference_view)?;
        let actual = runtime
            .pending_respawn(point)
            .map(|pending| pending.due_micros);
        let expected = respawn_ms * 1_000;
        if actual != Some(expected) {
            mismatches.push((key, expected, actual));
        }
    }
    assert!(mismatches.is_empty(), "{mismatches:?}");
    Ok(())
}
