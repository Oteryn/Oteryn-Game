//! Slice. The live journal follows wall time. Historical death receipts exercise
//! the separate World owner without manufacturing a winning current season.
use super::fixture::{Harness, debug, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::content::{NpcDataCatalogue, npc_catalogue_preproduction_limits};
use crate::durability::world_event::changes::seasonal::BossDeath;
use crate::foundation::{MovementFacing, NpcPlacement, NpcPlacementTable, NpcPlacements};
use crate::gameplay_transport::connection::{FreshAdmissionAuthority, UseCommand};
use crate::gameplay_transport::npc_talk::NpcTalkBook;
use oteryn_gameplay_world_change::owner::seasonal::{Journal, seasons};
use oteryn_protocol_oteryn::npc_service::{NpcIntentDisposition, NpcTalkIntent};
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use std::collections::BTreeSet;

#[test]
fn rise_of_devovorga_season_slice() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = std::time::Instant::now();
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "devovorga",
        256 << 20,
        || run(scenario),
    )?;
    eprintln!(
        "POSTGRES_CASE_COMPLETED devovorga duration={:?}",
        start.elapsed()
    );
    Ok(())
}

async fn scenario(admin: String) -> TestResult {
    let season = seasons()
        .iter()
        .find(|s| s.key == "rise_of_devovorga")
        .ok_or("season")?;
    let [first, blooms, spawn, second_spawn, again, cocoon, last] = season.phases.as_slice() else {
        return Err("expected the seven seasonal phases".into());
    };
    assert_eq!(first.bosses, again.bosses);
    assert_eq!(spawn.bosses, second_spawn.bosses);
    assert!(cocoon.bosses.starts_with(&blooms.bosses));
    assert_eq!(
        season.participant_bosses.iter().collect::<BTreeSet<_>>(),
        first.bosses.iter().chain(&last.bosses).collect()
    );
    let bosses = season
        .phases
        .iter()
        .flat_map(|p| &p.bosses)
        .collect::<BTreeSet<_>>();
    assert_eq!(
        season
            .sites
            .iter()
            .map(|s| &s.boss)
            .collect::<BTreeSet<_>>(),
        bosses
    );
    assert_eq!(
        season
            .sites
            .iter()
            .map(|s| s.home)
            .collect::<BTreeSet<_>>()
            .len(),
        season.sites.len()
    );

    let harness = Harness::create_with_admission_seed(admin, "devovorga", true, false).await?;
    prepare_current_session(&harness).await?;
    let seal = harness.recovery.seal_current().map_err(debug)?;
    let authority = harness
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let deps = Dependencies::new()?;
    let mut owner = deps.owner(&harness, &authority);
    let session = deps.admitted.game_session_id;
    let catalogue = NpcDataCatalogue::load(
        std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content")),
        std::ffi::OsStr::new("world"),
        npc_catalogue_preproduction_limits(),
    )
    .map_err(debug)?;
    let book = NpcTalkBook::from_model(&catalogue.service_model_for_project().map_err(debug)?);
    owner
        .states
        .chat
        .admit(session, "Fixture Hero", owner.owner_now());
    owner.states.chat.set_npc_service(session);
    let npc = {
        let mut runtime = owner.runtime.lock().await;
        runtime
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        let spot = runtime
            .read_actor_position(deps.actor)
            .map_err(debug)?
            .position();
        runtime
            .place_npcs(
                &NpcPlacementTable {
                    npcs: vec![NpcPlacements {
                        key: season.claim_npc.clone(),
                        placements: vec![NpcPlacement {
                            x: u16::try_from(spot.x + 1)?,
                            y: u16::try_from(spot.y)?,
                            floor: -i8::try_from(spot.floor)?,
                            direction: MovementFacing::South,
                        }],
                    }],
                },
                |key| book.display_name(key).is_some(),
                true,
            )
            .map_err(debug)?;
        let visible = runtime.visible_entities();
        let placed = visible.npcs.first().ok_or("season NPC was not placed")?;
        EntityRef {
            identity: placed.actor.placement_identity(),
            generation: placed.generation,
        }
    };
    owner
        .states
        .chat
        .install_npc_talk(std::sync::Arc::new(book));

    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(|_| "quest fence")?
        .ok_or("session")?
        .item_fence();
    let mut talk = async |command_id, text: &str| {
        // Space the player messages across the production talk windows.
        owner.clock_origin -= std::time::Duration::from_secs(1);
        owner
            .npc_talk(
                deps.actor,
                UseCommand {
                    game_session_id: session,
                    command_id,
                    item_fence: Some(fence),
                },
                NpcTalkIntent {
                    npc_actor: npc,
                    text: text.into(),
                },
            )
            .await
    };
    let greeting = talk(1, "hi").await;
    assert_eq!(greeting.disposition, NpcIntentDisposition::Ok);
    assert!(greeting.conversation.and_then(|s| s.open).is_some());
    let transcript: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../content/npcs/regional-dialogue.json"
    ))?;
    let replies = transcript["contacts"][&season.claim_npc]["keywords"]
        .as_array()
        .ok_or("keywords")?;
    let mut command = 2;
    for row in replies {
        let reply = talk(command, row["key"].as_str().ok_or("keyword")?).await;
        assert_eq!(reply.disposition, NpcIntentDisposition::Ok);
        assert_eq!(
            serde_json::to_value(reply.conversation.ok_or("reply")?.lines)?,
            row["reply"]
        );
        command += 1;
    }
    let status = talk(command, "mission")
        .await
        .conversation
        .ok_or("journal")?
        .lines;
    assert!(
        [Journal::Closed, Journal::Active, Journal::Failed]
            .iter()
            .any(|j| status == [j.text()]),
        "{status:?}"
    );
    for command in [command + 1, command + 2] {
        let reply = talk(command, "reward").await;
        assert_eq!(reply.disposition, NpcIntentDisposition::Ok);
        assert_eq!(reply.conversation.ok_or("refusal")?.lines, status);
    }

    // Feed the same command as kill_reward settlement, in a past event year.
    let year = 2025_i32;
    let cohort_year = u64::try_from(year)?;
    let participant =
        crate::foundation::CharacterId::decode(fence.character_id.as_bytes()).map_err(debug)?;
    let (mut at, save): (i64,i64) = sqlx::query_as(
        "WITH t AS (SELECT make_timestamptz($1,$2,$3,10,1,0,'Europe/Berlin') AS opened)
         SELECT (extract(epoch FROM opened)*1000)::bigint,
         (extract(epoch FROM game_server_save_at(game_server_save_day(opened)+1))*1000)::bigint FROM t")
        .bind(year).bind(i32::from(season.month)).bind(i32::from(season.first_day))
        .fetch_one(&harness.pool).await?;
    let credit = async |phase, boss: &str, at_ms| {
        harness
            .root
            .credit_seasonal_boss(
                &authority,
                &harness.node,
                fence.runtime_scope,
                fence.scope_ownership_generation,
                BossDeath {
                    season,
                    cohort_year,
                    phase,
                    boss: boss.into(),
                    at_ms,
                    participants: vec![participant],
                },
            )
            .await
    };
    let finale = season.phases.len() - 1;
    let boss = last.bosses.first().ok_or("final boss")?;
    assert!(!credit(finale, boss, at).await?);
    for (index, phase) in season.phases.iter().enumerate() {
        for target in &phase.bosses {
            assert!(credit(index, target, at).await?, "phase {index} {target}");
            assert!(!credit(index, target, at).await?, "duplicate {target}");
        }
        let (completed, won, claimed): (i32, bool, bool) = sqlx::query_as(
            "SELECT (s.progress->>'phase')::integer, s.progress->>'won_at' IS NOT NULL, p.claimed
             FROM game_world_change_seasons s JOIN game_world_change_season_participants p
             USING(world_id,season_key,season_year) WHERE s.season_key=$1 AND s.season_year=$2
             AND p.character_id=encode($3,'hex')::uuid",
        )
        .bind(&season.key)
        .bind(year)
        .bind(fence.character_id.as_bytes().as_slice())
        .fetch_one(&harness.pool)
        .await?;
        assert_eq!(
            (usize::try_from(completed)?, won, claimed),
            (index + 1, index == finale, false)
        );
        if phase.delay_ms > 0 {
            let next = season
                .phases
                .get(index + 1)
                .and_then(|p| p.bosses.first())
                .ok_or("delayed phase")?;
            at = if phase.next_save { save } else { at } + phase.delay_ms;
            assert!(!credit(index + 1, next, at - 1).await?);
        }
    }
    drop(owner);
    drop(authority);
    drop(seal);
    harness.cleanup().await?;
    Ok(())
}
