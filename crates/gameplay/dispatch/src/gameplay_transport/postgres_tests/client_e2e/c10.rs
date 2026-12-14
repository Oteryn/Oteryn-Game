use super::super::{TestResult, client_e2e_runtime as support};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_client_runtime::{raw_feature, rest_status};
use oteryn_client_ui::rest_status::{RestStatusPanel, panel_text, request};
use oteryn_session::CommandStatus;

#[test]
fn client_e2e_c10_rest_regenerates_soul_and_rejects_a_bad_refresh() -> TestResult {
    super::run_rest_cases(
        stringify!(client_e2e_c10_rest_regenerates_soul_and_rejects_a_bad_refresh),
        &[super::RestCase {
            client: true,
            soul: Some(99),
            ..super::PREMIUM_INSIDE
        }],
    )
}

pub(super) async fn exercise(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    support::play(owner, admitted, async |mut client| {
        assert_eq!(client.actor_vitals().ok_or("restored soul")?.soul, 100);
        let mut panel = RestStatusPanel {
            selected: true,
            ..RestStatusPanel::default()
        };
        let mut query = raw_feature::FeatureCommand {
            capability: rest_status::CAPABILITY_REST_STATUS_V1,
            kind: rest_status::COMMAND_TYPE_REST_STATUS_QUERY,
            payload: request(&mut panel).ok_or("rest refresh")?,
        };
        let accepted = raw_feature::send(&mut client, &query).await?;
        assert_eq!(accepted.status, CommandStatus::Accepted);
        assert!(panel.finish(true, &accepted.payload));
        let text = panel_text(&panel);
        assert!(text.contains("Inside resting area"));
        assert!(text.contains("Soul regeneration: active"));

        query.payload.push(1);
        let refusal = raw_feature::send(&mut client, &query).await?;
        assert_eq!(refusal.status, CommandStatus::Rejected);
        assert!(!panel.finish(false, &refusal.payload));
        assert!(panel.snapshot.is_none());
        assert_eq!(
            panel_text(&panel),
            "Rest status could not be refreshed. Try Refresh."
        );
        assert_eq!(
            client
                .actor_vitals()
                .ok_or("soul after refused refresh")?
                .soul,
            100
        );
        Ok(())
    })
    .await
}
