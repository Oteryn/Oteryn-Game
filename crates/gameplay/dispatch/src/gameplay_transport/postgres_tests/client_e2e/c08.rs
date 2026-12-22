use super::super::{TestResult, client_e2e_runtime as support};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::world_required_capabilities::offered_for_scope;
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_client_runtime::{condition_status, raw_feature};
use oteryn_client_ui::condition_status::{ConditionStatusPanel, panel_text, request};
use oteryn_protocol_oteryn::{
    item_view::CAPABILITY_ITEM_VIEW_MOVE_V1, world_object::CAPABILITY_ITEM_USE_V1,
    world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES,
};
use oteryn_session::CommandStatus;

#[test]
fn client_e2e_c08_food_condition_is_presented_and_invalid_refresh_is_refused() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::potion_case(
        super::Case::ClientCondition,
        stringify!(client_e2e_c08_food_condition_is_presented_and_invalid_refresh_is_refused),
    )
}

pub(super) async fn exercise(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
) -> TestResult {
    let supported = &[
        CAPABILITY_ITEM_VIEW_MOVE_V1,
        CAPABILITY_WORLD_SPATIAL_ENTITIES,
        CAPABILITY_ITEM_USE_V1,
        condition_status::CAPABILITY_CONDITION_STATUS_V1,
    ];
    // This qualified-room fixture serves the item-use and condition owners without a bundle map,
    // so it takes the bundle-scope offer the server would compute for this generation.
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(offered_for_scope(true, owner.active_generation), supported)
            .ok_or("food and condition status capabilities")?;
    assert_eq!(
        admitted.continuity.selected_capabilities.as_slice(),
        supported
    );
    support::play_selected(owner, admitted, async |mut client| {
        let mut panel = ConditionStatusPanel {
            selected: true,
            ..ConditionStatusPanel::default()
        };
        assert_eq!(super::c09::eat(&mut client).await?, "Use: completed");
        let mut command = raw_feature::FeatureCommand {
            capability: condition_status::CAPABILITY_CONDITION_STATUS_V1,
            kind: condition_status::COMMAND_TYPE_CONDITION_STATUS_QUERY,
            payload: request(&mut panel).ok_or("condition status refresh")?,
        };
        let result = raw_feature::send(&mut client, &command).await?;
        assert_eq!(result.status, CommandStatus::Accepted);
        assert!(panel.finish(true, &result.payload));
        assert!(panel_text(&panel).contains("Food"));
        assert!(panel.snapshot.as_ref().is_some_and(|status| {
            status
                .conditions
                .iter()
                .any(|condition| condition.icon == 15 && condition.remaining_ms > 0)
        }));

        let before = client.actor_vitals().copied();
        command.payload.push(1);
        let refused = raw_feature::send(&mut client, &command).await?;
        assert_eq!(refused.status, CommandStatus::Rejected);
        assert!(!panel.finish(false, &refused.payload));
        assert_eq!(
            panel_text(&panel),
            "Conditions could not be refreshed. Try Refresh."
        );
        assert_eq!(client.actor_vitals().copied(), before);
        Ok(())
    })
    .await
}
