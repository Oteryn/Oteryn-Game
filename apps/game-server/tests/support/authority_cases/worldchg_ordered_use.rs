//! The ordered World-event writer uses the live item fence and locks attempts by World and reset.
use crate::bestiary_postgres_harness as fixture;
use crate::durability::{
    fresh_admission::FreshAdmissionStore, item_transfer::CurrentCharacterItemFence,
    world_event::changes::counters::ordered_use::MummyDeath,
};
use crate::foundation::{CommandId, CommandRef, ScopeOwnershipGeneration};
use oteryn_gameplay_world_change::counter::ordered_use::{Death, Outcome, State, mummy};
use sqlx::types::Json;

struct Premium;
impl crate::durability::quest_state::grizzly::GrizzlyPremiumGate for Premium {
    async fn task_permitted(
        &self,
        _: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        _: [u8; 16],
    ) -> Result<bool, crate::durability::DurabilityError> {
        Ok(true)
    }
}

#[test]
fn worldchg_ordered_use_postgres_fifth_jar_and_replay() -> fixture::TestResult {
    let Some(admin) = fixture::configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            fixture::runtime()
                .map_err(fixture::debug)?
                .block_on(async {
                    let h = fixture::Harness::create_with_admission_seed(
                        admin,
                        "ordered_world_change_use",
                        false,
                        false,
                    )
                    .await?;
                    let result = exercise(&h).await;
                    h.cleanup().await?;
                    result
                })
                .map_err(fixture::debug)
        })?
        .join()
        .map_err(|_| "ordered-use fixture thread failed")?
        .map_err(Into::into)
}

