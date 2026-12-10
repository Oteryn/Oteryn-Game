//! VIP list group removal and refusal of a stale group selection.
use super::super::fixture::{Harness, debug, id};
use super::TestResult;
use super::support::{self, Case};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_client_runtime::vip::{self, VipCommand, vip as wire};

#[test]
fn removing_a_vip_group_updates_the_list_and_refuses_repeat_postgres() -> TestResult {
    support::scenario(Case::S04a)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    sqlx::query("INSERT INTO game_vip_lists(account_id,world_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid)")
        .bind(id(40).as_slice()).bind(id(42).as_slice()).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_vip_groups(account_id,world_id,group_no,name) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,4,'Raids')")
        .bind(id(40).as_slice()).bind(id(42).as_slice()).execute(&h.pool).await?;

    support::with_client(
        owner,
        admitted,
        oteryn_protocol_oteryn::CharacterId::decode(&id(41)).map_err(debug)?,
        async |mut client| {
            let command = |operation, number| {
                VipCommand::new(&wire::Request {
                    operation,
                    number,
                    text: String::new(),
                    icon: 0,
                    notify: false,
                    groups: Vec::new(),
                })
                .ok_or("VIP request")
            };
            let query = command(wire::Operation::Query, 0)?;
            let remove = command(wire::Operation::GroupRemove, 4)?;
            let before = vip::send(&mut client, &query).await?;
            let view: serde_json::Value = serde_json::from_str(&before.result.view)?;
            assert_eq!(
                view["groups"],
                serde_json::json!([{"group": 4, "name": "Raids"}])
            );
            assert_eq!(vip::send(&mut client, &remove).await?.result.code, 1);
            assert_eq!(vip::send(&mut client, &remove).await?.result.code, 7);
            let after = vip::send(&mut client, &query).await?;
            let view: serde_json::Value = serde_json::from_str(&after.result.view)?;
            assert_eq!(view["groups"], serde_json::json!([]));
            Ok(())
        },
    )
    .await?;
    assert_eq!(
        support::count(h, "SELECT count(*) FROM game_vip_groups").await?,
        0
    );
    Ok(())
}
