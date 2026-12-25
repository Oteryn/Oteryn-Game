//! A spell without items is cast from the memory of the Channel: no holder pass, no receipt, and
//! a repeated command costs nothing.
use super::death_ml_loss_composed_fixtures::current_fence;
use super::full_world_support::*;
use super::kill_reward_e2e_fixtures::scenario_thread;
use crate::durability::monster_turn_facts::MonsterTurnFactsRequest;
use crate::durability::observe_passes;
use crate::gameplay_transport::actor_spell::SpellCastOutcome;
use crate::gameplay_transport::owner_copy::{Part, Whose};
use crate::spell::Vocation;
use crate::spell::cast::CharacterCastFacts;
use oteryn_protocol_oteryn::actor_spell::{SpellCastDisposition, SpellCastIntent, SpellTarget};
use std::num::NonZeroU32;

pub(super) type Owner<'a, 'f, 's> = ComposedFreshAdmission<'a, 'f, 's>;

#[test]
fn a_spell_without_items_makes_no_pass_postgres() -> TestResult {
    run_case("cast-from-memory", true)
}

#[test]
fn without_the_list_every_cast_is_stored_postgres() -> TestResult {
    run_case("cast-without-the-list", false)
}

fn run_case(name: &str, list: bool) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run_with_stack(name, scenario_thread::LARGE_STACK_BYTES, move || {
        scenario(list)
    })
}

fn scenario(list: bool) -> TestResult {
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
            owner.open_list(list).await.ok_or("a new list")?;
            owner
                .states
                .spell_states
                .lock()
                .await
                .native_profile_pass
                .set_memory_turn(true);
            let outcome = exercise(&h, &mut owner, (actor, session), list).await;
            drop(owner);
            drop(authority);
            drop(seal);
            // A failed check still removes its database.
            h.cleanup().await?;
            outcome
        }
    )
}

/// The stored Character is the druid of level 25 that is played.
pub(super) async fn store_druid(h: &Harness, magic_level: i16) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let build = sqlx::query(
        "INSERT INTO game_character_build_state(character_id,vocation,magic_level,mana_spent,\
         fist_level,fist_tries,club_level,club_tries,sword_level,sword_tries,axe_level,axe_tries,\
         distance_level,distance_tries,shielding_level,shielding_tries,fishing_level,\
         fishing_tries,committed_character_revision,last_build_occurrence_id) \
         SELECT character_id,'druid',$3,0,10,0,10,0,10,0,10,0,10,0,10,0,10,0,character_revision,\
         encode($2,'hex')::uuid FROM game_character_roots \
         WHERE character_id=encode($1,'hex')::uuid \
         ON CONFLICT(character_id) DO UPDATE SET vocation='druid',magic_level=$3",
    )
    .bind(id(41).as_slice())
    .bind(id(30).as_slice())
    .bind(magic_level)
    .execute(&mut *tx)
    .await?;
    assert_eq!(build.rows_affected(), 1);
    let level = sqlx::query(
        "UPDATE game_character_progression_state SET level=25,total_experience=204800 \
         WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(id(41).as_slice())
    .execute(&mut *tx)
    .await?;
    assert_eq!(level.rows_affected(), 1);
    tx.commit().await?;
    Ok(())
}

/// The proof that the copies are used under, as `run_owner_watch` makes it once per second.
pub(super) async fn prove(owner: &Owner<'_, '_, '_>) -> TestResult {
    let (scope, generation) = {
        let runtime = owner.runtime.lock().await;
        let binding = runtime.binding();
        (binding.runtime_scope(), binding.scope_generation())
    };
    if owner.prove_owner(scope, generation).await.map_err(debug)? {
        return Err("the scope has another owner".into());
    }
    Ok(())
}

/// The copy of the Ground, as the refresh beside the monster turns reads it.
pub(super) async fn read_ground(
    owner: &Owner<'_, '_, '_>,
    player: (ExactActorRef, GameSessionId),
) -> TestResult {
    let request = {
        let runtime = owner.runtime.lock().await;
        let states = owner.states.spell_states.lock().await;
        MonsterTurnFactsRequest::sample(
            &runtime,
            owner.states.loop_ground.epoch(),
            &[player],
            &[],
            states.native_profile_pass.turn_facts().as_deref(),
        )
        .ok_or("facts request")?
    };
    let room = owner.monster_ai_room().ok_or("monster room")?;
    let native = owner
        .active_generation
        .and_then(|active| active.native_gameplay())
        .ok_or("native")?;
    owner.load_monster_turn_facts(room, native, request).await;
    Ok(())
}

pub(super) async fn receipts(h: &Harness) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar("SELECT count(*) FROM game_spell_item_receipts")
        .fetch_one(&h.pool)
        .await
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

async fn exercise(
    h: &Harness,
    owner: &mut Owner<'_, '_, '_>,
    player: (ExactActorRef, GameSessionId),
    list: bool,
) -> TestResult {
    let (actor, session) = player;
    let light_healing = (1..=owner.spells.source_len())
        .filter_map(|index| u32::try_from(index).ok().and_then(NonZeroU32::new))
        .find(|index| {
            owner
                .spells
                .indexed(*index)
                .is_some_and(|spell| spell.name == "Light Healing")
        })
        .ok_or("Light Healing")?;
    let cast = async |owner: &Owner<'_, '_, '_>, command| -> TestResult<(SpellCastOutcome, u64)> {
        let (outcome, passes) = observe_passes(owner.cast_spell_completion(
            actor,
            session,
            command,
            SpellCastIntent {
                spell: light_healing,
                target: SpellTarget::None,
                aim_at_target: false,
            },
        ))
        .await;
        Ok((outcome.ok_or("completion")?, passes))
    };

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
