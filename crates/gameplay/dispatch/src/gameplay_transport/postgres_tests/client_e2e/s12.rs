//! The report dialog shows the durable queue number and reports invalid fields.
use super::super::fixture::{Harness, debug, id};
use super::TestResult;
use super::support::{self, Case};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_client_runtime::{
    player_report as wire,
    raw_feature::{self, FeatureCommand},
};
use oteryn_client_ui::player_report as panel;

#[test]
fn report_panel_confirms_queue_number_and_displays_refusal_postgres() -> TestResult {
    support::scenario(Case::S12)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    let comment = "The steps are blocked";
    let queued: i64 = support::with_client(
        owner,
        admitted,
        oteryn_protocol_oteryn::CharacterId::decode(&id(41)).map_err(debug)?,
        async |mut client| {
            let mut state = panel::Panel {
                selected: true,
                ..Default::default()
            };
            let mut number = 0;
            for (category, feedback) in [
                (wire::BUG_CATEGORY_MAP, "Report accepted"),
                (
                    wire::MAX_BUG_CATEGORY + 1,
                    "The server refused the report: invalid fields",
                ),
            ] {
                let command = FeatureCommand {
                    capability: wire::CAPABILITY_PLAYER_REPORT_V1,
                    kind: wire::COMMAND_TYPE_PLAYER_REPORT,
                    payload: wire::encode_player_report_request(&wire::PlayerReportRequest {
                        kind: wire::KIND_BUG,
                        category,
                        reason: 0,
                        action: 0,
                        target: String::new(),
                        comment: comment.into(),
                        map_x: 7,
                        map_y: 0,
                        map_floor: 7,
                    })
                    .map_err(debug)?,
                };
                assert!(panel::request(&mut state, command.kind));
                let reply = raw_feature::send(&mut client, &command).await?;
                panel::apply_result(&mut state, &command, &reply);
                assert_eq!(state.feedback, feedback);
                assert!(!state.pending);
                if category == wire::BUG_CATEGORY_MAP {
                    number = i64::try_from(
                        wire::decode_player_report_reply(&reply.payload)
                            .map_err(debug)?
                            .report,
                    )?;
                    assert!(number > 0);
                }
                assert_eq!(state.summary, format!("Report #{number} queued"));
            }
            Ok(number)
        },
    )
    .await?;
    let rows: Vec<(i64, String)> =
        sqlx::query_as("SELECT report_no,comment FROM game_player_reports")
            .fetch_all(&h.pool)
            .await?;
    assert_eq!(rows, [(queued, comment.into())]);
    Ok(())
}
