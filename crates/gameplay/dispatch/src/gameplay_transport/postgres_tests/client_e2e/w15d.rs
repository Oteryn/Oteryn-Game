use super::super::client_e2e_wait::for_events;
use super::super::source_boss_handoff_fixtures::with_client_peer;
use super::{
    AdmittedSession, ComposedFreshAdmission, Harness, TestResult, run_survey, survey_progress,
};
use oteryn_client_ui::npc_dialogue::DialoguePanel;
use oteryn_dev_client::client_runtime::npc_shop::talk;
use oteryn_protocol_oteryn::{
    npc_service::NpcIntentDisposition, world_spatial_entities::EntityRef,
};
use oteryn_session::SessionEvent;

#[test]
fn client_e2e_w15d_windward_survey_and_premature_report_refusal() -> TestResult {
    run_survey(true)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    npc: EntityRef,
    character: &[u8],
) -> TestResult {
    with_client_peer(owner, admitted, async |mut peer| {
        let mut panel = DialoguePanel {
            selected: true,
            ..Default::default()
        };
        for (input, expected, progress) in [
            ("hi", NpcIntentDisposition::Ok, (0, 0, 0)),
            ("windward report", NpcIntentDisposition::Rejected, (0, 0, 0)),
            ("windward survey", NpcIntentDisposition::Ok, (1, 1, 0)),
        ] {
            let request = panel
                .request(npc, input)
                .ok_or("Windward dialogue control")?;
            let result = talk(&mut peer, &request).await?;
            assert_eq!(result, expected);
            panel.result(result);
            let events = for_events(&mut peer, "Windward dialogue", |_, events| {
                events
                    .iter()
                    .any(|event| matches!(event, SessionEvent::NpcConversation(_)))
            })
            .await?;
            for event in events {
                if let SessionEvent::NpcConversation(delta) = event {
                    panel.apply(delta.value);
                }
            }
            assert_eq!(panel.target, Some(npc));
            assert!(panel.open);
            assert_eq!(survey_progress(h, character).await?, progress);
            if input == "windward report" {
                assert!(
                    panel
                        .text()
                        .contains("I cannot file a report until you check the floor.")
                );
            }
            if input == "windward survey" {
                assert!(!panel.text().is_empty());
                assert!(!panel.text().contains("I cannot file a report"));
            }
        }
        Ok(())
    })
    .await?;
    Ok(())
}
