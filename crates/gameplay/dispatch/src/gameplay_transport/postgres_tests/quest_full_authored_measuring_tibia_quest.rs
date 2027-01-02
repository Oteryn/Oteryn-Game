//! Real pinned surveys and Charos dialogue. Prepare Premium and move directly to rolled points.
use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::domain::cyclopedia::{BasicArea, MapAction, Point};
use crate::durability::character_cyclopedia::{CyclopediaPremiumGate, MapRequest};
use crate::durability::item_mint_audit::Type2Transaction;
use crate::durability::quest_state::{
    QuestTransitionOutcome, grizzly::GrizzlyPremiumGate, npc_program::NpcProgramRequest,
};
use crate::foundation::{CommandId, CommandRef};
use crate::gameplay_transport::item_ref_admission::NativeItemWeights;
use crate::map::overlay::TilePos;
use oteryn_gameplay_quests::quest::{
    loader,
    npc_rules::{NpcRuleCatalog, NpcRuleGuard, NpcRuleTrigger},
};
use oteryn_protocol_oteryn::cyclopedia::decode_retained_result;
use std::collections::BTreeSet;
use std::sync::Arc;

struct Premium;
impl GrizzlyPremiumGate for Premium {
    async fn task_permitted(
        &self,
        _tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        _account: [u8; 16],
    ) -> Result<bool, crate::durability::DurabilityError> {
        Ok(true)
    }
}
impl CyclopediaPremiumGate for Premium {
    async fn premium(
        &self,
        _: &mut Type2Transaction<'_>,
        _: [u8; 16],
    ) -> Result<bool, crate::durability::DurabilityError> {
        Ok(true)
    }
}

