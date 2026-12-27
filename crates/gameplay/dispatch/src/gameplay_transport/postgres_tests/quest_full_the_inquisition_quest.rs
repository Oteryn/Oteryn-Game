//! The first travel gap is Uzon's excluded Eclipse route. Keep the same
//! character from recruitment through the handoff that sends us to Uzon.
use super::classic_quests_fixtures::{install_with_offsets, progress, talk};
use super::fixture::Harness;
use super::m39_bone_journey_fixtures::carried;
use super::qengine_rewards_fixtures::{talk_outcome, wire_reward};
use super::quest_world_callbacks_fixtures::scenario::quest_npc_scenario;
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use oteryn_gameplay_quests::quest::{reward_callbacks, world_callbacks::Position};
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;

const NAME: &str = "inquisition_recruitment_through_eclipse_flask";

#[test]
fn inquisition_recruitment_through_eclipse_flask() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = std::time::Instant::now();
    let result =
        super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(NAME, 256 << 20, || {
            // The NPC scenario starts the player one cell west of the trigger.
            // Keep Henricus at his published position and stage the guards and Uzon nearby.
            let placements: serde_json::Value = serde_json::from_str(include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../../content/world/npc-placements/placements-00500-00999.json"
            )))?;
            let npc = &contact("inquisition-eclipse-start")?.npc;
            let row = placements["records"]
                .as_array()
                .ok_or("NPC placements")?
                .iter()
                .map(|row| &row["declaration"])
                .find(|row| row["npc"] == npc.as_str())
                .ok_or("Henricus placement")?;
            let mut at: Position = serde_json::from_value(row["cell"].clone())?;
            at.floor = -at.floor;
            at.x += 2;
            at.y += 1;
            quest_npc_scenario(at, None, false, 8, |owner, a, h| {
                Box::pin(play(owner, a, h))
            })
        });
    eprintln!(
        "POSTGRES_CASE_COMPLETED {NAME} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

fn contact(key: &str) -> TestResult<&'static reward_callbacks::RewardCallback> {
    let key = format!("oteryn:quest-reward/{key}");
    reward_callbacks::embedded_callbacks()?
        .iter()
        .find(|row| row.key == key)
        .ok_or_else(|| format!("missing contact {key}").into())
}

async fn play(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    let eclipse = contact("inquisition-eclipse-start")?;
    assert_eq!(eclipse.quest, "oteryn:quest.the_inquisition_quest");
    let guards = ["walter", "kulag", "grof", "miles", "tim"];
    let mut keys = [eclipse.npc.as_str(); 7];
    keys[6] = "oteryn:npc.uzon";
    for (slot, guard) in keys[1..].iter_mut().zip(guards) {
        *slot = &contact(&format!("qnpcfx-inquisition-{guard}_guard"))?.npc;
    }
    super::qd_world_fixtures::select_talk_capabilities(
        owner,
        a,
        &[
            3,
            6,
            25,
            oteryn_protocol_oteryn::presentation::CAPABILITY_PRESENTATION_V1,
        ],
    )?;
    let npcs = install_with_offsets(
        owner,
        a,
        keys,
        Some([(-1, -1), (0, -1), (1, -1), (-1, 1), (0, 1), (1, 1), (-1, 0)]),
    )
    .await?;
    let henricus = npcs[0];
    let authority = owner.character;
    let track = |suffix: &str| format!("{}{suffix}", super::questpc2_henricus_fixtures::PREFIX);
    let line = track("questline");
    let first = track("mission01");
    let second = track("mission02");
    assert_eq!(progress(owner, a, authority, &line).await?, 0);
    talk(owner, a, henricus, 31000, "hi").await?;
    talk(owner, a, henricus, 31001, "join").await?;
    talk(owner, a, henricus, 31002, "yes").await?;
    assert_eq!(progress(owner, a, authority, &line).await?, 1);
    let instructions = talk(owner, a, henricus, 31003, "mission").await?;
    assert!(instructions.iter().any(|s| s.contains("field guide")));
    assert_eq!(progress(owner, a, authority, &line).await?, 2);
    assert_eq!(progress(owner, a, authority, &first).await?, 1);
    talk(owner, a, henricus, 31004, "report").await?;
    let refusal = talk(owner, a, henricus, 31005, "yes").await?;
    assert!(
        refusal
            .iter()
            .any(|s| s == "You haven't done your mission yet.")
    );
    assert_eq!(progress(owner, a, authority, &line).await?, 2);
    assert_eq!(progress(owner, a, authority, &first).await?, 1);
    talk(owner, a, henricus, 31006, "bye").await?;

    for (i, (guard, npc)) in guards.into_iter().zip(&npcs[1..6]).enumerate() {
        let flag = format!("{guard}_guard");
        let callback = contact(&format!("qnpcfx-inquisition-{flag}"))?;
        let (result, _, _) = wire_reward(owner, a, *npc, callback, false).await?;
        assert_eq!(result, NpcIntentDisposition::Ok, "{guard}");
        assert_eq!(progress(owner, a, authority, &track(&flag)).await?, 1);
        assert_eq!(
            progress(owner, a, authority, &first).await?,
            i64::try_from(i)? + 2
        );
    }
    talk(owner, a, henricus, 31007, "hi").await?;
    talk(owner, a, henricus, 31008, "report").await?;
    talk(owner, a, henricus, 31009, "yes").await?;
    assert_eq!(progress(owner, a, authority, &first).await?, 7);
    assert_eq!(progress(owner, a, authority, &line).await?, 3);
    assert_eq!(carried(h, 133).await?, 0);
    let instructions = talk(owner, a, henricus, 31010, "mission").await?;
    assert!(
        instructions.iter().any(|s| s.contains("Uzon")),
        "{instructions:?}"
    );
    assert_eq!(progress(owner, a, authority, &line).await?, 4);
    assert_eq!(progress(owner, a, authority, &second).await?, 1);
    assert_eq!(carried(h, 133).await?, 1);
    let receipts = || {
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_character_quest_receipts")
            .fetch_one(&h.pool)
    };
    let before = receipts().await?;
    let replay = talk_outcome(owner, a, henricus, 31011, "mission").await?;
    assert!(!replay.inventory_changed);
    assert_eq!(receipts().await?, before, "cannot claim another flask");
    assert_eq!(carried(h, 133).await?, 1);
    assert_eq!(progress(owner, a, authority, &line).await?, 4);
    assert_eq!(progress(owner, a, authority, &second).await?, 1);
    talk(owner, a, henricus, 31012, "bye").await?;
    talk(owner, a, npcs[6], 31013, "hi").await?;
    let flight = talk_outcome(owner, a, npcs[6], 31014, "eclipse").await?;
    assert!(!flight.inventory_changed);
    assert_eq!(carried(h, 133).await?, 1);
    eprintln!(
        "Uzon eclipse: {:?} {:?}",
        flight.disposition,
        flight.conversation.map(|c| c.lines)
    );
    assert_eq!(progress(owner, a, authority, &line).await?, 4);
    eprintln!("Verified five interviews, Eclipse flask and refused replay");
    Ok(())
}
