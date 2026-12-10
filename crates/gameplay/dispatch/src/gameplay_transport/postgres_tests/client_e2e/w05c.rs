use std::time::Duration;

use super::{
    Dependencies, EntityRef, Harness, NpcIntentDisposition, TestResult, rotate, run_rotation,
};
use crate::gameplay_transport::{
    ComposedFreshAdmission,
    capabilities::SelectedCapabilities,
    connection::{FirstEntryOutcome, FreshAdmissionAuthority},
};
use oteryn_client_ui::npc_dialogue::DialoguePanel;
use oteryn_dev_client::client_runtime::npc_shop::talk;
use oteryn_session::SessionEvent;

#[test]
fn client_e2e_w05c_day_npc_replaces_night_and_refuses_old_dialogue() -> TestResult {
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
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[3, 6])
            .ok_or("NPC service offer")?;
    super::super::source_boss_handoff_fixtures::with_client_peer(owner, admitted, async |mut peer| {
        let mut panel = DialoguePanel { selected: peer.is_selected(3), ..Default::default() };
        let mut actor = night;
        let mut replacement = None;
        for (text, expected) in [("hi", NpcIntentDisposition::Ok), ("trade", NpcIntentDisposition::Stale), ("hi", NpcIntentDisposition::Ok)] {
            let intent = panel.request(actor, text).ok_or("NPC conversation control")?;
            let answer = talk(&mut peer, &intent).await?;
            assert_eq!(answer, expected);
            panel.result(answer);
            peer.service_liveness(Duration::from_millis(200)).await?;
            for event in peer.take_events() {
                if let SessionEvent::NpcConversation(delta) = event {
                    panel.apply(delta.value);
                }
            }
            if expected == NpcIntentDisposition::Ok {
                assert_eq!(panel.target, Some(actor));
                assert!(panel.open);
                assert!(peer.world_entities().is_some_and(|entities| entities.get(&actor).is_some()));
                if replacement.is_none() {
                    replacement = Some(rotate(deps).await?.0);
                } else {
                    assert!(peer.world_entities().is_some_and(|entities| entities.get(&night).is_none()));
                }
            } else {
                assert!(!panel.open);
                assert_eq!(panel.target, None);
                assert!(panel.text().contains("The NPC interaction changed. Try again"));
                actor = replacement.ok_or("replacement NPC")?;
            }
        }
        let row: (i16, i64) = sqlx::query_as(
            "SELECT session_state,(SELECT count(*) FROM game_npc_trades) FROM game_durability_reconnect_sessions WHERE game_session_id=encode($1,'hex')::uuid",
        ).bind(admitted.game_session_id.as_bytes().as_slice()).fetch_one(&h.pool).await?;
        assert_eq!(row, (2, 0));
        Ok(())
    }).await?;
    Ok(())
}
