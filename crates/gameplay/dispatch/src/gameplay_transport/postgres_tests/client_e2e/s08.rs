//! Expert fight modes show the accepted stance and retain it on a black-skull restriction.
use super::super::fixture::{Harness, debug, id};
use super::TestResult;
use super::support::{self, Case};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_client_runtime::{
    pvp_expert as wire,
    raw_feature::{self, FeatureCommand},
};
use oteryn_protocol_oteryn::refusal_detail::{RefusalDetail, split_command_refusal_detail};
use oteryn_session::SessionEvent;

#[test]
fn expert_mode_remains_peaceful_after_black_skull_refusal_postgres() -> TestResult {
    support::scenario(Case::S08)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    support::open_pvp(h).await?;
    sqlx::query("INSERT INTO game_character_pvp_state(character_id,world_id,skull,skull_until) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,2,clock_timestamp()+interval '1 day')")
        .bind(id(41).as_slice()).bind(id(42).as_slice()).execute(&h.pool).await?;
    support::with_client(
        owner,
        admitted,
        oteryn_protocol_oteryn::CharacterId::decode(&id(41)).map_err(debug)?,
        async |mut client| {
            let peaceful = wire::ExpertFightModes {
                expert: wire::ExpertMode::WhiteHand,
                ..Default::default()
            };
            let request = |modes| FeatureCommand {
                capability: wire::CAPABILITY_PVP_EXPERT_V1,
                kind: wire::COMMAND_TYPE_EXPERT_FIGHT_MODES_INTENT,
                payload: wire::encode_expert_fight_modes(&modes),
            };
            let allowed = raw_feature::send(&mut client, &request(peaceful)).await?;
            assert_eq!(
                wire::attack::decode_attack_intent_result(&allowed.payload).map_err(debug)?,
                wire::attack::AttackIntentDisposition::Ok
            );
            let barred = raw_feature::send(
                &mut client,
                &request(wire::ExpertFightModes {
                    expert: wire::ExpertMode::RedFist,
                    ..peaceful
                }),
            )
            .await?;
            let (body, detail) = split_command_refusal_detail(&barred.payload).map_err(debug)?;
            assert_eq!(
                wire::attack::decode_attack_intent_result(body).map_err(debug)?,
                wire::attack::AttackIntentDisposition::Rejected
            );
            assert_eq!(detail, Some(RefusalDetail::BlackSkullModeRestricted));
            client
                .service_liveness(std::time::Duration::from_millis(250))
                .await?;
            let displayed = client
                .take_events()
                .into_iter()
                .filter_map(|event| match event {
                    SessionEvent::ExpertFightModes(delta) => Some(delta.value),
                    _ => None,
                })
                .last();
            assert_eq!(displayed, Some(peaceful));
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
    assert_eq!(skull, 2);
    Ok(())
}
