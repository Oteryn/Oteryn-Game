//! C20d: a dead player settles and respawns in one cadence turn while other owners keep taking
//! the durability holder, and pays its death loss once.
use super::death_ml_loss_composed_fixtures::{current_fence, production_generation_with_pin};
use super::fixture::{Harness, debug, id, join_two, run};
use super::house_transfer_fixtures::hold_holder;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::DurabilityRoot;
use crate::durability::character_progression::{
    ExperienceAwardRequest, ExperienceRewardOccurrence,
};
use crate::foundation::owner_timer::SemanticTimeMicros;
use crate::foundation::{CharacterId, CharacterLease, MovementLocalPosition};
use oteryn_simulation_determinism::ExactI64;
use std::time::Duration;

/// The production experience table's level 20 floor.
const EXPERIENCE: i64 = 98_800;

#[test]
fn a_dead_player_settles_in_one_turn_on_a_busy_holder() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| run(async |admin| scenario(admin).await).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "busy death tick thread panicked")?
        .map_err(Into::into)
}

/// The durable result of every death of the test Character.
#[derive(Debug, PartialEq, Eq, sqlx::FromRow)]
struct Losses {
    deaths: i64,
    experience_before: Option<i64>,
    experience_after: Option<i64>,
    total_experience: i64,
    pending_respawns: i64,
}

async fn losses(h: &Harness) -> TestResult<Losses> {
    Ok(sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_character_death_receipts d WHERE d.character_id=s.character_id) AS deaths,
                (SELECT max(experience_before) FROM game_character_death_receipts d WHERE d.character_id=s.character_id) AS experience_before,
                (SELECT min(experience_after) FROM game_character_death_receipts d WHERE d.character_id=s.character_id) AS experience_after,
                s.total_experience::bigint AS total_experience,
                (SELECT count(*) FROM game_character_pending_respawns r WHERE r.character_id=s.character_id) AS pending_respawns
         FROM game_character_progression_state s WHERE s.character_id=$1",
    )
    .bind(sqlx::types::Uuid::from_bytes(id(41)))
    .fetch_one(&h.pool)
    .await?)
}

/// Other owners take the holder again whenever they find it free, for less than one turn's
/// recovery window in total.
async fn other_owners(root: &DurabilityRoot) -> TestResult {
    for _ in 0..4 {
        let held = loop {
            match hold_holder(root, Duration::from_millis(150)) {
                Ok(held) => break held,
                Err(_) => tokio::time::sleep(Duration::from_millis(1)).await,
            }
        };
        held.await?.map_err(debug)?;
    }
    Ok(())
}

