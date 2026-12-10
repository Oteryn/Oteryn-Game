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

#[test]
fn party_skull_projection_uses_durable_facts_and_rejects_bad_query_postgres() -> TestResult {
    support::scenario(Case::S02)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    let policy = h.readiness_world_policy_revision().await?;
    sqlx::query("INSERT INTO game_control_field_policy_grants VALUES(session_user,encode($1,'hex')::uuid,$2)")
        .bind(id(42).as_slice()).bind(&policy).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_spell_field_world_policies(world_id,world_policy_revision,world_type,protection_level,in_fight_ms,source_pin,control_role,decision_identity) VALUES(encode($1,'hex')::uuid,$2,2,8,60000,'99902524e052f37574194466c2949c576e4ab269',session_user,'ce2e-s02')")
        .bind(id(42).as_slice()).bind(&policy).execute(&h.pool).await?;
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
            client
                .service_liveness(std::time::Duration::from_millis(300))
                .await?;
            assert!(client.take_events().into_iter().any(
                |event| matches!(event, SessionEvent::PartyIcons(delta) if delta.value == expected)
            ));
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