async fn exercise(h: &fixture::Harness) -> fixture::TestResult {
    let runtime_scope = fixture::scope()?;
    let world = runtime_scope.world_id();
    sqlx::query("INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month) VALUES(encode($1,'hex')::uuid,1,$2,'map-1',$2,$2,$2,'TIBIA_SERVER_SAVE_BERLIN_06',1,'2031-06-13T12:00:00Z','2031-06')")
        .bind(world.as_bytes().as_slice()).bind([7u8;32].as_slice()).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,1)")
        .bind(world.as_bytes().as_slice())
        .execute(&h.pool)
        .await?;
    let seal = h.recovery.seal_current().map_err(fixture::debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(fixture::debug)?;
    let before_admission = fixture::fence(1)?.item_fence();
    let session = before_admission.game_session_id;
    let command = |number| -> fixture::TestResult<_> {
        Ok(CommandRef::new(
            session,
            CommandId::new(number).map_err(fixture::debug)?,
        ))
    };
    let last = mummy::RULES.steps - 1;
    assert_eq!(
        h.root
            .use_mummy_jar(
                &authority,
                &h.node,
                before_admission,
                1,
                command(1)?,
                last,
                &Premium
            )
            .await?,
        None
    );
    // The refused use returned its holder; wait until the root is ready again.
    h.root.await_ready().await?;
    super::engnpc2_live_transport::fresh(h).await?;
    let (current, _) = FreshAdmissionStore::from_root(h.root.clone())
        .current_session_at(session)
        .await?;
    let lease = current.current_character_lease();
    let fence = CurrentCharacterItemFence {
        character_id: crate::domain::CharacterId::from_bytes(*lease.character_id().as_bytes())
            .map_err(fixture::debug)?,
        game_session_id: current.current_game_session_id(),
        connection_generation: current.current_connection_generation(),
        character_lease_generation: lease.generation(),
        runtime_scope: current.current_runtime_scope(),
        scope_ownership_generation: current.current_scope_generation(),
    };
    assert_eq!(fence.game_session_id, session);
    assert_eq!(fence.runtime_scope, runtime_scope);
    assert_ne!(
        fence.character_lease_generation,
        before_admission.character_lease_generation
    );
    let used = |reference, step| {
        h.root
            .use_mummy_jar(&authority, &h.node, fence, 1, reference, step, &Premium)
    };
    let attempt = |reference, step| {
        let used = used(reference, step);
        async move { used.await.map(|result| result.map(|result| result.outcome)) }
    };
    let seed = |completed| {
        sqlx::query(
            "INSERT INTO game_world_change_ordered_use(world_id,change_key,reset_epoch,state)
            VALUES(encode($1,'hex')::uuid,$2,1,$3)
            ON CONFLICT(world_id,change_key,reset_epoch) DO UPDATE SET state=EXCLUDED.state",
        )
        .bind(world.as_bytes().as_slice())
        .bind(mummy::KEY)
        .bind(Json(State {
            completed,
            ..State::default()
        }))
        .execute(&h.pool)
    };
    // The jars break in any order, so only a jar that is already broken refuses.
    seed(1).await?;
    assert_eq!(attempt(command(2)?, 0).await?, Some(Outcome::OutOfOrder));
    sqlx::query("INSERT INTO game_world_change_use_cooldowns VALUES(encode($1,'hex')::uuid,$2,encode($3,'hex')::uuid,0,9223372036854775807)")
        .bind(world.as_bytes().as_slice()).bind(mummy::KEY).bind(fence.character_id.as_bytes().as_slice())
        .execute(&h.pool).await?;
    // A failed jar holds back this character's next use of every other jar.
    assert_eq!(attempt(command(3)?, last).await?, Some(Outcome::Cooldown));

    // Seed the first four successes. The last jar keeps its real production draw, so
    // the case spends new commands until one of them opens the tomb.
    seed(last).await?;
    let mut number = 4;
    // The root has one holder and a use never waits for it, so the retry that arrives
    // while the first use is in flight waits for the holder, as its live caller does.
    loop {
        sqlx::query("DELETE FROM game_world_change_use_cooldowns WHERE change_key=$1")
            .bind(mummy::KEY)
            .execute(&h.pool)
            .await?;
        let retry = async {
            h.root.await_ready().await?;
            Ok::<_, Box<dyn std::error::Error>>(attempt(command(number)?, last).await?)
        };
        let (first, replay) = tokio::join!(attempt(command(number)?, last), retry);
        let first = first?;
        assert_eq!(replay?, first);
        if first == Some(Outcome::Opened) {
            break;
        }
        assert_eq!(first, Some(Outcome::Failed));
        number += 1;
        assert!(number < 1_000, "the last jar never broke");
        h.root.await_ready().await?;
    }
    assert!(
        used(command(number)?, last)
            .await?
            .is_some_and(|result| result.replay)
    );
    assert_eq!(attempt(command(number)?, 0).await?, None);
    assert_eq!(
        h.root
            .reconcile_mummy_use(&authority, runtime_scope, 1, command(number)?, last)
            .await?,
        Some(Outcome::Opened),
    );
    assert_eq!(
        h.root
            .reconcile_mummy_use(&authority, runtime_scope, 1, command(number)?, 0)
            .await?,
        None,
    );
    assert_eq!(
        attempt(command(number + 1)?, last).await?,
        Some(Outcome::OutOfOrder)
    );

    let read = || async {
        let Json(state): Json<State> = sqlx::query_scalar(
            "SELECT state FROM game_world_change_ordered_use
            WHERE world_id=encode($1,'hex')::uuid AND change_key=$2 AND reset_epoch=1",
        )
        .bind(world.as_bytes().as_slice())
        .bind(mummy::KEY)
        .fetch_one(&h.pool)
        .await?;
        Ok::<_, sqlx::Error>(state)
    };
    let opened = read().await?.opened_ms.ok_or("fifth jar opened the tomb")?;
    let generation = ScopeOwnershipGeneration::new(1).map_err(fixture::debug)?;
    for member in [Death::Boss, Death::Boss, Death::Guard(0)] {
        h.root
            .record_mummy_death(
                &authority,
                &h.node,
                runtime_scope,
                generation,
                MummyDeath {
                    epoch: 1,
                    at_ms: opened,
                    member,
                },
            )
            .await?;
    }
    let after = read().await?;
    assert_eq!(after.completed, mummy::RULES.steps);
    assert!(after.boss_defeated);
    assert_eq!(after.defeated_guards, 1);
    let fearless_progress: i64 = sqlx::query_scalar(
        "SELECT progress FROM game_character_achievement_progress
         WHERE character_id=encode($1,'hex')::uuid AND achievement_key='oteryn:achievement/fearless'",
    ).bind(fence.character_id.as_bytes().as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(fearless_progress, 1);
    Ok(())
}
