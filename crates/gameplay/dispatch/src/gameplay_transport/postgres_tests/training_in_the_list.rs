//! Tries and hunting stamina wait in the list of the Channel, and no commit is waited for.
use super::fixture::{Harness, debug};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::foundation::{ExactActorRef, GameSessionId};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::actor_spell::TrainingSave;
use crate::gameplay_transport::channel_journal::RunEnd;
use crate::gameplay_transport::last_position::AdmissionPosition;
use crate::spell::mana_training::CompiledTrainingFormula;
use oteryn_foundation::CancellationToken;
use oteryn_gameplay_progression::hit_training::SkillFamily;
use std::time::Duration;

#[test]
fn training_is_saved_with_the_channel_postgres() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    super::kill_reward_e2e_fixtures::scenario_thread::run("training-in-the-list", move || {
        crate::bestiary_postgres_harness::runtime()?.block_on(async {
            let h = Harness::create_with_admission_seed(admin, "training_in_the_list", true, false)
                .await?;
            let result = play(&h).await;
            h.cleanup().await?;
            result
        })
    })
}

async fn receipts(h: &Harness) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar("SELECT count(*) FROM game_character_build_receipts")
        .fetch_one(&h.pool)
        .await
}

async fn hit(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    session: GameSessionId,
    formula: &CompiledTrainingFormula,
) -> TestResult {
    let runtime = owner.runtime.lock().await;
    let mut states = owner.states.spell_states.lock().await;
    let state = states.get_mut(&runtime, actor, session).ok_or("actor")?;
    state
        .train_skill(SkillFamily::Sword, owner.owner_now().get(), formula, |_| 1)
        .map_err(debug)?;
    Ok(())
}

async fn play(h: &Harness) -> TestResult {
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let deps = Dependencies::new()?;
    let (generation, _) = super::death_ml_loss_composed_fixtures::production_generation_with_pin(
        deps.admitted.world_id,
        "content-1",
    )?;
    let active = generation.active().ok_or("active generation")?;
    let formula = active
        .native_gameplay()
        .and_then(|native| native.training_formula())
        .ok_or("formula")?;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(active);
    let actor = deps.actor;
    let session = deps.admitted.game_session_id;
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(|()| "current fence")?
        .ok_or("character")?;
    let character = fence.character_id;
    let build = h
        .root
        .read_character_build_state(&authority, character)
        .await
        .map_err(debug)?;
    let stored_stamina = || async {
        sqlx::query_scalar::<_, i32>(
            "SELECT stamina_minutes FROM game_character_build_state \
              WHERE character_id = encode($1,'hex')::uuid",
        )
        .bind(character.as_bytes().as_slice())
        .fetch_optional(&h.pool)
        .await
        .map(|minutes| minutes.unwrap_or(2520))
    };
    let rested = u16::try_from(stored_stamina().await?)?;
    {
        let mut runtime = owner.runtime.lock().await;
        runtime
            .initialize_first_entry_position(actor)
            .map_err(debug)?;
        let mut states = owner.states.spell_states.lock().await;
        assert!(
            states
                .initialize(
                    &runtime,
                    actor,
                    session,
                    crate::spell::cast::CharacterCastFacts {
                        vocation: crate::spell::Vocation::from_key(build.vocation())
                            .ok_or("vocation")?,
                        magic_level: u32::from(build.magic().0),
                        ..crate::gameplay_transport::actor_spell::tests::FACTS
                    },
                    (0, 0),
                    owner.owner_now(),
                )
                .is_some()
        );
        assert!(states.load_owned_build(&runtime, actor, session, &build));
        states
            .get_mut(&runtime, actor, session)
            .ok_or("actor")?
            .enable_owned_training(&build, formula)
            .map_err(debug)?;
        states.load_stamina(&runtime, actor, session, rested);
    }
    owner.open_list(true).await.ok_or("a new list")?;
    let journal = std::sync::Arc::clone(owner.states.journal.get().ok_or("the list is on")?);
    assert!(owner.track_restored(session, actor, &AdmissionPosition::FirstLogin, fence));
    let item_fence = fence.item_fence();
    let hunt = async |now| {
        let runtime = owner.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        states.hunting_experience(&runtime, actor, session, now);
        states.live_stamina(actor, session)
    };
    let before = receipts(h).await?;

    // Recorded, and memory counts it as banked. Nothing saves yet, so a process that ends now
    // leaves the stored build as it was, tries and stamina alike.
    hit(&owner, actor, session, formula).await?;
    let spent = hunt(120_000_000).await.ok_or("stamina")?;
    assert!(spent < rested);
    assert_eq!(
        owner.save_spell_training(actor, session, false).await,
        TrainingSave::NotApplicable,
        "no level is reached, so the next round takes it"
    );
    assert!(!owner.owes_training(session));
    owner.record_everybody_s_training(&journal).await;
    {
        let runtime = owner.runtime.lock().await;
        let states = owner.states.spell_states.lock().await;
        assert!(!states.has_training_to_flush(&runtime, actor, session));
        assert!(!states.stamina_to_flush(actor, session));
    }
    assert!(owner.owes_training(session));
    assert_eq!(receipts(h).await?, before);
    assert_eq!(stored_stamina().await?, i32::from(rested));

    // The store is behind memory, so the writer outside the list leaves the next minutes alone.
    let spent = hunt(600_000_000).await.ok_or("stamina")?;
    assert_eq!(
        owner.save_hunting_stamina(actor, session).await,
        TrainingSave::Unknown
    );
    assert_eq!(receipts(h).await?, before);

    // The next tries take the minutes along. Both entries are one receipt, and a forced save
    // answers when it is durable.
    hit(&owner, actor, session, formula).await?;
    owner.record_everybody_s_training(&journal).await;
    let stop = CancellationToken::new();
    let (end, played) = tokio::join!(owner.run_list_saver(&stop), async {
        let played = async {
            let saved = owner.save_spell_training(actor, session, true).await;
            assert_eq!(
                saved,
                TrainingSave::NotApplicable,
                "nothing new, and all is saved"
            );
            assert!(!owner.owes_training(session));
            assert_eq!(receipts(h).await?, before + 1);
            assert_eq!(stored_stamina().await?, i32::from(spent));
            let stored = h
                .root
                .read_character_build_state(&authority, character)
                .await
                .map_err(debug)?;
            assert!(stored.skills() > build.skills());

            // The end of a session saves what is recorded. What comes after it goes past the
            // closed list.
            hit(&owner, actor, session, formula).await?;
            owner.record_everybody_s_training(&journal).await;
            let left = owner
                .leave_list([item_fence], Duration::from_secs(5))
                .await
                .ok_or("everything is saved")?;
            assert_eq!(receipts(h).await?, before + 2);
            hit(&owner, actor, session, formula).await?;
            assert_eq!(
                owner.save_spell_training(actor, session, true).await,
                TrainingSave::Saved
            );
            assert_eq!(receipts(h).await?, before + 3);
            drop(left);
            Ok::<(), Box<dyn std::error::Error>>(())
        }
        .await;
        stop.cancel();
        played
    });
    played?;
    assert_eq!(end, RunEnd::Saved);
    Ok(())
}
