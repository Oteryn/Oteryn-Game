//! Slice behind the missing Vengoth gate. Stage Premium and the unplaced
//! Guardian on the ordinary NPC fixture map, with two externally bought pieces.
use super::classic_quests_fixtures::{install, talk, talk_expecting};
use super::fixture::Harness;
use super::m39_bone_journey_fixtures::carried;
use super::qengine_voucher_stories_fixtures::mint;
use super::quest_world_callbacks_fixtures::scenario::quest_npc_scenario;
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use oteryn_gameplay_quests::quest::{npc_rules::NpcRuleCatalog, world_callbacks::Position};
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;
use std::time::Instant;

#[test]
fn devovorga_guardian_offer_slice() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "devovorga-guardian",
        256 << 20,
        || {
            // Same staging cell as conditional_quest_greetings, not a world placement.
            let at = Position {
                x: 33294,
                y: 31677,
                floor: -15,
            };
            quest_npc_scenario(at, None, true, 16, |owner, a, h| {
                Box::pin(play(owner, a, h, true))
            })?;
            quest_npc_scenario(at, None, false, 16, |owner, a, h| {
                Box::pin(play(owner, a, h, false))
            })
        },
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED devovorga_guardian_offer_slice duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

async fn play(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    h: &Harness,
    premium: bool,
) -> TestResult {
    owner.quest_catalogue = Some(super::quest_container_chests_fixtures::embedded_catalogue()?);
    owner.refresh_quest_session(a.game_session_id, false).await;
    super::qd_world_fixtures::select_talk_capabilities(owner, a, &[3, 4, 6, 11, 15, 18, 25])?;
    let guardian = "oteryn:npc.dread_guardian";
    let program = NpcRuleCatalog::runtime()?
        .programs()
        .iter()
        .find(|p| p.document.rules.iter().any(|r| r.npc == guardian))
        .ok_or("Dread Guardian dialogue")?;
    let [npc] = install(owner, a, [guardian]).await?;
    assert_eq!(
        owner
            .session_premium_gate(a.game_session_id)
            .await
            .premium_current(),
        premium
    );
    let mut ordinal = 1;
    mint(owner, a, 11666, 2, &mut ordinal).await?;
    let unchanged = async || -> TestResult {
        assert_eq!(carried(h, 11666).await?, 2);
        let counts: (i64, i64) = sqlx::query_as(
            "SELECT (SELECT count(*) FROM game_character_quest_receipts WHERE quest_key=$1 AND completes),
                    (SELECT count(*) FROM game_account_achievements WHERE achievement_key='oteryn:achievement/slayer_of_anmothra')"
        ).bind(&program.document.quest).fetch_one(&h.pool).await?;
        assert_eq!(counts, (0, 0));
        Ok(())
    };
    unchanged().await?;
    talk_expecting(
        owner,
        a,
        npc,
        1,
        "yes",
        NpcIntentDisposition::NoConversation,
    )
    .await?;
    assert_eq!(
        talk(owner, a, npc, 2, "hi").await?,
        ["Hello, mortal. What are you doing in this realm?"]
    );
    let offer = |word: &str| {
        program
            .document
            .rules
            .iter()
            .find(|r| r.npc == guardian && r.keywords.iter().any(|k| k == word))
            .map(|r| &r.reply)
            .ok_or("Guardian keyword")
    };
    assert_ne!(
        &talk(owner, a, npc, 3, "anmothra").await?,
        offer("anmothra")?
    );
    unchanged().await?;
    if !premium {
        assert_ne!(&talk(owner, a, npc, 4, "essence").await?, offer("essence")?);
        assert_ne!(&talk(owner, a, npc, 5, "yes").await?, offer("yes")?);
        return unchanged().await;
    }
    for (command, word) in [
        (4, "realm"),
        (5, "devovorga"),
        (6, "essence"),
        (7, "yes"),
        (8, "anmothra"),
    ] {
        assert_eq!(
            &talk(owner, a, npc, command, word).await?,
            offer(word)?,
            "{word}"
        );
        unchanged().await?;
    }
    // No paid gate yet. Confirmation and a repeated confirmation must be harmless.
    for command in [9, 10] {
        assert_ne!(&talk(owner, a, npc, command, "yes").await?, offer("yes")?);
        unchanged().await?;
    }
    Ok(())
}
