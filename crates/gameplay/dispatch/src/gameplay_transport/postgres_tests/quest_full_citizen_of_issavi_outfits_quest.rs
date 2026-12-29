//! Fresh-save slice. Wanted starts at Eshaya. The masked mirror ritual still needs server support.
use super::classic_quests_fixtures::{install_positions, talk, talk_expecting};
use super::fixture::Harness;
use super::qengine_voucher_stories_fixtures::{mint_at, quantity, use_native};
use super::quest_world_callbacks_fixtures::scenario::quest_npc_scenario;
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use oteryn_gameplay_quests::quest::{reward_callbacks, world_callbacks::Position};
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;
use oteryn_protocol_oteryn::world_object::UseDisposition;
use std::time::Instant;

fn eshaya() -> TestResult<Position> {
    let row =
        super::npc_placement_fixtures::published("oteryn:npc.eshaya")?.ok_or("Eshaya placement")?;
    let mut at: Position = serde_json::from_value(row["cell"].clone())?;
    at.floor = -at.floor;
    Ok(at)
}

#[test]
fn wanted_report_required() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let name = "citizen-of-issavi-wanted";
    let result =
        super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(name, 256 << 20, || {
            let rows = reward_callbacks::load()?;
            let base = rows
                .iter()
                .find(|row| row.key == "oteryn:quest-reward/l11-issavi-base")
                .ok_or("Issavi base")?;
            assert_eq!(base.minimum_level, Some(250));
            assert!(base.requires_premium);
            quest_npc_scenario(
                eshaya()?,
                base.minimum_level,
                true,
                16,
                |owner, admitted, h| Box::pin(exercise(owner, admitted, h)),
            )
        });
    eprintln!(
        "POSTGRES_CASE_COMPLETED {name} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    let rows = reward_callbacks::load()?;
    let stage = |suffix: &str| {
        let key = format!("oteryn:quest-reward/l11-issavi-{suffix}");
        rows.iter().find(|row| row.key == key).ok_or("Issavi stage")
    };
    let base = stage("base")?;
    super::qd_world_fixtures::select_talk_capabilities(
        owner,
        admitted,
        &[3, 4, 6, 11, 15, 18, 25],
    )?;
    assert!(
        owner
            .session_premium_gate(admitted.game_session_id)
            .await
            .premium_current()
    );
    let [wanted] = base.requires.as_slice() else {
        return Err("Wanted requirement".into());
    };
    assert_eq!((wanted.minimum, wanted.maximum), (1, 1));
    let at = eshaya()?;
    let [npc] = install_positions(owner, admitted, [&base.npc], [at]).await?;
    let greeting = talk(owner, admitted, npc, 601, "hi").await?;
    assert_eq!(greeting, ["Suon's and Bastesh's blessing, dear guest!"]);
    // A second request with a new command ID must not bypass the missing report.
    for id in [602, 603] {
        talk_expecting(
            owner,
            admitted,
            npc,
            id,
            "issavi attire",
            NpcIntentDisposition::Rejected,
        )
        .await?;
        assert_unearned(h, &base.quest, &wanted.track).await?;
    }

    // Prepare only the two tradable items. Neither may be consumed without the base.
    let mut ordinal = 800;
    for (suffix, bit) in [("first", 1), ("second", 2)] {
        let row = stage(suffix)?;
        assert_eq!(row.quest, base.quest);
        assert_eq!(row.requires, base.requires);
        let outfit = row.outfit.as_ref().ok_or("addon")?;
        assert_eq!(
            outfit.outfit,
            base.outfit.as_ref().ok_or("base outfit")?.outfit
        );
        assert_eq!(outfit.addons, bit);
        let [cost] = row.take.as_slice() else {
            return Err("single addon token".into());
        };
        assert_eq!(cost.count, 1);
        let item = cost
            .item
            .strip_prefix("oteryn:item.tibia.i")
            .ok_or("token")?
            .parse()?;
        mint_at(owner, admitted, item, cost.count, &mut ordinal, at).await?;
        use_native(owner, admitted, item, UseDisposition::Rejected).await?;
        assert_eq!(quantity(h, item).await?, i64::from(cost.count));
        assert_unearned(h, &base.quest, &wanted.track).await?;
    }
    // Each token USE closed its connection and released NPC focus.
    assert_eq!(talk(owner, admitted, npc, 604, "hi").await?, greeting);
    let offer = talk(owner, admitted, npc, 605, "wanted").await?;
    assert!(offer.iter().any(|line| line.contains("Sapphire Blade")));
    assert_unearned(h, &base.quest, &wanted.track).await?;
    let accepted = talk(owner, admitted, npc, 606, "yes").await?;
    assert!(accepted.iter().any(|line| line.contains("Kallimae")));
    talk_expecting(
        owner,
        admitted,
        npc,
        607,
        "wanted",
        NpcIntentDisposition::Rejected,
    )
    .await?;
    let phase: i64 = sqlx::query_scalar(
        "SELECT value FROM game_character_quest_tracks WHERE track_key='oteryn:quest-progress/kilmaresh/wanted/phase'"
    ).fetch_one(&h.pool).await?;
    assert_eq!(phase, 1);
    let receipts: Vec<String> =
        sqlx::query_scalar("SELECT transition_key FROM game_quest_reward_sources")
            .fetch_all(&h.pool)
            .await?;
    assert_eq!(receipts, ["oteryn:quest-reward/kilmaresh-wanted-accept"]);
    assert_no_outfit(h, &base.quest, &wanted.track).await?;
    eprintln!("Issavi: Wanted report absent, both addon tokens retained");
    Ok(())
}

async fn assert_unearned(h: &Harness, quest: &str, track: &str) -> TestResult {
    let receipts: i64 = sqlx::query_scalar("SELECT count(*) FROM game_quest_reward_sources")
        .fetch_one(&h.pool)
        .await?;
    assert_eq!(receipts, 0);
    assert_no_outfit(h, quest, track).await
}

async fn assert_no_outfit(h: &Harness, quest: &str, track: &str) -> TestResult {
    let granted: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM game_character_quest_tracks WHERE track_key=$1 AND value>0)
         OR EXISTS(SELECT 1 FROM game_character_quest_states WHERE quest_key=$2 AND completed_character_revision IS NOT NULL)
         OR EXISTS(SELECT 1 FROM game_account_appearance_unlock_receipts)
         OR EXISTS(SELECT 1 FROM game_account_achievements WHERE achievement_key='oteryn:achievement/citizen_of_issavi')"
    ).bind(track).bind(quest).fetch_one(&h.pool).await?;
    assert!(
        !granted,
        "no Wanted credit, outfit, achievement or completion"
    );
    Ok(())
}
