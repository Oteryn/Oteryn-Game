//! A spell without items is cast from the memory of the Channel: no holder pass, no receipt, and
//! a repeated command costs nothing. The first cast after the admission is no exception.
use super::death_ml_loss_composed_fixtures::current_fence;
use super::full_world_support::*;
use super::kill_reward_e2e_fixtures::scenario_thread;
use super::memory_cast_fixtures::{Owner, prove, read_ground, receipts, store_druid};
use crate::durability::observe_passes;
use crate::gameplay_transport::actor_spell::SpellCastOutcome;
use crate::gameplay_transport::fixture_checkout;
use crate::gameplay_transport::item_ref_admission::NativeItemWeights;
use crate::gameplay_transport::owner_copy::{Part, Whose};
use crate::spell::Vocation;
use crate::spell::cast::CharacterCastFacts;
use oteryn_protocol_oteryn::actor_spell::{SpellCastDisposition, SpellCastIntent, SpellTarget};
use std::num::NonZeroU32;

#[test]
fn a_spell_without_items_makes_no_pass_postgres() -> TestResult {
    run_case("cast-from-memory", Case::List)
}

#[test]
fn without_the_list_every_cast_is_stored_postgres() -> TestResult {
    run_case("cast-without-the-list", Case::NoList)
}

#[test]
fn the_first_cast_after_a_login_waits_for_no_holder_postgres() -> TestResult {
    run_case("first-cast-after-login", Case::FirstCast)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Case {
    List,
    NoList,
    FirstCast,
}

fn run_case(name: &str, case: Case) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run_with_stack(name, scenario_thread::LARGE_STACK_BYTES, move || {
        scenario(case)
    })
}

fn scenario(case: Case) -> TestResult {
    world_scenario!(
        "cast_from_memory",
        actor_capacity: 4,
        cast_facts: CharacterCastFacts {
            vocation: Vocation::Druid,
            level: 25,
            ..crate::gameplay_transport::actor_spell::tests::FACTS
        },
        |h,
         _request,
         seal,
         authority,
         world_id,
         native,
         world,
         cells,
         room,
         pin,
         deps,
         actor,
         session,
         owner,
         fence,
         admitted| {
            let _ = (world_id, &world, &room, &pin, &admitted);
            store_druid(&h, 0).await?;
            {
                let stored = h
                    .root
                    .read_character_build_state(owner.character, fence.character_id)
                    .await
                    .map_err(debug)?;
                let formula = native.training_formula().ok_or("formula")?;
                let runtime = owner.runtime.lock().await;
                let mut states = owner.states.spell_states.lock().await;
                assert!(states.load_owned_build(&runtime, actor, session, &stored));
                states
                    .get_mut(&runtime, actor, session)
                    .ok_or("caster")?
                    .enable_owned_training(&stored, formula)
                    .map_err(debug)?;
            }
            h.root
                .initialize_familiar_group(
                    &authority,
                    &h.node,
                    current_fence(&owner, session).await?,
                )
                .await
                .map_err(debug)?;
            owner
                .open_list(case != Case::NoList)
                .await
                .ok_or("a new list")?;
            owner
                .states
                .spell_states
                .lock()
                .await
                .native_profile_pass
                .set_memory_turn(true);
            let outcome = match case {
                Case::FirstCast => first_cast(&h, &owner, (actor, session)).await,
                _ => exercise(&h, &mut owner, (actor, session), case == Case::List).await,
            };
            drop(owner);
            drop(authority);
            drop(seal);
            // A failed check still removes its database.
            h.cleanup().await?;
            outcome
        }
    )
}

async fn mana(
    owner: &Owner<'_, '_, '_>,
    player: (ExactActorRef, GameSessionId),
) -> TestResult<u32> {
    let runtime = owner.runtime.lock().await;
    let states = owner.states.spell_states.lock().await;
    Ok(states
        .get(&runtime, player.0, player.1)
        .ok_or("caster")?
        .vitals()
        .mana)
}

