//! Monster turns from memory: a turn with nothing to save asks for no write
//! connection, and a stale copy is replaced beside the turns.
use super::fixture::{Harness, debug, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::monster_turn_facts::MonsterTurnFactsRequest;
use crate::durability::observe_passes;
use crate::foundation::{ExactActorRef, GameSessionId};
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
    ActorsGone,
    Planned,
}

#[test]
fn monster_turns_with_nothing_to_save_make_no_pass_postgres() -> TestResult {
    run_case("monster_turn_no_pass", Case::NoPass)
}

#[test]
fn a_changed_ground_replaces_the_copy_of_the_monster_turns_postgres() -> TestResult {
    run_case("monster_turn_stale", Case::StaleCopy)
}

#[test]
fn a_copy_that_was_asked_for_before_an_actor_left_does_not_bring_it_back_postgres() -> TestResult {
    run_case("monster_turn_gone", Case::ActorsGone)
}

#[test]
fn monsters_think_on_from_plans_made_beside_their_turns_postgres() -> TestResult {
    run_case("monster_turn_planned", Case::Planned)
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
    let (deps, rats) = super::creature_field_bundle_fixture::bundle_creature_dependencies(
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
        Case::ActorsGone => {
            let player = (deps.actor, deps.admitted.game_session_id);
            actors_gone(&owner, player, rats).await
        }
        Case::Planned => planned(&owner, rats).await,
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

/// A copy asked for while a creature and a player were there arrives after they
/// left. The turns on it see who is there now, not who was.
async fn actors_gone(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    player: (ExactActorRef, GameSessionId),
    [gone, stays]: [ExactActorRef; 2],
) -> TestResult {
    turns_at(owner, 1).await;
    let (gone_thought, _) = thought(owner, gone).await;
    let (stays_thought, _) = thought(owner, stays).await;
    assert!(gone_thought.is_some() && stays_thought.is_some());

    let request = request(owner, player).await?;
    owner
        .runtime
        .lock()
        .await
        .remove_encounter_actor(gone)
        .map_err(debug)?;
    install_late(owner, request).await?;
    let (_, passes) = observe_passes(async {
        turns_at(owner, 2).await;
        turns_at(owner, 3).await
    })
    .await;
    assert_eq!(passes, 0, "nothing is saved for a creature that left");
    assert!(!owner.runtime.lock().await.contains_live_creature(gone));
    let (after, _) = thought(owner, gone).await;
    assert!(
        after.is_none() || after == gone_thought,
        "it does not think"
    );
    let (after, _) = thought(owner, stays).await;
    assert_ne!(after, stays_thought, "the other creature goes on");

    let request = self::request(owner, player).await?;
    owner
        .runtime
        .lock()
        .await
        .remove_terminal_session(player.1, player.0)
        .map_err(debug)?;
    let before = after;
    // Fewer players: the arena's next poll reads its leases once more, as after a login.
    owner.drain_arena_matches(4_000_000).await;
    install_late(owner, request).await?;
    let (_, passes) = observe_passes(async {
        turns_at(owner, 4).await;
        turns_at(owner, 5).await
    })
    .await;
    assert_eq!(passes, 0, "nothing is saved for a player that left");
    assert!(
        owner
            .runtime
            .lock()
            .await
            .player_control_facts(player.0, player.1)
            .is_err()
    );
    let (after, target) = thought(owner, stays).await;
    assert!(
        after == before || target != Some(player.0),
        "a creature that thinks again has no target that left"
    );
    Ok(())
}

/// After the login protection the rats hold a target. A turn shortly before their thinks asks
/// the worker pool, the turn of the thinks takes the answers, and every think still happens.
async fn planned(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    rats: [ExactActorRef; 2],
) -> TestResult {
    owner
        .states
        .spell_states
        .lock()
        .await
        .native_profile_pass
        .plans
        .plan_with(crate::gameplay_transport::MonsterPlanning { batch: 1, tasks: 8 });
    turns_at(owner, 120).await;
    let mut asked = 0;
    for second in 121..=126_u64 {
        let before = [
            thought(owner, rats[0]).await.0,
            thought(owner, rats[1]).await.0,
        ];
        owner
            .states
            .spell_states
            .lock()
            .await
            .next_monster_ai_pass_us = 0;
        owner
            .drain_monster_melee_at(SemanticTimeMicros::from_micros(second * 1_000_000 - 20_000))
            .await;
        let out = owner
            .states
            .spell_states
            .lock()
            .await
            .native_profile_pass
            .plans
            .out();
        if let Some(out) = out {
            asked += 1;
            tokio::time::timeout(std::time::Duration::from_secs(30), out.answered()).await?;
        }
        turns_at(owner, second).await;
        for (rat, before) in rats.into_iter().zip(before) {
            let (after, _) = thought(owner, rat).await;
            assert!(after > before, "second {second}: the rat thought again");
        }
    }
    assert!(asked > 0, "no turn asked the worker pool");
    Ok(())
}

async fn request(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    player: (ExactActorRef, GameSessionId),
) -> TestResult<MonsterTurnFactsRequest> {
    let runtime = owner.runtime.lock().await;
    let states = owner.states.spell_states.lock().await;
    MonsterTurnFactsRequest::sample(
        &runtime,
        owner.states.loop_ground.epoch(),
        &[player],
        &[],
        states.native_profile_pass.turn_facts().as_deref(),
    )
    .ok_or_else(|| "facts request".into())
}

/// Replace the copy, with the refresh beside the turns: they run on exactly this one.
async fn install_late(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    request: MonsterTurnFactsRequest,
) -> TestResult {
    let room = owner.monster_ai_room().ok_or("monster room")?;
    let native = owner
        .active_generation
        .and_then(|active| active.native_gameplay())
        .ok_or("native")?;
    let started = std::time::Instant::now();
    owner.load_monster_turn_facts(room, native, request).await;
    let mut states = owner.states.spell_states.lock().await;
    let copy = states.native_profile_pass.turn_facts().ok_or("late copy")?;
    assert!(
        copy.age() <= started.elapsed(),
        "the late copy is installed"
    );
    states.native_profile_pass.note_refresh();
    Ok(())
}

/// The last think of a creature and its target.
async fn thought(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
) -> (Option<u64>, Option<ExactActorRef>) {
    let states = owner.states.spell_states.lock().await;
    let table = &states.monster_melee.creature_ai;
    (
        table
            .last_report_for_test(actor)
            .map(|report| report.sequence),
        table.state(actor).and_then(|state| state.target()),
    )
}
