/// W05d: a scheduled event spawn rate scales the respawn delay the real drive schedules
/// (`delay * 100 / rate`, Crystal `spawn_monster.cpp:443-458`) only inside its window.
#[test]
fn w05d_an_event_spawn_rate_scales_the_scheduled_respawn_only_inside_its_window() {
    use oteryn_gameplay_foundation::scheduled_events::{Schedule, test_clock};
    // 2030-01-01T00:00:00Z and 2030-01-02T23:59:59Z.
    const START: i64 = 1_893_456_000;
    const END: i64 = 1_893_628_799;
    let due_at = |now: Option<i64>| {
        let schedule = Schedule::parse(
            r#"{"events":[{"name":"w05d","startdate":"01/01/2030","enddate":"01/02/2030",
                "ingame":{"spawnrate":200}}]}"#,
        )
        .expect("schedule");
        let _clock = now.map(|now| test_clock::set(schedule, now));
        let mut runtime = spawned_runtime(den_definition());
        let dead = den_creature(&runtime).expect("live rat");
        kill_creature(&mut runtime, dead);
        runtime
            .drive_spawn_respawns(1_000, reference_view)
            .expect("drive");
        let point = runtime.spawn_point_creatures()[0].0;
        runtime.pending_respawn(point).map(|p| p.due_micros)
    };
    assert_eq!(due_at(None), Some(1_000 + SPAWN_DELAY));
    for now in [START - 1, END + 1] {
        assert_eq!(due_at(Some(now)), Some(1_000 + SPAWN_DELAY), "outside");
    }
    for now in [START, END] {
        assert_eq!(due_at(Some(now)), Some(1_000 + SPAWN_DELAY / 2), "edge");
    }
}

#[test]
fn rapid_respawn_adds_the_eligible_home_spawn_boosts() -> Result<(), Box<dyn std::error::Error>> {
    use oteryn_gameplay_foundation::scheduled_events::{Schedule, test_clock};
    let schedule = Schedule::parse(r#"{"events":[{"name":"Rapid Respawn","startdate":"01/01/2030","enddate":"01/02/2030",
        "ingame":{"spawnrate":500}}]}"#).map_err(|error| format!("{error:?}"))?;
    let _clock = test_clock::set(schedule, 1_893_456_000);
    for (improved, boosted, factor) in [
        (false, false, 5),
        (true, false, 7),
        (false, true, 7),
        (true, true, 9),
    ] {
        let mut runtime = spawned_runtime(den_definition());
        runtime.apply_cyclopedia_respawn(|_| improved, |_| true)?;
        if boosted {
            runtime.install_daily_boost(
                oteryn_gameplay_content::content::daily_boost::DailyBoostSelection {
                    reset_epoch: 0,
                    creature: "oteryn:creature/rat".into(),
                    boss: "test:boss".into(),
                },
            )?;
        }
        let dead = den_creature(&runtime).ok_or("live rat")?;
        kill_creature(&mut runtime, dead);
        runtime.drive_spawn_respawns(0, reference_view)?;
        let point = runtime.spawn_point_creatures()[0].0;
        assert_eq!(
            runtime.pending_respawn(point).map(|p| p.due_micros),
            Some(SPAWN_DELAY / factor),
            "improved={improved}, boosted={boosted}",
        );
    }
    Ok(())
}

