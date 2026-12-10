//! The live client receives icon state derived from durable membership and skull facts.
use super::super::fixture::{Harness, debug, id};
use super::TestResult;
use super::support::{self, Case};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_client_runtime::{
    party_skull as wire,
    raw_feature::{self, CommandStatus, FeatureCommand},
};
use oteryn_session::SessionEvent;
use std::time::Duration;

#[test]
fn party_skull_projection_uses_durable_facts_and_rejects_bad_query_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    support::scenario(Case::S02)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    support::open_pvp(h).await?;
    sqlx::query("INSERT INTO game_character_pvp_state(character_id,world_id,skull,skull_until) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,clock_timestamp()+interval '1 day')")
        .bind(id(41).as_slice()).bind(id(42).as_slice()).execute(&h.pool).await?;
    let actor = admitted.runtime_actor.ok_or("player actor")?;
    support::with_client(
        owner,
        admitted,
        oteryn_protocol_oteryn::CharacterId::decode(&id(41)).map_err(debug)?,
        async |mut client| {
            let mut request = FeatureCommand {
                capability: wire::CAPABILITY_PARTY_SKULL_V1,
                kind: wire::COMMAND_TYPE_PARTY_SKULL_QUERY,
                payload: Vec::new(),
            };
            let reply = raw_feature::send(&mut client, &request).await?;
            assert_eq!(reply.status, CommandStatus::Accepted);
            let expected = wire::decode_party_icons(&reply.payload).map_err(debug)?;
            assert_eq!(expected.len(), 1);
            assert_eq!(
                (
                    expected[0].entity.identity,
                    expected[0].shield,
                    expected[0].skull
                ),
                (actor.placement_identity(), 0, 4)
            );
            request.payload = vec![8, 2];
            assert_eq!(
                raw_feature::send(&mut client, &request).await?.status,
                CommandStatus::Rejected
            );
            // The query replies immediately. Visibility publishes its own icon update.
            let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
            loop {
                let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
                assert!(!remaining.is_zero(), "waiting for the matching party icon update");
                if client.wait_for_events(remaining).await?.into_iter().any(
                    |event| matches!(event, SessionEvent::PartyIcons(delta) if delta.value == expected)
                ) {
                    break;
                }
            }
            Ok(())
        },
    )
    .await?;
    let skull: i16 = sqlx::query_scalar(
        "SELECT skull FROM game_character_pvp_state WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(id(41).as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(skull, 1);
    Ok(())
}
