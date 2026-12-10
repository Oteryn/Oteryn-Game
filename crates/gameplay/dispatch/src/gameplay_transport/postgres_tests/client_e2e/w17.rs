use super::{
    A, AdmittedSession, ComposedFreshAdmission, D, Harness, NativeScenario, TestResult,
    scenario_route, wire,
};
use oteryn_client_ui::arena::{ArenaPanel, Intent, apply_result, panel_text, request};
use oteryn_dev_client::client_runtime::raw_feature;

#[test]
fn client_e2e_w17_arena_entry_fee_and_premature_advance_refusal() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| {
            scenario_route(true, Some(NativeScenario::Client), "client_e2e_w17")
                .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "arena client E2E panicked")??;
    Ok(())
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    super::super::source_boss_handoff_fixtures::with_client_peer(owner, admitted, async |mut peer| {
        let mut panel = ArenaPanel { selected: peer.is_selected(wire::CAPABILITY_ARENA_V1), ..Default::default() };
        let fee = || sqlx::query_scalar::<_, i64>("SELECT COALESCE(sum(fee_gold_units),0)::bigint FROM game_item_fee_burns WHERE cause_kind=17").fetch_one(&h.pool);
        for (action, disposition, label, gold) in [
            (A::Advance, D::WrongState, "Action unavailable in the current state", 0),
            (A::Enter, D::Applied, "Fighting: Greenhorn, pit 1", 1000),
        ] {
            let command = request(&mut panel, Intent::Action(action)).ok_or("arena control")?;
            let reply = raw_feature::send(&mut peer, &command).await?;
            assert_eq!(reply.status, raw_feature::CommandStatus::Accepted);
            assert!(apply_result(&mut panel, &reply));
            assert_eq!(panel.result.ok_or("arena state")?.disposition, disposition);
            assert!(panel_text(&panel).contains(label), "{}", panel_text(&panel));
            assert_eq!(fee().await?, gold);
        }
        let row: (i32, i32) = sqlx::query_as(
            "SELECT (body->>'rank')::int,(body->>'phase')::int FROM game_character_arena_matches",
        ).fetch_one(&h.pool).await?;
        assert_eq!(row, (1, 1));
        Ok(())
    }).await?;
    Ok(())
}
