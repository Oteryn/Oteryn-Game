use super::{
    AdmittedSession, ComposedFreshAdmission, Harness, TestResult, corrupt_catalogue, run_scenario,
};
use oteryn_client_ui::cyclopedia_map::RaidWarnings;
use oteryn_dev_client::client_runtime::{
    cyclopedia_map::{COMMAND_TYPE_CYCLOPEDIA_QUERY, raid_warnings as wire},
    raw_feature,
};

#[test]
fn client_e2e_w04_scheduled_raid_warnings_and_catalogue_mismatch() -> TestResult {
    run_scenario("raid:libertybay.ferumbras", false, true)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    firing: [u8; 16],
) -> TestResult {
    super::super::source_boss_handoff_fixtures::with_client_peer(owner, admitted, async |mut peer| {
        let mut overlay = RaidWarnings { selected: peer.is_selected(wire::CAPABILITY_CYCLOPEDIA_RAID_WARNINGS_V1), ..Default::default() };
        assert!(overlay.selected);
        let query = raw_feature::FeatureCommand {
            capability: wire::CAPABILITY_CYCLOPEDIA_RAID_WARNINGS_V1,
            kind: COMMAND_TYPE_CYCLOPEDIA_QUERY,
            payload: wire::QUERY.to_vec(),
        };
        let reply = raw_feature::send(&mut peer, &query).await?;
        assert_eq!(reply.status, raw_feature::CommandStatus::Accepted);
        overlay.confirmed = Some(wire::decode(&reply.payload).map_err(super::debug)?);
        assert_eq!(overlay.confirmed.as_deref(), Some([
            wire::Warning { area: 1, subarea: None },
            wire::Warning { area: 1, subarea: Some(3) },
        ].as_slice()));
        let planned = || sqlx::query_as::<_, (String, i64)>("SELECT raid_key,fired_at_ms FROM game_world_raid_firings WHERE firing_id=encode($1,'hex')::uuid")
            .bind(firing.as_slice()).fetch_one(&h.pool);
        let row = planned().await?;
        assert_eq!(row.0, "raid:libertybay.ferumbras");
        assert!(row.1 > 0);
        corrupt_catalogue(h).await?;
        let refused = raw_feature::send(&mut peer, &query).await?;
        assert_eq!(refused.status, raw_feature::CommandStatus::Rejected);
        assert!(refused.payload.is_empty());
        assert_eq!(planned().await?, row);
        Ok(())
    }).await?;
    Ok(())
}
