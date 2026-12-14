use super::{AdmittedSession, Case, ComposedFreshAdmission, Harness, TestResult, scenario, wire};
use crate::gameplay_transport::connection::ConnectionEnd;
use oteryn_client_ui::daily_boost::{DailyBoostPanel, Intent, apply_result, request};
use oteryn_dev_client::client_runtime::raw_feature;

#[test]
fn client_e2e_w13_daily_boost_and_unavailable_pools() -> TestResult {
    scenario(
        "client_e2e_w13_daily_boost_and_unavailable_pools",
        Case::Client,
    )
}

pub(super) async fn exercise(
    h: &Harness,
    mut owner: ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    let send = async |mut peer: oteryn_session::Session<tokio::io::DuplexStream>| -> TestResult<_> {
        let mut panel = DailyBoostPanel {
            selected: peer.is_selected(wire::CAPABILITY_DAILY_BOOST_V1),
            ..Default::default()
        };
        let command = request(
            &mut panel,
            Intent {
                command: wire::COMMAND_TYPE_DAILY_BOOST_QUERY,
                payload: Vec::new(),
            },
        )
        .ok_or("daily boost control")?;
        let reply = raw_feature::send(&mut peer, &command).await?;
        apply_result(&mut panel, &reply);
        assert!(!panel.pending);
        Ok((panel, reply.status))
    };
    use super::super::source_boss_handoff_fixtures::with_client_peer;
    let (end, (panel, status)) = with_client_peer(&owner, admitted, send).await?;
    let ConnectionEnd::AdmittedThenDisconnected(admitted) = end else {
        return Err(format!("boost peer ended {end:?}").into());
    };
    assert_eq!(status, raw_feature::CommandStatus::Accepted);
    assert_eq!(panel.feedback, None);
    let boost = panel.boost.ok_or("visible boost selection")?;
    let row = || {
        sqlx::query_as::<_, (String, String, String)>(
            "SELECT reset_epoch::text,creature_key,boss_key FROM game_world_daily_boosts",
        )
        .fetch_all(&h.pool)
    };
    let stored = [(
        boost.reset_epoch.to_string(),
        boost.creature_key,
        boost.boss_key,
    )];
    assert_eq!(boost.reset_epoch, 0);
    assert_eq!(row().await?, stored);

    owner.active_generation = None;
    let (_, (panel, status)) = with_client_peer(&owner, admitted, send).await?;
    assert_eq!(status, raw_feature::CommandStatus::Rejected);
    assert!(panel.boost.is_none());
    assert_eq!(panel.feedback, Some("The server refused the action"));
    assert_eq!(row().await?, stored);
    Ok(())
}
