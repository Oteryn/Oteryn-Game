use super::super::{
    fixture::{Harness, id},
    item_forge_fixtures::support::seed_items,
};
use super::TestResult;
use super::support::{self, Client, runtime as client};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use client::raw_feature::loop_training as wire;
use oteryn_client_ui::training::{self as ui, Panel};

#[test]
fn client_e2e_p15_exercise_last_charge() -> TestResult {
    support::scenario(support::Case::P15)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    seed_items(h, &[(80, "oteryn:item.tibia.i28555", 1, 0)]).await?;
    sqlx::query("INSERT INTO game_item_timed_states(item_instance_id,charges,state_revision) VALUES(encode($1,'hex')::uuid,1,1)")
        .bind(id(80).as_slice()).execute(&h.pool).await?;
    support::with_step_peer(owner, admitted, async |mut session| {
        let mut panel = Panel {
            selected: true,
            ..Default::default()
        };
        let weapon = support::carried_handle_by_appearance(&session, 28555)?;
        let dummy = support::map_handle(&session, 28558)?;
        let start = |weapon: u64| {
            let mut payload = vec![8, 1];
            support::varint_field(&mut payload, 16, weapon);
            support::varint_field(&mut payload, 24, dummy.get());
            payload
        };
        assert_eq!(
            send(&mut session, &mut panel, start(u64::MAX)).await?,
            client::CommandStatus::Rejected
        );
        assert_eq!(panel.feedback, "The server refused the training request");
        assert_eq!(
            support::count(h, "SELECT count(*) FROM game_character_exercise_receipts").await?,
            0
        );

        assert_eq!(
            send(&mut session, &mut panel, start(weapon.get())).await?,
            client::CommandStatus::Accepted
        );
        assert_eq!(panel.charges, Some(1));
        assert_eq!(panel.feedback, "Exercise training is running");
        tokio::time::timeout(std::time::Duration::from_secs(10), async {
            while support::count(h, "SELECT count(*) FROM game_character_exercise_receipts").await?
                == 0
            {
                session
                    .service_liveness(std::time::Duration::from_millis(50))
                    .await?;
            }
            TestResult::Ok(())
        })
        .await??;
        assert_eq!(
            send(&mut session, &mut panel, vec![8, 2]).await?,
            client::CommandStatus::Accepted
        );
        assert_eq!(panel.charges, Some(0));
        assert_eq!(panel.feedback, "Exercise training stopped or settled");
        let receipt: (i32, i32) = sqlx::query_as(
            "SELECT charges_before,charges_after FROM game_character_exercise_receipts",
        )
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(receipt, (1, 0));
        Ok(())
    })
    .await
}

async fn send(
    session: &mut Client,
    panel: &mut Panel,
    payload: Vec<u8>,
) -> TestResult<client::CommandStatus> {
    let command = client::raw_feature::FeatureCommand {
        capability: wire::CAPABILITY_TRAINING_V1,
        kind: wire::COMMAND_TYPE_EXERCISE_TRAINING,
        payload,
    };
    assert!(ui::request(panel, command.kind));
    let result = client::raw_feature::send(session, &command).await?;
    assert!(!ui::apply(panel, &command, &result));
    Ok(result.status)
}