fn light_healing(owner: &Owner<'_, '_, '_>) -> TestResult<NonZeroU32> {
    (1..=owner.spells.source_len())
        .filter_map(|index| u32::try_from(index).ok().and_then(NonZeroU32::new))
        .find(|index| {
            owner
                .spells
                .indexed(*index)
                .is_some_and(|spell| spell.name == "Light Healing")
        })
        .ok_or_else(|| "Light Healing".into())
}

/// The answer to one cast, and the holder passes it made.
async fn cast(
    owner: &Owner<'_, '_, '_>,
    (actor, session): (ExactActorRef, GameSessionId),
    spell: NonZeroU32,
    command: u64,
) -> TestResult<(SpellCastOutcome, u64)> {
    let (outcome, passes) = observe_passes(owner.cast_spell_completion(
        actor,
        session,
        command,
        SpellCastIntent {
            spell,
            target: SpellTarget::None,
            aim_at_target: false,
        },
    ))
    .await;
    Ok((outcome.ok_or("completion")?, passes))
}

/// The admission ended, and the watch of the Channel made one round of proof and reads since.
async fn first_cast(
    h: &Harness,
    owner: &Owner<'_, '_, '_>,
    player: (ExactActorRef, GameSessionId),
) -> TestResult {
    let session = player.1;
    let spell = light_healing(owner)?;
    let copies = &owner.states.owner_copies;
    assert!(
        !owner.read_next_caster().await,
        "nobody is expected to cast"
    );
    copies.expect_casts(session);
    assert!(!owner.read_next_caster().await, "nothing is proven");
    prove(owner).await?;
    h.root.await_ready().await?;
    assert!(owner.read_next_caster().await);
    assert!(!owner.read_next_caster().await, "one read is enough");
    assert!(copies.caster(session).is_some_and(|kept| kept.unskulled));
    read_ground(owner, player).await?;
    let full = mana(owner, player).await?;

    // Another owner has the holder for longer than the command may take.
    h.root.await_ready().await?;
    let held = fixture_checkout(owner.root.checkout_semantic_pass())?;
    let (outcome, passes) = tokio::time::timeout(
        crate::gameplay_transport::COMMAND_HOLDER_WINDOW,
        cast(owner, player, spell, 1),
    )
    .await??;
    assert_eq!(outcome.disposition, SpellCastDisposition::Cast);
    assert_eq!(passes, 0);
    assert!(mana(owner, player).await? < full);

    // The read itself needs no holder where the Channel has read connections. It also reads the
    // reset period for the kills that an open weekly board counts.
    open_weekly_board(h, true).await?;
    let reads = h.root.clone().with_test_read_connections(1);
    let native = owner
        .active_generation
        .and_then(|active| active.native_gameplay())
        .ok_or("native")?;
    let observed = reads
        .observe_caster(
            owner.character,
            owner.holder,
            session,
            &NativeItemWeights(native),
            |_| false,
            None,
        )
        .await
        .map_err(debug)?;
    drop(held);
    assert_eq!(observed.facts.level, 25);
    assert!(!observed.black_skull && !observed.promoted);
    open_weekly_board(h, false).await?;
    assert_eq!(receipts(h).await?, 0);

    // A write that drops the caster has it read again before the next cast.
    drop(copies.writing(Whose::Session(session), Part::Commanded));
    assert!(copies.caster(session).is_none());
    tokio::time::sleep(Duration::from_millis(1_100)).await;
    h.root.await_ready().await?;
    assert!(owner.read_next_caster().await);
    assert!(copies.caster(session).is_some());
    Ok(())
}

