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
fn rapid_respawn_stacks_with_either_home_spawn_boost() {
    use oteryn_gameplay_foundation::scheduled_events::{Schedule, test_clock};
    let schedule = Schedule::parse(r#"{"events":[{"name":"Rapid Respawn","startdate":"01/01/2030","enddate":"01/02/2030",
        "ingame":{"spawnrate":500}}]}"#).expect("schedule");
    let _clock = test_clock::set(schedule, 1_893_456_000);
    // Improved areas halve the interval. The daily boost adds 100 percentage
    // points to the event rate under the retained respawn policy.
    for (improved, boosted, expected) in [
        (true, false, SPAWN_DELAY / 10),
        (false, true, SPAWN_DELAY / 6),
    ] {
        let mut runtime = spawned_runtime(den_definition());
        runtime.apply_cyclopedia_respawn(|_, _| improved).expect("area");
        if boosted {
            runtime.install_daily_boost(
                oteryn_gameplay_content::content::daily_boost::DailyBoostSelection {
                    reset_epoch: 0,
                    creature: "oteryn:creature/rat".into(),
                    boss: "test:boss".into(),
                },
            ).expect("boost");
        }
        let dead = den_creature(&runtime).expect("rat");
        kill_creature(&mut runtime, dead);
        runtime.drive_spawn_respawns(0, reference_view).expect("observe");
        let point = runtime.spawn_point_creatures()[0].0;
        assert_eq!(
            runtime.pending_respawn(point).map(|p| p.due_micros),
            Some(expected),
            "improved={improved}, boosted={boosted}",
        );
    }
}

#[test]
fn initial_blocked_and_skipped_respawns_compose_all_rates() {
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
        runtime.apply_cyclopedia_respawn(|_, _| true).expect("area");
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
        let delay = SPAWN_DELAY / 6;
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
fn competitive_trial_bonus_changes_the_real_home_respawn_only_until_expiry() {
    use oteryn_gameplay_foundation::scheduled_events::{Schedule, test_clock};

    let _clock = test_clock::set(Schedule::default(), 0);
    let deadline_us = 60_000_000;
    for (now, expected_delay) in [
        (deadline_us - 1, SPAWN_DELAY * 4 / 5),
        (deadline_us, SPAWN_DELAY),
        (deadline_us + 1, SPAWN_DELAY),
    ] {
        let mut runtime = spawned_runtime(den_definition());
        runtime
            .install_competitive_respawn(Some((125, deadline_us)))
            .expect("current owner");
        let dead = den_creature(&runtime).expect("live rat");
        kill_creature(&mut runtime, dead);
        runtime
            .drive_spawn_respawns(now, reference_view)
            .expect("drive");
        let point = runtime.spawn_point_creatures()[0].0;
        assert_eq!(
            runtime.pending_respawn(point).map(|p| p.due_micros),
            Some(now + expected_delay)
        );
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
