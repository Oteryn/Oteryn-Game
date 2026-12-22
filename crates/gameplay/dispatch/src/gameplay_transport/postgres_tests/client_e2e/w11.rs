use super::{CAPABILITY_BOSS_ENCOUNTER_V1, Harness, TestResult, taints};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_client_ui::boss_encounter::{
    BossEncounterPanel, Intent, apply_result, panel_text, request,
};
use oteryn_dev_client::client_runtime::raw_feature;
use oteryn_protocol_oteryn::boss_encounter::{
    BossActivityRefusal, BossActivityReply, decode_boss_activity_reply,
};

#[test]
fn client_e2e_w11_private_taints_and_unavailable_room_refusal() -> TestResult {
    taints(true)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    let character = admitted.item_fence.ok_or("taint reader")?.character_id;
    super::super::source_boss_handoff_fixtures::with_client_peer(owner, admitted, async |mut peer| {
        let mut panel = BossEncounterPanel { selected: peer.is_selected(CAPABILITY_BOSS_ENCOUNTER_V1), ..Default::default() };
        let command = request(&mut panel, Intent::Refresh).ok_or("taint refresh")?;
        let result = raw_feature::send(&mut peer, &command).await?;
        assert_eq!(result.status, raw_feature::CommandStatus::Accepted);
        assert!(apply_result(&mut panel, &result));
        let rendered = panel_text(&panel);
        assert!(rendered.contains("Soul War taints: 5"));
        assert!(rendered.contains("Rotten Blood taints: 3"));
        let before = panel.snapshot.clone();

        panel.fields[0] = String::from("oteryn:creature.megalomania");
        let command = request(&mut panel, Intent::Enter).ok_or("Soul War room entry")?;
        let refused = raw_feature::send(&mut peer, &command).await?;
        assert_eq!(refused.status, raw_feature::CommandStatus::Rejected);
        apply_result(&mut panel, &refused);
        assert_eq!(
            decode_boss_activity_reply(&refused.payload),
            Ok(BossActivityReply::Refused(BossActivityRefusal::ContentUnavailable))
        );
        assert_eq!(panel.feedback, Some("Arena content unavailable"));
        assert_eq!(panel.snapshot, before);
        let row: (i16, i16, bool) = sqlx::query_as("SELECT regular_taints,child_flags,final_taint FROM game_character_rotten_blood WHERE character_id=encode($1,'hex')::uuid")
            .bind(character.as_bytes().as_slice()).fetch_one(&h.pool).await?;
        assert_eq!(row, (3, 15, true));
        let activities: i64 = sqlx::query_scalar("SELECT count(*) FROM game_boss_room_activities").fetch_one(&h.pool).await?;
        assert_eq!(activities, 0);
        Ok(())
    }).await?;
    Ok(())
}
