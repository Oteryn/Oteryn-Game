use super::{
    AdmittedSession, CAPABILITY_BOSS_ENCOUNTER_V1, ComposedFreshAdmission, Harness, HistoryProbe,
    TestResult, scenario,
};
use oteryn_client_ui::boss_encounter::{
    BossEncounterPanel, Intent, apply_result, cooldown_text, request,
};
use oteryn_dev_client::client_runtime::raw_feature;
use oteryn_protocol_oteryn::boss_encounter::{
    BossActivityRefusal, BossActivityReply, decode_boss_activity_reply,
};

#[test]
fn client_e2e_w02_cooldown_list_and_unavailable_lever_refusal() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| {
            scenario(HistoryProbe::FreshOriginUnlinked, true).map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "boss cooldown client E2E panicked")??;
    Ok(())
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    let key = "oteryn:boss.cooldown_fixture";
    let fence = admitted.item_fence.ok_or("cooldown reader")?;
    let deadline: i64 = sqlx::query_scalar(
        "INSERT INTO game_character_boss_cooldowns(character_id,boss_key,available_at,admission,reset_epoch)
         VALUES(encode($1,'hex')::uuid,$2,9223372036854775807,encode($3,'hex')::uuid,0) RETURNING available_at",
    ).bind(fence.character_id.as_bytes().as_slice()).bind(key).bind(admitted.game_session_id.as_bytes().as_slice()).fetch_one(&h.pool).await?;
    super::super::source_boss_handoff_fixtures::with_client_peer(owner, admitted, async |mut peer| {
        let mut panel = BossEncounterPanel { selected: peer.is_selected(CAPABILITY_BOSS_ENCOUNTER_V1), ..Default::default() };
        let command = request(&mut panel, Intent::Refresh).ok_or("cooldown refresh")?;
        let result = raw_feature::send(&mut peer, &command).await?;
        assert_eq!(result.status, raw_feature::CommandStatus::Accepted);
        assert!(apply_result(&mut panel, &result));
        let visible = panel.snapshot.as_ref().ok_or("visible cooldowns")?;
        assert_eq!(visible.cooldowns, [(key.to_owned(), u64::try_from(deadline)?)]);
        assert!(!cooldown_text(&panel, 0).contains("private"));

        panel.fields[0] = key.into();
        let command = request(&mut panel, Intent::Enter).ok_or("boss entry request")?;
        let result = raw_feature::send(&mut peer, &command).await?;
        assert_eq!(result.status, raw_feature::CommandStatus::Rejected);
        apply_result(&mut panel, &result);
        assert_eq!(
            decode_boss_activity_reply(&result.payload),
            Ok(BossActivityReply::Refused(BossActivityRefusal::ContentUnavailable))
        );
        assert_eq!(panel.feedback, Some("Arena content unavailable"));
        let row: (i64, i64) = sqlx::query_as(
            "SELECT available_at,(SELECT count(*) FROM game_boss_room_activities) FROM game_character_boss_cooldowns WHERE character_id=encode($1,'hex')::uuid AND boss_key=$2",
        ).bind(fence.character_id.as_bytes().as_slice()).bind(key).fetch_one(&h.pool).await?;
        assert_eq!(row, (deadline, 0));
        Ok(())
    }).await?;
    Ok(())
}
