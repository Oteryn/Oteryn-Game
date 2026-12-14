//! C4 command conformance: generated command sequences over every registered command id,
//! through the real dispatch and PostgreSQL, with class-level invariants after every step
//! (`support/command_conformance_fixtures.rs`).
use super::TestResult;
use super::command_conformance_fixtures::{
    Allowlist, Profile,
    generator::{
        GENERATORS, InputClass, Rng, Step, World, registered_command_ids, sequence, shrink,
    },
    run,
};
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;

/// The acting character has no vocation, a bank balance and room to carry.
#[test]
fn command_conformance_no_vocation_postgres() -> TestResult {
    run_on_stack(Profile::NoVocation)
}

/// The acting character's carried weight equals its capacity.
#[test]
fn command_conformance_full_capacity_postgres() -> TestResult {
    run_on_stack(Profile::FullCapacity)
}

/// The acting character has no bank balance and no coins.
#[test]
fn command_conformance_zero_balance_postgres() -> TestResult {
    run_on_stack(Profile::ZeroBalance)
}

fn run_on_stack(profile: Profile) -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || run(profile).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "command conformance thread panicked")??;
    Ok(())
}

#[test]
fn command_conformance_every_registered_command_has_a_generator() -> TestResult {
    let registered = registered_command_ids()?;
    let generated: Vec<u32> = GENERATORS.iter().map(|&(id, _)| id).collect();
    let missing: Vec<_> = registered
        .iter()
        .filter(|id| !generated.contains(id))
        .collect();
    let stale: Vec<_> = generated
        .iter()
        .filter(|id| !registered.contains(id))
        .collect();
    let mut sorted = generated.clone();
    sorted.sort_unstable();
    sorted.dedup();
    assert_eq!(sorted.len(), generated.len(), "duplicate generator rows");
    assert!(
        missing.is_empty() && stale.is_empty(),
        "registered command ids without a generator: {missing:?}; generator rows for \
         unregistered ids: {stale:?}"
    );
    Ok(())
}

#[test]
fn command_conformance_allowlist_is_well_formed() -> TestResult {
    let allowlist = Allowlist::parse(include_str!(
        "../../../tests/command_conformance_allowlist.tsv"
    ))?;
    let registered = registered_command_ids()?;
    for entry in &allowlist.entries {
        assert!(
            registered.contains(&entry.command),
            "{}: command {} is not registered",
            entry.finding,
            entry.command
        );
        let (file, _) = entry
            .location
            .rsplit_once(':')
            .ok_or("allowlist location")?;
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        assert!(
            root.join(file).is_file(),
            "{}: {} does not exist",
            entry.finding,
            entry.location
        );
        assert!(!entry.lane.is_empty(), "{}: owning lane", entry.finding);
    }
    Ok(())
}

fn world() -> World {
    World {
        own: EntityRef {
            identity: [1; 16],
            generation: 1,
        },
        other: EntityRef {
            identity: [2; 16],
            generation: 1,
        },
        other_ids: vec![[3; 16]],
        own_ids: vec![[4; 16]],
    }
}

#[test]
fn command_conformance_sequence_is_reproducible_and_round_trips() {
    let first = sequence(&mut Rng::new(7), &world(), 64, |_| true);
    assert_eq!(first, sequence(&mut Rng::new(7), &world(), 64, |_| true));
    let mut decoded: Vec<Step> = Vec::new();
    for step in &first {
        let step = Step::decode(&step.encode(), &decoded).map_err(|e| e.to_string());
        assert!(step.is_ok(), "{step:?}");
        if let Ok(step) = step {
            decoded.push(step);
        }
    }
    assert_eq!(decoded, first);
    assert!(
        first[..63]
            .iter()
            .all(|step| step.class != InputClass::StaleGeneration)
    );
}

#[test]
fn command_conformance_shrinker_keeps_replays_consistent() {
    let steps = sequence(&mut Rng::new(11), &world(), 40, |_| true);
    let target = steps
        .iter()
        .position(|step| step.class == InputClass::Replay)
        .unwrap_or(0);
    let wanted = steps[target].command;
    let shrunk = tokio::runtime::Builder::new_current_thread()
        .build()
        .map(|runtime| {
            runtime.block_on(shrink(steps.clone(), 200, async |candidate: &[Step]| {
                candidate.iter().any(|step| step.command == wanted)
            }))
        });
    assert!(shrunk.is_ok());
    if let Ok(shrunk) = shrunk {
        assert_eq!(shrunk.len(), 1, "{shrunk:?}");
        assert_eq!(shrunk[0].command, wanted);
        assert!(shrunk.iter().all(|step| step.replay_of.is_none()));
    }
}
