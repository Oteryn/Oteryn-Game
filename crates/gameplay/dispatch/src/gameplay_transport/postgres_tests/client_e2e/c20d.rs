use super::super::{TestResult, client_e2e_runtime as support};
use crate::foundation::MovementLocalPosition;
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};

#[test]
fn client_e2e_c20d_temple_respawn_requires_a_committed_death() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let name = stringify!(client_e2e_c20d_temple_respawn_requires_a_committed_death);
    super::client_case(super::ClientDeathCase::Temple, false, name)?;
    super::client_case(super::ClientDeathCase::Temple, true, name)
}

pub(super) async fn exercise(
    pool: &sqlx::PgPool,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    temple: MovementLocalPosition,
    unbound: bool,
) -> TestResult {
    let temple_wire = {
        let runtime = owner.runtime.lock().await;
        owner
            .wire_position_frame(&runtime)
            .and_then(|frame| frame.project(temple))
            .ok_or("temple frame")?
    };
    let occurrence = super::play_client_death(owner, admitted, async |mut client| {
        let start = client.world_spatial().actor_position;
        assert_ne!(start, temple_wire);
        if unbound {
            assert!(
                owner
                    .states
                    .progression_sessions
                    .lock()
                    .map_err(super::super::fixture::debug)?
                    .remove(&admitted.game_session_id)
                    .is_some()
            );
        }
        support::lethal_hit(owner, admitted).await?;
        let deadline = tokio::time::Instant::now() + super::DEATH_OBSERVATION;
        super::wait_for_client_state(&mut client, deadline, "lethal vitals", |client| {
            client
                .actor_vitals()
                .is_some_and(|vitals| vitals.health == 0)
        })
        .await?;
        assert_eq!(client.world_spatial().actor_position, start);
        let occurrence = client
            .actor_vitals()
            .and_then(|vitals| vitals.death_occurrence_id);
        if unbound {
            assert_eq!(occurrence, None);
            // Keep serving the connection over several 250 ms visibility refreshes: without a
            // committed death the actor must stay dead where it fell.
            client
                .service_liveness(std::time::Duration::from_secs(2))
                .await?;
            assert_eq!(client.actor_vitals().map(|vitals| vitals.health), Some(0));
            assert_eq!(client.world_spatial().actor_position, start);
        } else {
            assert!(occurrence.is_some());
            super::wait_for_client_state(&mut client, deadline, "temple respawn", |client| {
                client.world_spatial().actor_position == temple_wire
                    && client.actor_vitals().is_some_and(|vitals| {
                        vitals.health == vitals.max_health
                            && vitals.health > 0
                            && vitals.death_occurrence_id.is_none()
                    })
            })
            .await?;
        }
        Ok(occurrence)
    })
    .await?;
    let receipts: Vec<Vec<u8>> = sqlx::query_scalar(
        "SELECT uuid_send(death_occurrence_id) FROM game_character_death_receipts",
    )
    .fetch_all(pool)
    .await?;
    assert_eq!(
        receipts,
        occurrence
            .map(|id| id.to_vec())
            .into_iter()
            .collect::<Vec<_>>()
    );
    let pending: i64 = sqlx::query_scalar("SELECT count(*) FROM game_character_pending_respawns")
        .fetch_one(pool)
        .await?;
    assert_eq!(pending, 0);
    Ok(())
}