/// Stores or removes an open weekly board as historical input.
async fn open_weekly_board(h: &Harness, open: bool) -> TestResult {
    use oteryn_gameplay_quests::quest::task_board::full::{TaskBoardData, WeeklyBoard};
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let changed = if open {
        let body = serde_json::to_value(TaskBoardData {
            weekly: Some(WeeklyBoard {
                period: 1,
                difficulty: 0,
                any_required: 1,
                any_kills: 0,
                kills: Vec::new(),
                deliveries: Vec::new(),
                finished: false,
            }),
            ..Default::default()
        })?;
        sqlx::query("INSERT INTO game_character_task_boards(character_id,world_id,body,committed_character_revision,cause_id,cause_ordinal) SELECT character_id,world_id,$2,greatest(character_revision,2),character_id,1 FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid")
            .bind(id(41).as_slice())
            .bind(body)
            .execute(&mut *tx)
            .await?
    } else {
        sqlx::query(
            "DELETE FROM game_character_task_boards WHERE character_id=encode($1,'hex')::uuid",
        )
        .bind(id(41).as_slice())
        .execute(&mut *tx)
        .await?
    };
    assert_eq!(changed.rows_affected(), 1);
    tx.commit().await?;
    Ok(())
}

async fn exercise(
    h: &Harness,
    owner: &mut Owner<'_, '_, '_>,
    player: (ExactActorRef, GameSessionId),
    list: bool,
) -> TestResult {
    let (actor, session) = player;
    let spell = light_healing(owner)?;
    let cast = async |owner: &Owner<'_, '_, '_>, command| cast(owner, player, spell, command).await;

    // The first proof makes copies possible. The next one sees the revisions of the session.
    prove(owner).await?;
    let _ = owner.states.owner_copies.note(session);
    prove(owner).await?;

    let full = mana(owner, player).await?;
    let (first, passes) = cast(owner, 1).await?;
    assert_eq!(first.disposition, SpellCastDisposition::Cast);
    assert!(passes > 0, "the first cast reads its caster");
    assert_eq!(receipts(h).await?, 1);
    let cost = full - mana(owner, player).await?;
    assert!(cost > 0);
    assert_eq!(owner.states.owner_copies.caster(session).is_some(), list);

    owner.clock_origin -= Duration::from_secs(5);
    read_ground(owner, player).await?;
    let (second, passes) = cast(owner, 2).await?;
    assert_eq!(second.disposition, SpellCastDisposition::Cast);
    assert_eq!(mana(owner, player).await?, full - 2 * cost);
    if !list {
        assert!(passes > 0);
        assert_eq!(receipts(h).await?, 2, "as before");
        return Ok(());
    }
    assert_eq!(passes, 0, "nothing of this cast is stored");
    assert_eq!(receipts(h).await?, 1);
    {
        let runtime = owner.runtime.lock().await;
        let states = owner.states.spell_states.lock().await;
        assert!(
            states.has_training_to_flush(&runtime, actor, session),
            "its mana trains with the list"
        );
    }

    // The same command again is the same cast, and a new one is still in the cooldown.
    let (again, passes) = cast(owner, 2).await?;
    assert_eq!(again.disposition, SpellCastDisposition::Cast);
    assert_eq!(passes, 0);
    let (early, passes) = cast(owner, 3).await?;
    assert_eq!(early.disposition, SpellCastDisposition::CoolingDown);
    assert_eq!(passes, 0, "the actor's own state refuses it");
    assert_eq!(
        mana(owner, player).await?,
        full - 2 * cost,
        "no second cost"
    );

    // A change of the worn equipment sends the next cast to the stored rows.
    drop(
        owner
            .states
            .owner_copies
            .writing(Whose::Session(session), Part::Worn),
    );
    assert!(owner.states.owner_copies.caster(session).is_none());
    owner.clock_origin -= Duration::from_secs(5);
    let (third, passes) = cast(owner, 4).await?;
    assert_eq!(third.disposition, SpellCastDisposition::Cast);
    assert!(passes > 0);
    assert_eq!(receipts(h).await?, 2);
    assert!(owner.states.owner_copies.caster(session).is_some());
    Ok(())
}
