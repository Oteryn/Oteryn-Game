use super::TestResult;
use super::fixture::{Harness, debug};
use crate::durability::pvp_live::read_animate_dead_black_skull_in_transaction;
use crate::durability::spell_item_transaction::{
    SpellItemError, assert_spell_item_authority_in_transaction,
};
use crate::durability::spell_owner_commit::SpellLane;
use crate::foundation::{CommandId, CommandRef, RuntimeScopeRefV1};

#[test]
fn activity_animate_dead_reads_current_black_skull_with_instance_fence() -> TestResult {
    let Some(admin) = crate::bestiary_postgres_harness::configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            crate::bestiary_postgres_harness::runtime()
                .map_err(|error| error.to_string())?
                .block_on(async {
                    let h = Harness::create_with_admission_seed(
                        admin,
                        "activity_animate_dead_skull",
                        true,
                        false,
                    )
                    .await?;
                    let result = scenario(&h).await;
                    h.cleanup().await?;
                    result
                })
                .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "Animate Dead Instance skull test panicked")??;
    Ok(())
}

async fn scenario(h: &Harness) -> TestResult {
    let entered = super::activity_runtime_fixtures::enter_fixture(h).await?;
    let fence = entered.fence;
    let RuntimeScopeRefV1::Instance { world_id, .. } = fence.runtime_scope else {
        return Err("expected a current Instance session".into());
    };
    let seal = h.recovery.seal_current().map_err(debug)?;
    let recovery = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let lane = SpellLane::for_scope(fence.runtime_scope);
    let permit = lane
        .acquire()
        .await
        .map_err(|_| "Instance spell lane unavailable")?;
    let content = entered.request.destination_content.server_artifact_digest;
    for (sequence, black) in [(1, false), (2, true)] {
        if black {
            sqlx::query(
                "INSERT INTO game_character_pvp_state(character_id,world_id,skull,skull_until)
                 VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,2,
                        clock_timestamp()+interval '1 hour')",
            )
            .bind(fence.character_id.as_bytes().as_slice())
            .bind(world_id.as_bytes().as_slice())
            .execute(&h.pool)
            .await?;
        }
        let command = CommandRef::new(
            fence.game_session_id,
            CommandId::new(sequence).map_err(debug)?,
        );
        let mut tx = h.pool.begin().await?;
        let authority = assert_spell_item_authority_in_transaction(
            &mut tx, &permit, &h.root, &recovery, &h.node, &fence, command, content,
        )
        .await
        .map_err(debug)?;
        eprintln!("ACTIVITY_ANIMATE_DEAD_SKULL reached the fenced skull read");
        assert_eq!(
            read_animate_dead_black_skull_in_transaction(&mut tx, &h.root, &authority)
                .await
                .map_err(debug)?,
            black
        );
        tx.rollback().await?;

        let mut next_tx = h.pool.begin().await?;
        assert!(matches!(
            read_animate_dead_black_skull_in_transaction(&mut next_tx, &h.root, &authority).await,
            Err(SpellItemError::Rejected(
                "authority belongs to another physical transaction"
            ))
        ));
        next_tx.rollback().await?;
        eprintln!(
            "ACTIVITY_ANIMATE_DEAD_SKULL verified black={black} and rejected transaction reuse"
        );
    }
    Ok(())
}
