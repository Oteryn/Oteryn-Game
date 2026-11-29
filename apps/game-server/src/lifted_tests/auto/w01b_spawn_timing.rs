use crate::bestiary_postgres_harness::{TestResult, debug, id};
use crate::foundation::{
    ChannelContentPin, ChannelId, ChannelRuntimeV1, NodeId, OwnerDamageCommand, WorldId,
};

#[test]
fn w01b_logs_exact_creature_death_and_respawn_at_owner_times() -> TestResult {
    const PROBE: &str = "OTERYN_W01B_SPAWN_TIMING_PROBE";
    if std::env::var_os(PROBE).is_some() {
        return exercise_spawn_cycle();
    }
    // Capture the server's actual stderr without redirecting other tests' output.
    let (_, module) = module_path!().split_once("::").ok_or("test module")?;
    let case = format!("{module}::w01b_logs_exact_creature_death_and_respawn_at_owner_times");
    let output = std::process::Command::new(std::env::current_exe()?)
        .args(["--exact", &case, "--nocapture"])
        .env(PROBE, "1")
        .output()?;
    let stdout = String::from_utf8(output.stdout)?;
    let stderr = String::from_utf8(output.stderr)?;
    assert!(output.status.success(), "{stdout}\n{stderr}");
    let expected: Vec<_> = stdout
        .lines()
        .filter_map(|line| line.strip_prefix("W01B_EXPECT "))
        .collect();
    assert_eq!(expected.len(), 2, "{stdout}");
    let actual: Vec<_> = stderr
        .lines()
        .filter(|line| {
            line.contains("event=creature_death ") || line.contains("event=creature_respawn ")
        })
        .collect();
    assert_eq!(actual.len(), expected.len(), "{stderr}");
    for (actual, expected) in actual.into_iter().zip(expected) {
        for field in expected.split_whitespace() {
            assert!(
                actual.split_whitespace().any(|value| value == field),
                "missing {field} in {actual}"
            );
        }
    }
    Ok(())
}

fn exercise_spawn_cycle() -> TestResult {
    const RAT: &str = "oteryn:creature.rat";
    const HEALTH: u16 = 20;
    const DEATH_MS: u64 = 1_000;
    let world = WorldId::decode(&id(42)).map_err(debug)?;
    let channel = ChannelId::decode(&id(43)).map_err(debug)?;
    let node = NodeId::decode(&id(1)).map_err(debug)?;
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        world,
        channel,
        node,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        8,
        ChannelContentPin::test(world),
    )
    .map_err(debug)?;
    runtime
        .realize_activation_spawns(vec![(
            vec![(100, 100, 7)],
            60_000,
            5_000,
            RAT.into(),
            u64::from(HEALTH),
        )])
        .map_err(debug)?;
    let points = runtime.spawn_point_creatures();
    let [(point, _, Some(killed))] = points.as_slice() else {
        return Err("expected one active Rat spawn point".into());
    };
    let (point, killed) = (*point, *killed);
    let command = OwnerDamageCommand {
        target: RAT.as_bytes(),
        occurrence: b"w01b lethal swing",
        binding: b"w01b lethal swing\0w01b.spawn_timing.v1",
        damage: i64::from(HEALTH),
    };
    let mut commit = runtime.borrow_exact_actor_commit_at(DEATH_MS);
    let hit = commit.commit_damage(killed, command).map_err(debug)?;
    assert!(hit.applied);
    assert_eq!(hit.health_after, 0);
    let mut death = runtime.borrow_combat_death();
    let receipt = death.committed_lethal_receipt(killed).map_err(debug)?;
    death.project_committed_lethal(receipt).map_err(debug)?;
    let receipt = death.committed_lethal_receipt(killed).map_err(debug)?;
    death.project_committed_lethal(receipt).map_err(debug)?;

    let sees = |_, _| false;
    let scan = DEATH_MS * 1_000 + 100_000;
    let scanned = runtime.drive_spawn_respawns(scan, sees).map_err(debug)?;
    assert!(scanned.admitted.is_empty());
    let due = runtime
        .pending_respawn(point)
        .ok_or("respawn pending")?
        .due_micros;
    let warned = runtime.drive_spawn_respawns(due, sees).map_err(debug)?;
    assert!(warned.admitted.is_empty());
    let admit_at = runtime
        .pending_respawn(point)
        .ok_or("admission pending")?
        .due_micros;
    let before = runtime
        .drive_spawn_respawns(admit_at - 1, sees)
        .map_err(debug)?;
    assert!(before.admitted.is_empty());
    let respawn_at = admit_at + 100_000;
    let admitted = runtime
        .drive_spawn_respawns(respawn_at, sees)
        .map_err(debug)?;
    let [replacement] = admitted.admitted.as_slice() else {
        return Err("expected exactly one replacement Rat".into());
    };
    assert_ne!(killed, *replacement);
    let replay = runtime
        .drive_spawn_respawns(respawn_at, sees)
        .map_err(debug)?;
    assert!(replay.admitted.is_empty());

    let spawn_id = format!("{}:{}", point.source, point.ordinal);
    for (event, creature, owner_time_ms) in [
        ("creature_death", killed, DEATH_MS),
        ("creature_respawn", *replacement, respawn_at / 1_000),
    ] {
        let identity = u128::from_be_bytes(creature.placement_identity());
        println!(
            "W01B_EXPECT event={event} creature_id={identity:032x} spawn_id={spawn_id} owner_time_ms={owner_time_ms}"
        );
    }
    Ok(())
}
