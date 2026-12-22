//! Expert fight modes show the accepted stance and retain it on a black-skull restriction.
use super::super::client_e2e_wait::for_events;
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
            let restricted = wire::ExpertFightModes {
                expert: wire::ExpertMode::RedFist,
                ..peaceful
            };
            let barred = raw_feature::send(&mut client, &request(restricted)).await?;
            let (body, detail) = split_command_refusal_detail(&barred.payload).map_err(debug)?;
            assert_eq!(
                wire::attack::decode_attack_intent_result(body).map_err(debug)?,
                wire::attack::AttackIntentDisposition::Rejected
            );
            assert_eq!(detail, Some(RefusalDetail::BlackSkullModeRestricted));
            let mut events = for_events(&mut client, "expert fight modes", |_, events| {
                events
                    .iter()
                    .any(|event| matches!(event, SessionEvent::ExpertFightModes(_)))
            })
            .await?;
            // A second refused command: the first one's publications precede its result.
            let repeated = raw_feature::send(&mut client, &request(restricted)).await?;
            let (body, _) = split_command_refusal_detail(&repeated.payload).map_err(debug)?;
            assert_eq!(
                wire::attack::decode_attack_intent_result(body).map_err(debug)?,
                wire::attack::AttackIntentDisposition::Rejected
            );
            events.extend(client.take_events());
            let displayed = events.into_iter().rev().find_map(|event| match event {
                SessionEvent::ExpertFightModes(delta) => Some(delta.value),
                _ => None,
            });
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
