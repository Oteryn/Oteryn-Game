//! Monster turns from memory: a turn with nothing to save asks for no write
//! connection, and a stale copy is replaced beside the turns.
use super::fixture::{Harness, debug, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::observe_passes;
use crate::gameplay_transport::{ComposedFreshAdmission, fixture_checkout};
use oteryn_simulation_determinism::SemanticTimeMicros;
use std::sync::Arc;

/// A turn trusts a refreshed copy up to this age, and the refresh reads it again
/// at the second one. A slow machine can reach both between two steps of a case.
const COPY_SERVES: std::time::Duration = std::time::Duration::from_secs(3);
const COPY_REREAD: std::time::Duration = std::time::Duration::from_secs(1);

#[derive(Clone, Copy)]
enum Case {
    NoPass,
    StaleCopy,
}

#[test]
fn monster_turns_with_nothing_to_save_make_no_pass_postgres() -> TestResult {
    run_case("monster_turn_no_pass", Case::NoPass)
}

#[test]
fn a_changed_ground_replaces_the_copy_of_the_monster_turns_postgres() -> TestResult {
    run_case("monster_turn_stale", Case::StaleCopy)
}

fn run_case(name: &'static str, case: Case) -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            run(async |admin| {
                let harness =
                    Harness::create_with_admission_seed(admin, name, false, false).await?;
                let result = exercise(&harness, case).await;
                let cleanup = harness.cleanup().await;
                result?;
                cleanup?;
                eprintln!("POSTGRES_CASE_COMPLETED {name}");
                Ok(())
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "monster memory turn scenario panicked")?
        .map_err(Into::into)
}

/// Two source rats beside one player, in a Bundle room as in production. The
/// fresh login protection keeps every turn a pure think: nothing is to be saved.
async fn exercise(harness: &Harness, case: Case) -> TestResult {
    prepare_current_session(harness).await?;
    let seal = harness.recovery.seal_current().map_err(debug)?;
    let authority = harness
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let original = Dependencies::new()?;
    let (controller, pin) = crate::content::native_gameplay::test_support::activated_loop_monster(
        original.admitted.world_id,
        false,
    );
    let active = controller.active().ok_or("active generation")?;
    let (deps, _) = super::creature_field_bundle_fixture::bundle_creature_dependencies(
        original, active, &pin, false, None,
    )?;
    let mut owner = deps.owner(harness, &authority);
    owner.active_generation = Some(active);
    owner.movement_cells = deps.room.movement_cells().into();
    deps.initialize(&owner).await;
    set_memory_turn(&owner, true).await;
    // The arena's first poll reads its leases once; quiet, it stays out of the turns.
    owner.drain_arena_matches(0).await;
    match case {
        Case::NoPass => no_pass(harness, &owner).await,
        Case::StaleCopy => stale_copy(&owner).await,
    }
}

async fn set_memory_turn(owner: &ComposedFreshAdmission<'_, '_, '_>, enabled: bool) {
    owner
        .states
        .spell_states
        .lock()
        .await
        .native_profile_pass
        .set_memory_turn(enabled);
}

/// Run every turn due at `second`; a turn that first read its facts is due again.
/// Returns the sequence of think passes.
async fn turns_at(owner: &ComposedFreshAdmission<'_, '_, '_>, second: u64) -> u64 {
    for _ in 0..3 {
        owner
            .drain_monster_melee_at(SemanticTimeMicros::from_micros(second * 1_000_000))
            .await;
    }
    owner.states.spell_states.lock().await.monster_ai_sequence
}

async fn no_pass(harness: &Harness, owner: &ComposedFreshAdmission<'_, '_, '_>) -> TestResult {
    let (first, passes) = observe_passes(turns_at(owner, 1)).await;
    assert!(first > 0, "the monsters thought");
    assert_eq!(passes, 0, "admission and the first think");
    assert!(
        owner
            .states
            .spell_states
            .lock()
            .await
            .native_profile_pass
            .turn_facts()
            .is_some(),
        "the turn read its facts from memory"
    );

    // The one write connection is with another owner: the monsters do not wait for it.
    let held = fixture_checkout(harness.root.checkout_semantic_pass())?;
    let mut sequence = first;
    for second in 2..=4 {
        let (next, passes) = observe_passes(turns_at(owner, second)).await;
        assert!(next > sequence, "second {second}: the think pass ran");
        assert_eq!(passes, 0, "second {second}");
        sequence = next;
    }
    held.run(|_, _| Box::pin(async { Ok(()) })).await?;
    // With the connection free a turn still does not take it.
    for second in 5..=6 {
        let (next, passes) = observe_passes(turns_at(owner, second)).await;
        assert!(next > sequence, "second {second}: the think pass ran");
        assert_eq!(passes, 0, "second {second}, free connection");
        sequence = next;
    }

    // The control: the same turns on the database do ask for the connection.
    set_memory_turn(owner, false).await;
    let (_, passes) = observe_passes(turns_at(owner, 7)).await;
    assert!(passes > 0, "the database turn makes a pass");
    Ok(())
}

async fn stale_copy(owner: &ComposedFreshAdmission<'_, '_, '_>) -> TestResult {
    let copy = async || {
        owner
            .states
            .spell_states
            .lock()
            .await
            .native_profile_pass
            .turn_facts()
            .ok_or("a copy of the facts")
    };
    // Nothing refreshes the copy beside these turns: each reads its own first.
    turns_at(owner, 1).await;
    let first = copy().await?;
    turns_at(owner, 2).await;
    let held = copy().await?;
    assert!(held.read_after(&first));

    // With the refresh beside them the turns read nothing.
    owner
        .states
        .spell_states
        .lock()
        .await
        .native_profile_pass
        .note_refresh();
    turns_at(owner, 3).await;
    assert!(
        Arc::ptr_eq(&held, &copy().await?) || held.age() >= COPY_SERVES,
        "the copy serves on without a read"
    );
    owner.states.loop_ground.invalidate();
    let epoch = owner.states.loop_ground.epoch();
    assert!(held.stale(epoch), "a drop or a pickup makes the copy stale");
    let shutdown = oteryn_foundation::CancellationToken::new();
    let next = tokio::time::timeout(std::time::Duration::from_secs(30), async {
        tokio::select! {
            () = owner.run_monster_turn_facts(&shutdown) => Err("the refresh ended"),
            next = async {
                loop {
                    let next = copy().await?;
                    if !Arc::ptr_eq(&held, &next) {
                        return Ok::<_, &'static str>(next);
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
                }
            } => next,
        }
    })
    .await??;
    assert!(!next.stale(epoch) || next.age() >= COPY_REREAD);
    assert!(next.read_after(&held));
    // An older read that finishes late does not replace the newer one.
    assert!(!held.read_after(&next));
    Ok(())
}