#[test]
fn surveys_to_final_charos_report() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = std::time::Instant::now();
    let name = "surveys_to_final_charos_report";
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(name, 256 << 20, || {
        run(async |admin| {
            let h = Harness::create_appearance(admin, "charos_world").await?;
            prepare_current_session(&h).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let deps = Dependencies::new()?;
            let owner = deps.owner(&h, &authority);
            let (controller, _) =
                super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                    deps.admitted.world_id,
                    "content-1",
                )?;
            let native = controller
                .active()
                .and_then(|g| g.native_gameplay())
                .ok_or("native content")?;
            let catalogue = Arc::new(
                loader::load_embedded_quest_state("content-1")
                    .map_err(debug)?
                    .catalogue()
                    .clone(),
            );
            let source = NpcRuleCatalog::runtime().map_err(debug)?;
            let journal: serde_json::Value = serde_json::from_str(include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../../content/quests/missions/measuring-tibia-journal.json"
            )))?;
            let quest = journal["quest"].as_str().ok_or("journal quest")?;
            let program = source.program(quest).ok_or("Charos programme")?;
            let area_ids = program
                .document
                .rules
                .iter()
                .flat_map(|rule| &rule.guards)
                .find_map(|guard| match guard {
                    NpcRuleGuard::CyclopediaAreas { areas, minimum } if *minimum == areas.len() => {
                        Some(areas)
                    }
                    _ => None,
                })
                .ok_or("final region list")?;
            let world = super::qc_pinned_world::world(native)?;
            let table = &world.base().subareas;
            let sampling = BasicArea::embedded().ok_or("survey rules")?;
            let bundle = world.base().digest();
            let legacy_area =
                oteryn_gameplay_dispatch_progression::gameplay_transport::cyclopedia::content::legacy_area(table, world.start())
                    .ok_or("entry area")?;
            let excluded = |pos| world.facts().doors().at(pos) || !world.enterable(pos);
            let membership = crate::gameplay_transport::cyclopedia::discoverable_subareas(
                table, &sampling, excluded,
            );
            let mains: BTreeSet<_> = membership.iter().map(|pair| pair.0).collect();
            assert!(area_ids.iter().all(|area| mains.contains(area)));
            super::cyclopedia_fixtures::support::seed(&h, bundle).await?;
            let items = NativeItemWeights(native)
                .with_wheel(None)
                .with_cyclopedia(Some(membership.clone()));
            let mut fence = owner
                .current_quest_fence(deps.admitted.game_session_id)
                .await
                .map_err(|()| "quest fence")?
                .ok_or("active session")?;
            let permit = owner.optional_spell_lane_permit().await.ok_or("NPC lane")?;
            let mut slot = owner.revision_sequencer.acquire(fence.character_id).await;
            let session = fence.game_session_id;
            let mut number = 0u64;
            let mut command = || -> TestResult<_> {
                number += 1;
                Ok(CommandRef::new(
                    session,
                    CommandId::new(number).map_err(debug)?,
                ))
            };
            let mut stage = 0;
            let mut completed = BTreeSet::new();
            let mut surveyed = 0;
            let mut notices = 0;
            let targets = [
                (0, "twenty"),
                (10, "ten"),
                (15, "fifteen"),
                (20, "twenty"),
                (20, "twenty"),
            ];
            for (turn, (threshold, word)) in targets.into_iter().enumerate() {
                for &area in &area_ids[surveyed..threshold] {
                    for &(_, subarea) in membership.iter().filter(|pair| pair.0 == area) {
                        // Prepare positions only. Start rolls the saved POIs on the pinned terrain.
                        let cells = || {
                            table
                                .runs
                                .iter()
                                .filter(|run| run.subarea == subarea)
                                .flat_map(|run| {
                                    (run.begin..run.end).map(move |x| TilePos {
                                        x,
                                        y: run.y,
                                        floor: run.floor,
                                    })
                                })
                                .filter(|pos| !excluded(*pos))
                                .map(|pos| Point {
                                    x: pos.x.into(),
                                    y: pos.y.into(),
                                    floor: pos.floor.into(),
                                })
                        };
                        let candidates: Vec<_> = cells().take(sampling.pool_limit).collect();
                        let entry = cells()
                            .find(|at| {
                                candidates.iter().filter(|p| !p.in_window(*at)).count()
                                    >= sampling.generated_count
                            })
                            .ok_or("survey entry")?;
                        let pool: Vec<_> = cells()
                            .filter(|p| !p.in_window(entry))
                            .take(sampling.pool_limit)
                            .collect();
                        let mut points = vec![entry];
                        for index in 0..=sampling.generated_count {
                            let cmd = command()?;
                            let occurrence = crate::gameplay_transport::npc_trade_command::derived(
                                b"charos-survey",
                                session,
                                cmd.command_id().get(),
                            );
                            let request = MapRequest {
                                command: cmd,
                                action: if index == 0 {
                                    MapAction::Start
                                } else {
                                    MapAction::Find
                                },
                                binding: bundle,
                                occurrence,
                                bundle,
                                epoch: 0,
                                area,
                                legacy_area,
                                main_areas: mains.clone(),
                                subarea: Some(subarea),
                                subareas: membership.clone(),
                                milestone_subareas: membership.clone().into(),
                                pool: pool.clone(),
                                at: points[index],
                                fee: None,
                                transaction: occurrence,
                                event: occurrence,
                                now: 1,
                            };
                            let commit = slot
                                .cyclopedia(
                                    &h.root,
                                    &authority,
                                    &h.node,
                                    fence,
                                    request.clone(),
                                    &Premium,
                                )
                                .await
                                .map_err(debug)?;
                            if let Some(text) = commit.area_notice {
                                assert!(commit.discovered_now);
                                assert_eq!(completed.len(), 9);
                                assert_eq!(
                                    text,
                                    "Awesome! You have already discovered 10 areas completely! Go and find Charos. He might have a little reward for such an ambitious discoverer like you."
                                );
                                notices += 1;
                                let replay = slot
                                    .cyclopedia(
                                        &h.root,
                                        &authority,
                                        &h.node,
                                        fence,
                                        request.clone(),
                                        &Premium,
                                    )
                                    .await
                                    .map_err(debug)?;
                                assert_eq!(replay.bytes, commit.bytes);
                                assert!(replay.area_notice.is_none());
                                let refused = slot
                                    .cyclopedia(
                                        &h.root,
                                        &authority,
                                        &h.node,
                                        fence,
                                        MapRequest {
                                            command: command()?,
                                            action: MapAction::Start,
                                            ..request
                                        },
                                        &Premium,
                                    )
                                    .await
                                    .map_err(debug)?;
                                assert_ne!(
                                    decode_retained_result(&refused.bytes).map_err(debug)?.code,
                                    0
                                );
                                assert!(refused.area_notice.is_none());
                            }
                            let result = decode_retained_result(&commit.bytes).map_err(debug)?;
                            assert_eq!(result.code, 0, "subarea {subarea}");
                            assert_eq!(usize::from(result.found), index);
                            assert_eq!(result.discovered, index == sampling.generated_count);
                            if index == 0 {
                                let rolled: serde_json::Value = sqlx::query_scalar(
                                    "SELECT progress->'subareas'->($1::text)->'exploration'->'points'
                                     FROM game_character_cyclopedia WHERE character_id=$2",
                                )
                                .bind(subarea.to_string()).bind(sqlx::types::Uuid::from_bytes(id(41))).fetch_one(&h.pool).await?;
                                points.extend(serde_json::from_value::<Vec<Point>>(rolled)?);
                                assert_eq!(points.len(), sampling.generated_count + 1);
                            }
                        }
                    }
                    completed.insert(area);
                    assert_eq!(notices, usize::from(completed.len() >= 10));
                    // Advisory reads use the caller’s revision directly, unlike sequenced writes.
                    fence.expected_character_revision = slot
                        .cursor(owner.root, owner.character)
                        .await
                        .map_err(debug)?;
                    assert_eq!(
                        owner
                            .root
                            .read_npc_cyclopedia_areas(
                                owner.character,
                                owner.holder,
                                fence,
                                &membership
                            )
                            .await
                            .map_err(debug)?,
                        completed
                    );
                    check_rewards(&h, completed.len(), mains.len(), stage).await?;
                }
                surveyed = threshold;
                let mut topic = 0;
                let report = format!("{word}-report");
                for (message, branch, next_topic) in [
                    ("discovering", "project", 0),
                    ("outfit", "offer", 1),
                    ("yes", "explain", 2),
                    ("yes", if turn == 0 { "enrol-dialogue" } else { "ask" }, 3),
                    (word, report.as_str(), 0),
                ] {
                    let rule = program
                        .document
                        .rules
                        .iter()
                        .find(|rule| rule.key.rsplit('/').next() == Some(branch))
                        .ok_or("Charos rule")?;
                    let request = NpcProgramRequest {
                        command: command()?,
                        npc: rule.npc.clone(),
                        trigger: NpcRuleTrigger::Say,
                        message: message.into(),
                        topic,
                        transition_key: rule.key.clone(),
                    };
                    let grant = slot
                        .commit_npc_program(
                            owner.root,
                            owner.character,
                            owner.holder,
                            &permit,
                            fence,
                            request,
                            catalogue.clone(),
                            &items,
                            &Premium,
                        )
                        .await
                        .map_err(debug)?;
                    topic = grant.next_topic;
                    assert_eq!(topic, next_topic, "{branch}");
                    assert!(!grant.reply.is_empty(), "{branch}");
                    if branch == "enrol-dialogue" || (message == word && (1..=3).contains(&turn)) {
                        assert!(
                            matches!(grant.transition, QuestTransitionOutcome::Committed(_)),
                            "{branch}: {:?}",
                            grant.transition
                        );
                        stage += 1;
                    } else {
                        assert!(grant.read_only, "{branch}");
                        if message == word {
                            assert!(matches!(
                                grant.transition,
                                QuestTransitionOutcome::Refused(_)
                            ));
                            assert!(grant.reply.join(" ").contains(if turn == 0 {
                                "not enough"
                            } else {
                                "already gained"
                            }));
                        }
                    }
                }
                assert_eq!(stage, i64::try_from((turn + 1).min(4))?);
                check_rewards(&h, surveyed, mains.len(), stage).await?;
                let saved: (i64, i64, bool) = sqlx::query_as(
                    "SELECT t.value,
                       (SELECT count(*) FROM game_quest_npc_program_receipts
                        WHERE character_id=s.character_id),
                       s.completed_character_revision IS NOT NULL
                     FROM game_character_quest_states s
                     JOIN game_character_quest_tracks t USING (character_id, quest_key)
                     WHERE s.quest_key=$1 AND t.track_key=$2",
                )
                .bind(quest)
                .bind(&program.document.tracks[0].key)
                .fetch_one(&h.pool)
                .await?;
                assert_eq!(saved, (stage, stage, stage == 4));
            }
            drop(slot);
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await
        })
    })?;
    eprintln!("POSTGRES_EXECUTED {name} duration={:?}", start.elapsed());
    Ok(())
}