#[test]
fn initial_blocked_and_skipped_respawns_compose_all_rates() -> Result<(), Box<dyn std::error::Error>> {
    use oteryn_gameplay_foundation::scheduled_events::{Schedule, test_clock};
    let schedule = Schedule::parse(r#"{"events":[{"name":"boost","startdate":"01/01/2030","enddate":"01/02/2030","ingame":{"spawnrate":200}}]}"#).expect("schedule");
    let _clock = test_clock::set(schedule, 1_893_456_000);
    for blockable in [true, false] {
        let mut runtime = spawned_runtime(den_definition().with_blockable(blockable));
        runtime
            .install_daily_boost(
                oteryn_gameplay_content::content::daily_boost::DailyBoostSelection {
                    reset_epoch: 0,
                    creature: "oteryn:creature/rat".into(),
                    boss: "test:boss".into(),
                },
            )
            .expect("boost");
        runtime.apply_cyclopedia_respawn(|_| true, |_| true)?;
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
        let delay = SPAWN_DELAY / 8;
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
    Ok(())
}

#[test]
fn rapid_respawn_excludes_a_world_change_boss_on_a_home_point() {
    use oteryn_gameplay_content::content::native_gameplay::callback_native_policy_fixture_at;
    use oteryn_gameplay_foundation::scheduled_events::{Schedule, test_clock};

    let schedule = Schedule::parse(r#"{"events":[{"name":"Rapid Respawn","startdate":"01/01/2030","enddate":"01/02/2030",
        "ingame":{"spawnrate":500}}]}"#).expect("schedule");
    let _clock = test_clock::set(schedule, 1_893_456_000);
    let mut runtime = spawned_runtime(den_definition());
    let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../content/spells.manifest.json");
    let native = callback_native_policy_fixture_at(&manifest).expect("source Creature profiles");
    let mut policies = native.policies().clone();
    policies
        .bind_qualified_outer_artifact(runtime.content_pin().server_artifact_digest())
        .expect("policy pin");
    runtime.install_companion_policies(policies).expect("policies");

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
    let report = runtime.drive_spawn_respawns(0, reference_view).expect("project boss");
    assert_eq!(report.admitted.len(), 1);
    kill_creature(&mut runtime, report.admitted[0]);
    let now = spawn::OWNER_WINDOW_MICROS;
    runtime.drive_spawn_respawns(now, reference_view).expect("observe boss death");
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
            weight: None,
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

#[test]
fn competitive_trial_bonus_changes_the_real_home_respawn_only_until_expiry() {
    use oteryn_gameplay_foundation::scheduled_events::{Schedule, test_clock};
    use std::time::{Duration, Instant};

    let _clock = test_clock::set(Schedule::default(), 0);
    let expires = Instant::now();
    let active = expires + Duration::from_secs(60);
    for (deadline, expected_delay) in [(active, SPAWN_DELAY * 4 / 5), (expires, SPAWN_DELAY)] {
        let mut runtime = spawned_runtime(den_definition());
        runtime
            .install_competitive_respawn(Some((125, deadline)))
            .expect("current owner");
        let dead = den_creature(&runtime).expect("live rat");
        kill_creature(&mut runtime, dead);
        runtime.drive_spawn_respawns(0, reference_view).expect("drive");
        let point = runtime.spawn_point_creatures()[0].0;
        assert_eq!(runtime.pending_respawn(point).map(|p| p.due_micros), Some(expected_delay));
    }
}

#[test]
fn seasonal_reward_scales_the_home_spawn_deadline() {
    use oteryn_gameplay_foundation::scheduled_events::{Schedule, test_clock};
    let _clock = test_clock::set(Schedule::default(), 1_893_456_000);
    for multiplier in [1, 2] {
        let mut runtime = runtime(8);
        runtime.install_seasonal_rewards(multiplier, 1);
        assert_eq!(runtime.realize_spawn_definitions(vec![den_definition()]), Ok(2));
        let rat = den_creature(&runtime).expect("live rat");
        kill_creature(&mut runtime, rat);
        runtime.drive_spawn_respawns(0, reference_view).expect("observe");
        let point = runtime.spawn_point_creatures()[0].0;
        assert_eq!(
            runtime.pending_respawn(point).map(|pending| pending.due_micros),
            Some(SPAWN_DELAY / u64::from(multiplier))
        );
    }
}

#[test]
fn w13_slow_event_combines_daily_boost_before_clamping_respawn()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_gameplay_content::content::daily_boost::DailyBoostSelection;
    use oteryn_gameplay_foundation::scheduled_events::{Schedule, test_clock};

    const RAT: &str = "oteryn:creature/rat";
    const BAT: &str = "oteryn:creature/bat";
    let schedule = Schedule::parse(
        r#"{"events":[{"name":"w13","startdate":"01/01/2030","enddate":"01/02/2030",
            "ingame":{"spawnrate":80}}]}"#,
    )
    .map_err(|error| format!("{error:?}"))?;
    let _clock = test_clock::set(schedule, 1_893_456_000);
    let mut runtime = runtime(8);
    let source: ActivationSpawnSourceFacts = (
        vec![
            ((2, 0, 7), 1_500, RAT.into(), 20, false),
            ((3, 0, 7), 1_500, BAT.into(), 20, false),
        ],
        5_000,
    );
    assert_eq!(runtime.begin_activation_spawn_sources(vec![source]), Ok(2));
    let progress = runtime.realize_activation_spawn_window(0)?;
    assert_eq!((progress.realized, progress.remaining), (2, 0));
    runtime.install_daily_boost(DailyBoostSelection {
        reset_epoch: 0,
        creature: RAT.into(),
        boss: "oteryn:creature/wolf".into(),
    })?;

    let points = runtime.spawn_point_creatures();
    for &(_, _, actor) in &points {
        kill_creature(&mut runtime, actor.ok_or("live creature")?);
    }
    runtime.drive_spawn_respawns(0, reference_view)?;
    // The rat's 1.5 s / 1.6 is below the minimum. The bat only gets the 80% event.
    assert_eq!(
        [points[0].0, points[1].0]
            .map(|point| runtime.pending_respawn(point).map(|p| p.due_micros)),
        [Some(1_000_000), Some(1_875_000)],
    );
    Ok(())
}
