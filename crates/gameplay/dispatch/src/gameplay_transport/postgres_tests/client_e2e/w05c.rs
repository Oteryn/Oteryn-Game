use std::time::Duration;

use super::{
    Dependencies, EntityRef, Harness, NpcIntentDisposition, TestResult, rotate, run_rotation,
};
use crate::gameplay_transport::{
    ComposedFreshAdmission,
    capabilities::{BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities},
    connection::FirstEntryOutcome,
};
use oteryn_client_ui::npc_dialogue::DialoguePanel;
use oteryn_dev_client::client_runtime::npc_shop::talk;
use oteryn_protocol_oteryn::{
    npc_service::CAPABILITY_NPC_SERVICE_V1,
    world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES,
};
use oteryn_session::{Session, SessionEvent};
use tokio::io::DuplexStream;

#[test]
fn client_e2e_w05c_day_npc_replaces_night_and_refuses_old_dialogue() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run_rotation(true)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    deps: &Dependencies,
    night: EntityRef,
) -> TestResult {
    let mut admitted = deps.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.item_fence = Some(
        owner
            .current_quest_fence(admitted.game_session_id)
            .await
            .map_err(|()| "rotation fence")?
            .ok_or("active controller")?
            .item_fence(),
    );
    // This pre-admitted fixture installs NPC service directly. The fixture World's normal
    // fresh-admission offer omits it, so use the bundle's wire offer for the installed service.
    let wanted = [CAPABILITY_NPC_SERVICE_V1, CAPABILITY_WORLD_SPATIAL_ENTITIES];
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, &wanted)
            .ok_or("NPC service offer")?;
    assert_eq!(admitted.continuity.selected_capabilities.as_slice(), wanted);
    super::super::source_boss_handoff_fixtures::with_client_peer(owner, admitted, async |mut peer| {
        let mut panel = DialoguePanel {
            selected: peer.is_selected(CAPABILITY_NPC_SERVICE_V1),
            ..Default::default()
        };

        converse(&mut peer, &mut panel, night, "hi", NpcIntentDisposition::Ok).await?;
        assert_eq!(panel.target, Some(night));
        assert!(panel.open);
        assert!(peer.world_entities().is_some_and(|entities| entities.get(&night).is_some()));

        let (day, _) = rotate(deps).await?;
        assert_ne!(day, night);
        converse(&mut peer, &mut panel, night, "trade", NpcIntentDisposition::Stale).await?;
        assert!(!panel.open);
        assert_eq!(panel.target, None);
        assert!(panel.text().contains("The NPC interaction changed. Try again"));

        tokio::time::timeout(Duration::from_secs(20), async {
            while !peer.world_entities().is_some_and(|entities| {
                entities.get(&day).is_some() && entities.get(&night).is_none()
            }) {
                peer.service_liveness_discarding_events(Duration::from_millis(20)).await?;
            }
            Ok::<(), oteryn_session::SessionError>(())
        }).await??;
        converse(&mut peer, &mut panel, day, "hi", NpcIntentDisposition::Ok).await?;
        assert_eq!(panel.target, Some(day));
        assert!(panel.open);
        assert!(peer.world_entities().is_some_and(|entities| {
            entities.get(&day).is_some() && entities.get(&night).is_none()
        }));

        let row: (i16, i64) = sqlx::query_as(
            "SELECT session_state,(SELECT count(*) FROM game_npc_trades) FROM game_durability_reconnect_sessions WHERE game_session_id=encode($1,'hex')::uuid",
        ).bind(admitted.game_session_id.as_bytes().as_slice()).fetch_one(&h.pool).await?;
        assert_eq!(row, (2, 0));
        Ok(())
    }).await?;
    Ok(())
}

async fn converse(
    peer: &mut Session<DuplexStream>,
    panel: &mut DialoguePanel,
    actor: EntityRef,
    text: &str,
    expected: NpcIntentDisposition,
) -> TestResult {
    let intent = panel
        .request(actor, text)
        .ok_or("NPC conversation control")?;
    let answer = talk(peer, &intent).await?;
    assert_eq!(answer, expected, "{text}");
    panel.result(answer);
    let conversation = tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            if let Some(conversation) = peer.take_events().into_iter().find_map(|event| match event
            {
                SessionEvent::NpcConversation(delta) => Some(delta.value),
                _ => None,
            }) {
                return Ok::<_, oteryn_session::SessionError>(conversation);
            }
            peer.service_liveness(Duration::from_millis(20)).await?;
        }
    })
    .await??;
    panel.apply(conversation);
    Ok(())
}
