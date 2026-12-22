use std::time::Duration;

use super::super::death_ml_loss_composed_fixtures::current_fence;
use super::super::srx3_native_source_cast_fixtures::NativeOwnerClock;
use super::{
    AdmittedSession, ComposedFreshAdmission, EntityRef, FirstEntryOutcome, Harness, TestResult,
    durable_state, run_expedition,
};
use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use oteryn_client_ui::npc_dialogue::DialoguePanel;
use oteryn_dev_client::client_runtime::npc_shop::talk;
use oteryn_gameplay_npc::npc_command::RATE_WINDOW_MICROS;
use oteryn_protocol_oteryn::npc_service::{
    CAPABILITY_NPC_SERVICE_V1, NpcConversation, NpcIntentDisposition,
};
use oteryn_protocol_oteryn::world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES;
use oteryn_session::{Session, SessionEvent};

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
    let fence = current_fence(owner, admitted.game_session_id).await?;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.item_fence = Some(fence.item_fence());
    let supported = &[CAPABILITY_NPC_SERVICE_V1, CAPABILITY_WORLD_SPATIAL_ENTITIES];
    // The fixture installs NPC service in a qualified room without a bundle map.
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, supported)
            .ok_or("NPC service offer")?;
    assert_eq!(
        admitted.continuity.selected_capabilities.as_slice(),
        supported
    );
    let before = durable_state(h).await?;
    let clock = NativeOwnerClock::new(owner);
    let start = owner.owner_now().get();
    clock.set(start);
    super::super::client_e2e_runtime::play_selected(owner, admitted, async |mut peer| {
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
            panel.apply(conversation_reply(&mut peer).await?);
            if input == "return" {
                assert!(
                    panel
                        .text()
                        .contains("Have Arden enter your name in the register before travelling.")
                );
                assert_eq!(durable_state(h).await?, before);
            }
            if input == "bye" {
                assert!(!panel.open);
                // Start Arden's conversation in a fresh talk-rate window.
                clock.set(start + RATE_WINDOW_MICROS);
            }
        }
        assert!(panel.open);
        assert_eq!(panel.target, Some(arden));
        assert_eq!(
            panel.lines,
            [concat!(
                "I have entered your name in the register. Say {radiant expedition}, then {yes} to sail. ",
                "There's no shelter, so stay together. Mira Sedge stands one tile south of where you land. ",
                "To get back, greet her and say 'return', then 'mainland quay', then 'yes'."
            )]
        );
        // Mira's commands must not appear as clickable shortcuts for Arden.
        assert_eq!(panel.keywords(), ["radiant expedition", "yes"]);
        let registered = durable_state(h).await?;
        assert_eq!(registered, (before.0 + 1, Some(1), 1, before.3));

        // A player who lost the first reply can recover the directions without signing up twice.
        clock.set(start + 2 * RATE_WINDOW_MICROS);
        let intent = panel.request(arden, "briefing").ok_or("repeat briefing")?;
        let result = talk(&mut peer, &intent).await?;
        assert_eq!(result, NpcIntentDisposition::Rejected);
        panel.result(result);
        panel.apply(conversation_reply(&mut peer).await?);
        assert!(panel.text().contains("Mira Sedge one tile south of the landing"));
        assert!(panel.text().contains("Say 'return', then 'mainland quay', then 'yes'"));
        assert_eq!(panel.keywords(), ["radiant expedition"]);
        assert_eq!(durable_state(h).await?, registered);
        Ok(())
    })
    .await?;
    Ok(())
}

async fn conversation_reply(
    peer: &mut Session<tokio::io::DuplexStream>,
) -> TestResult<NpcConversation> {
    tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            let events = peer.wait_for_events(Duration::from_secs(15)).await?;
            if let Some(reply) = events.into_iter().find_map(|event| match event {
                SessionEvent::NpcConversation(delta) => Some(delta.value),
                _ => None,
            }) {
                return Ok(reply);
            }
        }
    })
    .await
    .map_err(|_| "expedition conversation reply deadline")?
}
