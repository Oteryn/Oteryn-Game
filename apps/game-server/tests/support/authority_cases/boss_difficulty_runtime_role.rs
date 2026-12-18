//! A session-fenced 431 Open must reach its catalogue read under the shipped runtime grants.
use crate::bestiary_postgres_harness as fixture;
use oteryn_protocol_oteryn::boss_difficulty::{self as wire, Refusal, Reply, Request};
use std::time::{Duration, Instant};

#[test]
fn boss_difficulty_open_returns_a_durable_reply_under_the_runtime_role() -> fixture::TestResult {
    let Some(admin) = fixture::configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            fixture::runtime()
                .map_err(|error| error.to_string())?
                .block_on(async {
                    let h = fixture::Harness::create_with_admission_seed(
                        admin,
                        "difficulty_role",
                        true,
                        false,
                    )
                    .await?;
                    let result = exercise(&h).await;
                    h.cleanup().await?;
                    result
                })
                .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "boss difficulty runtime role thread failed")??;
    eprintln!("PG_EXECUTED boss_difficulty_open_returns_a_durable_reply_under_the_runtime_role");
    Ok(())
}

async fn exercise(h: &fixture::Harness) -> fixture::TestResult {
    super::engnpc2_live_transport::fresh(h).await?;
    let mut fence = fixture::item_fence()?;
    let (admitted, _) =
        crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
            .current_session_at(fence.game_session_id)
            .await?;
    fence.connection_generation = admitted.current_connection_generation();
    fence.character_lease_generation = admitted.current_character_lease().generation();
    fence.runtime_scope = admitted.current_runtime_scope();
    fence.scope_ownership_generation = admitted.current_scope_generation();
    let seal = h.recovery.seal_current().map_err(fixture::debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(fixture::debug)?;
    let mut connection = match h.root.checkout_ready().checkout_outcome() {
        oteryn_gameplay_durability::durability::CheckoutOutcome::Acquired(value) => Ok(value),
        oteryn_gameplay_durability::durability::CheckoutOutcome::Busy(busy) => Err(
            oteryn_gameplay_durability::durability::DurabilityError::HolderBusy(busy),
        ),
        oteryn_gameplay_durability::durability::CheckoutOutcome::Failed(error) => Err(error),
    }
    .map_err(fixture::debug)?;
    sqlx::query("SET ROLE oteryn_game_runtime")
        .execute(&mut *connection)
        .await?;
    assert!(matches!(
        connection
            .return_to_pool_observed_until(Instant::now() + Duration::from_secs(5))
            .await,
        sqlx::pool::PoolConnectionReturnDisposition::ReturnedToIdle
    ));

    // The isolated World has no published rooms. The real owner must encode and commit
    // BossUnavailable under the runtime role even though the catalogue lookup finds no row.
    let payload = wire::encode_request(&Request::OpenWithProgress {
        boss_key: "oteryn:boss.ahau".into(),
    })
    .map_err(fixture::debug)?;
    let reply = h
        .root
        .boss_difficulty_command(&authority, &h.node, fence, 1, &payload)
        .await?
        .ok_or("expected a terminal difficulty reply")?;
    assert_eq!(
        wire::decode_reply(&reply).map_err(fixture::debug)?,
        Reply::Refused {
            context: None,
            reason: Refusal::BossUnavailable,
        }
    );
    let receipt: (Vec<u8>, Vec<u8>) = sqlx::query_as(
        "SELECT request, reply FROM game_boss_difficulty_receipts
         WHERE character_id = encode($1,'hex')::uuid AND game_session_id = encode($2,'hex')::uuid
         AND connection_generation = $3::text::numeric AND command_id = 1",
    )
    .bind(fence.character_id.as_bytes().as_slice())
    .bind(fence.game_session_id.as_bytes().as_slice())
    .bind(fence.connection_generation.get().to_string())
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(receipt, (payload, reply));
    Ok(())
}
