use std::time::Duration;

use super::{
    AdmittedSession, ComposedFreshAdmission, EntityRef, FirstEntryOutcome, FreshAdmissionAuthority,
    Harness, TestResult, durable_state, run_expedition,
};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use oteryn_client_ui::npc_dialogue::DialoguePanel;
use oteryn_dev_client::client_runtime::npc_shop::talk;
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;
use oteryn_session::SessionEvent;

#[test]
fn client_e2e_w16_radiant_expedition_registration_and_early_return_refusal() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run_expedition(true)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
    arden: EntityRef,
    mira: EntityRef,
) -> TestResult {
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "expedition fence")?
        .ok_or("current expedition controller")?;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.item_fence = Some(fence.item_fence());
    let supported = &[3, 6];
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), supported)
            .ok_or("NPC service offer")?;
    assert_eq!(
        admitted.continuity.selected_capabilities.as_slice(),
        supported
    );
    let before = durable_state(h).await?;
    super::super::source_boss_handoff_fixtures::with_client_peer(
        owner,
        admitted,
        async |mut peer| {
            let mut panel = DialoguePanel {
                selected: true,
                ..Default::default()
            };
            for (npc, input, expected) in [
                (mira, "hi", NpcIntentDisposition::Ok),
                (mira, "return", NpcIntentDisposition::Rejected),
                (mira, "bye", NpcIntentDisposition::Ok),
                (arden, "hi", NpcIntentDisposition::Ok),
                (arden, "briefing", NpcIntentDisposition::Ok),
            ] {
                assert!(
                    peer.world_entities()
                        .is_some_and(|entities| entities.get(&npc).is_some())
                );
                let intent = panel.request(npc, input).ok_or("NPC dialogue control")?;
                let result = talk(&mut peer, &intent).await?;
                assert_eq!(result, expected, "{input}");
                panel.result(result);
                peer.service_liveness(Duration::from_millis(200)).await?;
                for event in peer.take_events() {
                    if let SessionEvent::NpcConversation(delta) = event {
                        panel.apply(delta.value);
                    }
                }
                if input == "return" {
                    assert!(
                        panel.text().contains(
                            "Have Arden enter your name in the register before travelling."
                        )
                    );
                    assert_eq!(durable_state(h).await?, before);
                }
                if input == "bye" {
                    assert!(!panel.open);
                    peer.service_liveness(Duration::from_millis(1100)).await?;
                }
            }
            assert!(panel.open);
            assert_eq!(panel.target, Some(arden));
            assert!(!panel.lines.is_empty());
            assert_eq!(
                durable_state(h).await?,
                (before.0 + 1, Some(1), 1, before.3)
            );
            Ok(())
        },
    )
    .await?;
    Ok(())
}