async fn scenario(admin: String) -> TestResult {
    let h = Harness::create_with_admission_seed(admin, "death_tick_busy", false, false).await?;
    prepare_current_session(&h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let deps = Dependencies::new()?;
    let (controller, _) = production_generation_with_pin(deps.admitted.world_id, "content-1")?;
    let mut owner = deps.owner(&h, &authority);
    owner.active_generation = Some(controller.active().ok_or("active generation")?);
    let (actor, session) = (deps.actor, deps.admitted.game_session_id);
    let mut admitted = deps.admitted;
    owner.admit_progression_session(&mut admitted).await;
    let progression = owner.progression_binding(session).ok_or("progression")?;
    h.root
        .commit_character_experience(
            &authority,
            &h.node,
            current_fence(&owner, session).await?,
            ExperienceAwardRequest {
                occurrence: ExperienceRewardOccurrence::from_bytes(id(91)).map_err(debug)?,
                amount: ExactI64::new(EXPERIENCE),
                context: progression.context.clone(),
                policy_revision: progression.policy_revision.clone(),
                reward_revision: progression.reward_revision.clone(),
                policy: progression.policy.clone(),
            },
        )
        .await
        .map_err(debug)?;
    let temple = owner.home_temple(session).await.ok_or("home temple")?;
    {
        let mut runtime = deps.runtime.lock().await;
        runtime
            .initialize_first_entry_position(actor)
            .map_err(debug)?;
        runtime
            .bind_attacker_lease(
                actor,
                session,
                CharacterLease::new(CharacterId::decode(&id(41)).map_err(debug)?, 2)
                    .map_err(debug)?,
            )
            .map_err(debug)?;
    }
    deps.initialize(&owner).await;
    {
        let mut runtime = owner.runtime.lock().await;
        runtime
            .place_respawned_player(
                actor,
                session,
                MovementLocalPosition {
                    x: temple.x + 1,
                    ..temple
                },
            )
            .map_err(debug)?;
        let now = SemanticTimeMicros::from_micros(owner.owner_now().get());
        let hit = owner
            .states
            .spell_states
            .lock()
            .await
            .apply_creature_damage(&mut runtime, actor, session, 100_000, now)
            .ok_or("lethal creature hit")?;
        assert_eq!(hit.damage.health_after, 0);
    }
    let (revision, lethal) = owner
        .tick_actor_vitals(actor, session, &admitted.continuity)
        .await
        .ok_or("lethal vitals publication")?;
    assert_eq!(lethal.health, 0);
    admitted.continuity.vitals_revision = revision;
    assert_eq!(losses(&h).await?.deaths, 0);

    h.root.await_ready().await.map_err(debug)?;
    let first = hold_holder(&h.root, Duration::from_millis(1_200))?;
    let (respawned, others) = join_two(
        DurabilityRoot::with_holder_owner(owner.tick_actor_vitals(
            actor,
            session,
            &admitted.continuity,
        )),
        DurabilityRoot::with_holder_owner(async {
            first.await?.map_err(debug)?;
            other_owners(&h.root).await
        }),
    )
    .await;
    others?;
    let (revision, vitals) = respawned.ok_or("the busy turn neither settled nor respawned")?;
    assert_eq!(
        (vitals.health, vitals.mana),
        (vitals.max_health, vitals.max_mana)
    );
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(actor)
            .map_err(debug)?
            .position(),
        temple
    );

    // The repeated passes paid the loss of one death, and a further turn pays nothing.
    let settled = losses(&h).await?;
    assert_eq!((settled.deaths, settled.pending_respawns), (1, 0));
    assert_eq!(settled.experience_before, Some(EXPERIENCE));
    assert_eq!(settled.experience_after, Some(settled.total_experience));
    admitted.continuity.vitals_revision = revision;
    h.root.await_ready().await.map_err(debug)?;
    owner
        .tick_actor_vitals(actor, session, &admitted.continuity)
        .await;
    assert!(!owner.states.spell_states.lock().await.is_dead(actor));
    assert_eq!(losses(&h).await?, settled);

    drop(owner);
    drop(authority);
    drop(seal);
    h.cleanup().await?;
    eprintln!("POSTGRES_CASE_COMPLETED a_dead_player_settles_in_one_turn_on_a_busy_holder");
    Ok(())
}
//! C20d: a dead player settles and respawns in one cadence turn while other owners keep taking
//! the durability holder, and pays its death loss once.
use super::death_ml_loss_composed_fixtures::{current_fence, production_generation_with_pin};
use super::fixture::{Harness, debug, id, join_two, run};
use super::house_transfer_fixtures::hold_holder;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::DurabilityRoot;
use crate::durability::character_progression::{
    ExperienceAwardRequest, ExperienceRewardOccurrence,
};
use crate::foundation::owner_timer::SemanticTimeMicros;
use crate::foundation::{CharacterId, CharacterLease, MovementLocalPosition};
use oteryn_gameplay_combat::ability::creature_bite::CreatureBiteVitals;
use oteryn_simulation_determinism::ExactI64;
use std::time::Duration;

/// The production experience table's level 20 floor.
const EXPERIENCE: i64 = 98_800;

#[test]
fn a_dead_player_settles_in_one_turn_on_a_busy_holder() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| run(async |admin| scenario(admin).await).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "busy death tick thread panicked")?
        .map_err(Into::into)
}

/// The durable result of every death of the test Character.
#[derive(Debug, PartialEq, Eq, sqlx::FromRow)]
struct Losses {
    deaths: i64,
    experience_before: Option<i64>,
    experience_after: Option<i64>,
    total_experience: i64,
    pending_respawns: i64,
}

async fn losses(h: &Harness) -> TestResult<Losses> {
    Ok(sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_character_death_receipts d WHERE d.character_id=s.character_id) AS deaths,
                (SELECT max(experience_before) FROM game_character_death_receipts d WHERE d.character_id=s.character_id) AS experience_before,
                (SELECT min(experience_after) FROM game_character_death_receipts d WHERE d.character_id=s.character_id) AS experience_after,
                s.total_experience::bigint AS total_experience,
                (SELECT count(*) FROM game_character_pending_respawns r WHERE r.character_id=s.character_id) AS pending_respawns
         FROM game_character_progression_state s WHERE s.character_id=$1",
    )
    .bind(sqlx::types::Uuid::from_bytes(id(41)))
    .fetch_one(&h.pool)
    .await?)
}