async fn check_rewards(h: &Harness, done: usize, total: usize, stage: i64) -> TestResult {
    let base = "oteryn:outfit.discoverer/quest-grant/0";
    let one = "oteryn:outfit.discoverer/quest-grant/1";
    let two = "oteryn:outfit.discoverer/quest-grant/2";
    let widely = "oteryn:achievement/widely_travelled";
    let measuring = "oteryn:achievement/measuring_the_world";
    // W12 reconciles automatically, independently of the twenty named quest areas.
    if done == 0 {
        assert_rewards(h, &[], &[]).await
    } else if stage == 4 || done == total {
        assert_rewards(h, &[base, one, two], &[measuring, widely]).await
    } else if stage >= 3 || done * 2 >= total {
        assert_rewards(h, &[base, one], &[widely]).await
    } else {
        assert_rewards(h, &[base], &[widely]).await
    }
}
async fn assert_rewards(h: &Harness, outfits: &[&str], achievements: &[&str]) -> TestResult {
    let (unlocks, unlock_receipts, facts, grant_requests): (Vec<String>, Vec<String>, Vec<String>, Vec<String>) =
        sqlx::query_as("SELECT \
            ARRAY(SELECT unlock_key FROM game_account_appearance_unlocks WHERE account_id=$1 ORDER BY unlock_key), \
            ARRAY(SELECT unlock_key FROM game_account_appearance_unlock_receipts WHERE account_id=$1 ORDER BY unlock_key), \
            ARRAY(SELECT achievement_key FROM game_account_achievements WHERE account_id=$1 ORDER BY achievement_key), \
            ARRAY(SELECT achievement_key FROM game_account_achievement_grant_requests WHERE account_id=$1 ORDER BY achievement_key)")
            .bind(sqlx::types::Uuid::from_bytes(id(40)))
            .fetch_one(&h.pool).await?;
    assert_eq!(unlocks, outfits, "Discoverer entitlements");
    assert_eq!(
        unlock_receipts, outfits,
        "one receipt per Discoverer entitlement"
    );
    assert_eq!(facts, achievements, "account achievement facts");
    assert_eq!(grant_requests, achievements, "one request per achievement");
    Ok(())
}
