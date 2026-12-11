use super::{
    AdmittedSession, Case, ComposedFreshAdmission, Harness, TestResult, id, postgres_case,
};
use oteryn_client_ui::{
    house_podium::{Panel, direction_label, display_kind_label},
    house_podium_flags::{decode_projection, set_payload},
};
use oteryn_dev_client::client_runtime::{
    cui3::house_podium as wire,
    raw_feature::{self, FeatureCommand},
};

#[test]
fn client_e2e_w18_podium_projection_and_stale_edit_refusal() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    postgres_case(
        "client_e2e_w18_podium_projection_and_stale_edit_refusal",
        Case::Client,
    )
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    key: &str,
) -> TestResult {
    super::super::source_boss_handoff_fixtures::with_client_peer(
        owner,
        admitted,
        async |mut peer| {
            assert!(peer.world_object_overlay().is_empty());
            let panel = Panel {
                selected: peer.is_selected(150),
                ..Default::default()
            };
            assert!(panel.selected);
            let set = wire::SetRequest {
                item: id(71),
                expected_revision: 0,
                display_kind: 3,
                direction: 2,
                key: key.into(),
            };
            let save = FeatureCommand {
                capability: 150,
                kind: wire::COMMAND_SET,
                payload: set_payload(&panel, &set).ok_or("podium edit control")?,
            };
            let projection = FeatureCommand {
                capability: 150,
                kind: wire::COMMAND_PROJECTION,
                payload: set.item.to_vec(),
            };
            for expected in [
                wire::SetResult::Accepted { revision: 1 },
                wire::SetResult::Refused(wire::SetRefusal::Changed),
            ] {
                let reply = raw_feature::send(&mut peer, &save).await?;
                assert_eq!(reply.status, raw_feature::CommandStatus::Accepted);
                assert_eq!(wire::SetResult::decode(&reply.payload), Some(expected));
                let reply = raw_feature::send(&mut peer, &projection).await?;
                assert_eq!(reply.status, raw_feature::CommandStatus::Accepted);
                let (display, flags) = decode_projection(&panel, &reply.payload)
                    .flatten()
                    .ok_or("committed display preview")?;
                assert_eq!(flags, None);
                assert_eq!(display.key, key);
                assert_eq!(
                    display_kind_label(&display.display_kind.to_string()),
                    Some("creature")
                );
                assert_eq!(
                    direction_label(&display.direction.to_string()),
                    Some("south")
                );
                let row: (String, String) = sqlx::query_as(
                    "SELECT revision::text,display_key FROM game_house_podium_displays",
                )
                .fetch_one(&h.pool)
                .await?;
                assert_eq!(row, (display.revision.to_string(), display.key));
                assert_eq!(display.revision, 1);
            }
            Ok(())
        },
    )
    .await?;
    Ok(())
}