/// Other owners take the holder again whenever they find it free, for less than one turn's
/// recovery window in total.
async fn other_owners(root: &DurabilityRoot) -> TestResult {
    for _ in 0..4 {
        let held = loop {
            match hold_holder(root, Duration::from_millis(150)) {
                Ok(held) => break held,
                Err(_) => tokio::time::sleep(Duration::from_millis(1)).await,
            }
        };
        held.await?.map_err(debug)?;
    }
    Ok(())
}

async fn scenario(admin: String) -> TestResult {
    let h = Harness::create_with_admission_seed(admin, "death_tick_busy", false, false).await?;
    prepare_current_session(&h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let deps = Dependencies::new()?;
    let (controller, _) = production_generation_with_pin(deps.admitted.world_id, "content-1")?;
    let mut owner = deps.owner(&h, &authority);
    owner.active_generation = Some(controller.active().ok_or("active generation")?);
    let (actor, session) = (deps.actor, deps.admitted.game_session_id);
    let mut admitted = deps.admitted;
    owner.admit_progression_session(&mut admitted).await;
    let progression = owner.progression_binding(session).ok_or("progression")?;
    h.root
        .commit_character_experience(
            &authority,
            &h.node,
            current_fence(&owner, session).await?,
            ExperienceAwardRequest {
                occurrence: ExperienceRewardOccurrence::from_bytes(id(91)).map_err(debug)?,
                amount: ExactI64::new(EXPERIENCE),
                context: progression.context.clone(),
                policy_revision: progression.policy_revision.clone(),
                reward_revision: progression.reward_revision.clone(),
                policy: progression.policy.clone(),
            },
        )
        .await
        .map_err(debug)?;
    let temple = owner.home_temple(session).await.ok_or("home temple")?;
    {
        let mut runtime = deps.runtime.lock().await;
        runtime
            .initialize_first_entry_position(actor)
            .map_err(debug)?;
        runtime
            .bind_attacker_lease(
                actor,
                session,
                CharacterLease::new(CharacterId::decode(&id(41)).map_err(debug)?, 2)
                    .map_err(debug)?,
            )
            .map_err(debug)?;
    }
    deps.initialize(&owner).await;
    {
        let mut runtime = owner.runtime.lock().await;
        runtime
            .place_respawned_player(
                actor,
                session,
                MovementLocalPosition {
                    x: temple.x + 1,
                    ..temple
                },
            )
            .map_err(debug)?;
        let now = SemanticTimeMicros::from_micros(owner.owner_now().get());
        let hit = owner
            .states
            .spell_states
            .lock()
            .await
            .apply_creature_damage(&mut runtime, actor, session, 100_000, now)
            .ok_or("lethal creature hit")?;
        assert_eq!(hit.damage.health_after, 0);
    }
    let (revision, lethal) = owner
        .tick_actor_vitals(actor, session, &admitted.continuity)
        .await
        .ok_or("lethal vitals publication")?;
    assert_eq!(lethal.health, 0);
    admitted.continuity.vitals_revision = revision;
    assert_eq!(losses(&h).await?.deaths, 0);

    h.root.await_ready().await.map_err(debug)?;
    let first = hold_holder(&h.root, Duration::from_millis(1_200))?;
    let (respawned, others) = join_two(
        DurabilityRoot::with_holder_owner(owner.tick_actor_vitals(
            actor,
            session,
            &admitted.continuity,
        )),
        DurabilityRoot::with_holder_owner(async {
            first.await?.map_err(debug)?;
            other_owners(&h.root).await
        }),
    )
    .await;
    others?;
    let (revision, vitals) = respawned.ok_or("the busy turn neither settled nor respawned")?;
    assert_eq!(
        (vitals.health, vitals.mana),
        (vitals.max_health, vitals.max_mana)
    );
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(actor)
            .map_err(debug)?
            .position(),
        temple
    );

    // The repeated passes paid the loss of one death, and a further turn pays nothing.
    let settled = losses(&h).await?;
    assert_eq!((settled.deaths, settled.pending_respawns), (1, 0));
    assert_eq!(settled.experience_before, Some(EXPERIENCE));
    assert_eq!(settled.experience_after, Some(settled.total_experience));
    admitted.continuity.vitals_revision = revision;
    h.root.await_ready().await.map_err(debug)?;
    owner
        .tick_actor_vitals(actor, session, &admitted.continuity)
        .await;
    assert!(!owner.states.spell_states.lock().await.is_dead(actor));
    assert_eq!(losses(&h).await?, settled);

    drop(owner);
    drop(authority);
    drop(seal);
    h.cleanup().await?;
    eprintln!("POSTGRES_CASE_COMPLETED a_dead_player_settles_in_one_turn_on_a_busy_holder");
    Ok(())
}
