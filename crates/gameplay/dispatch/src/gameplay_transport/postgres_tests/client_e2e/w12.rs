use super::{Exploration, Harness, Point, TestResult, debug, exploration, scenario};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_client_ui::cyclopedia_map::{Panel, map_text};
use oteryn_dev_client::client_runtime::{cyclopedia_map as wire, raw_feature};
use oteryn_session::{StepDirection, StepDisposition};

#[test]
fn client_e2e_w12_discovery_progress_and_unaffordable_donation() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::super::kill_reward_e2e_fixtures::scenario_thread::run("client-e2e-w12", || {
        scenario(true, "client_e2e_w12", true)
    })
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    points: Vec<Point>,
) -> TestResult {
    super::super::source_boss_handoff_fixtures::with_client_peer(
        owner,
        admitted,
        async |mut peer| {
            let mut panel = Panel {
                selected: peer.is_selected(wire::CAPABILITY_CYCLOPEDIA_MAP_V1),
                floor: 7,
                ..Default::default()
            };
            assert!(panel.selected);
            assert_eq!(
                peer.step_retrying(StepDirection::South).await?.disposition,
                StepDisposition::Moved
            );
            let request = |operation, amount| -> TestResult<_> {
                let (kind, payload) = wire::request(operation, amount).map_err(debug)?;
                Ok(raw_feature::FeatureCommand {
                    capability: wire::CAPABILITY_CYCLOPEDIA_MAP_V1,
                    kind,
                    payload,
                })
            };
            let result = raw_feature::send(&mut peer, &request(3, 0)?).await?;
            assert_eq!(result.status, raw_feature::CommandStatus::Accepted);
            let map = wire::decode_result(&result.payload).map_err(debug)?;
            assert_eq!((map.code, map.found, map.discovered), (0, 2, false));
            assert_eq!(
                exploration(h).await?,
                Exploration {
                    points: points.clone(),
                    found: 65
                }
            );
            panel.map = Some(map.clone());
            assert!(map_text(&panel).contains("Visible POI overview"));

            let result = raw_feature::send(&mut peer, &request(4, 10_000_000)?).await?;
            assert_eq!(result.status, raw_feature::CommandStatus::Accepted);
            let refused = wire::decode_result(&result.payload).map_err(debug)?;
            assert_eq!(
                (refused.code, refused.pool, refused.found),
                (6, map.pool, 2)
            );
            assert_eq!(exploration(h).await?, Exploration { points, found: 65 });
            assert_eq!(panel.map, Some(map));
            Ok(())
        },
    )
    .await?;
    Ok(())
}
