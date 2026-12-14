//! The fenced Task Board writer keeps offer provenance in the JSON board.
use crate::bestiary_postgres_harness as f;
use oteryn_gameplay_durability::durability::{
    character_build::{
        BuildCause, BuildChangeRequest, BuildOccurrence, DurableBuildState, convert_vocation,
    },
    quest_state::QuestCause,
    task_board::{TaskBoardCatalogue, TaskBoardCommand},
};
use oteryn_gameplay_entities::{CommandId, CommandRef};
use oteryn_gameplay_quests::quest::task_board::full::{
    TaskBoardAction, TaskBoardCreature, TaskBoardData,
};
use oteryn_gameplay_spell::spell::mana_training::CompiledTrainingFormula;
use std::sync::Arc;

#[test]
fn task_board_offer_provenance_survives_durable_selection() -> f::TestResult {
    let Some(admin) = f::configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            f::runtime()
                .map_err(f::debug)?
                .block_on(async {
                    let h = f::Harness::create(admin, "task_board_offer_provenance", true).await?;
                    let outcome = exercise(&h).await;
                    h.cleanup().await?;
                    outcome
                })
                .map_err(f::debug)
        })?
        .join()
        .map_err(|_| "Task Board provenance PostgreSQL thread")?
        .map_err(Into::into)
}

async fn exercise(h: &f::Harness) -> f::TestResult {
    sqlx::query("INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month) VALUES(encode($1,'hex')::uuid,0,$2,'map-1',$2,$2,$2,'TIBIA_SERVER_SAVE_BERLIN_06',1,TIMESTAMPTZ '2026-11-08 12:00:00+00','2026-11')")
        .bind(f::id(f::WORLD).as_slice()).bind([1_u8;32].as_slice()).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_world_reset_active(world_id,reset_epoch) VALUES(encode($1,'hex')::uuid,0)")
        .bind(f::id(f::WORLD).as_slice()).execute(&h.pool).await?;
    let catalogue = Arc::new(TaskBoardCatalogue {
        creatures: ["rat", "cave_rat", "troll"]
            .map(|race| TaskBoardCreature {
                race: format!("oteryn:creature.{race}"),
                bestiary_stars: 1,
                experience: 100,
                preyable: true,
                prey_exclusive: false,
            })
            .into(),
        content_generation: Some([1; 32]),
        gameplay_content_revision: "content-1".into(),
        progression: None,
        content_revision: String::new(),
        items: Default::default(),
        cosmetics: None,
    });
    let seal = h.recovery.seal_current().map_err(f::debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(f::debug)?;
    // The Daily Bounty is refused without a vocation (Crystal game.cpp:9995-9998).
    // Choose it through the real build writer so its receipt matches the build state.
    let formula = CompiledTrainingFormula::from_profile(
        include_bytes!("../../../../../tools/content-schema/native-gameplay/build-training.json"),
        "content-1",
    )
    .map_err(f::debug)?;
    let build = DurableBuildState::default();
    h.root
        .commit_character_build(
            &authority,
            &h.node,
            f::fence(1)?,
            BuildChangeRequest {
                occurrence: BuildOccurrence::from_bytes(f::id(30)).map_err(f::debug)?,
                cause: BuildCause::VocationChoice,
                after: convert_vocation(&formula, &build, "knight").map_err(f::debug)?,
                before: build,
                pruned_stance: None,
            },
            &formula,
        )
        .await
        .map_err(f::debug)?;
    let mut revision: u64 = h.root_revision().await?.parse()?;
    let mut expected = None;
    for (ordinal, action) in [
        TaskBoardAction::ClaimDailyBountyToken,
        TaskBoardAction::RerollBounty,
        TaskBoardAction::SetElite { enabled: true },
        TaskBoardAction::SetElite { enabled: false },
        TaskBoardAction::SelectBounty { slot: 0 },
        TaskBoardAction::Query,
    ]
    .into_iter()
    .enumerate()
    {
        let fence = f::fence(revision)?;
        let id = CommandId::new(1 + ordinal as u64).map_err(f::debug)?;
        let outcome = h
            .root
            .commit_task_board(
                &authority,
                &h.node,
                fence,
                TaskBoardCommand {
                    cause: QuestCause::Command(CommandRef::new(fence.game_session_id, id)),
                    action,
                    payload_binding: vec![ordinal as u8],
                    fee_change: None,
                },
                Arc::clone(&catalogue),
                None,
            )
            .await
            .map_err(f::debug)?;
        assert!(outcome.refusal.is_none(), "{:?}", outcome.refusal);
        if let Some(transition) = &outcome.transition {
            revision = transition.committed_character_revision.get();
        }
        let saved: serde_json::Value = sqlx::query_scalar(
            "SELECT body FROM game_character_task_boards WHERE character_id=encode($1,'hex')::uuid",
        )
        .bind(fence.character_id.as_bytes().as_slice())
        .fetch_one(&h.pool)
        .await?;
        let saved: TaskBoardData = serde_json::from_value(saved)?;
        assert_eq!(saved, outcome.view.data);
        if ordinal == 0 {
            continue;
        }
        let offer = saved
            .bounty
            .active
            .as_ref()
            .or_else(|| saved.bounty.offers.first())
            .ok_or("missing persisted offer")?;
        let provenance = offer
            .rarity_bonus_raised_grade
            .ok_or("missing persisted provenance")?;
        assert_eq!(offer.content_generation, catalogue.content_generation);
        let initial = expected.get_or_insert((offer.race.clone(), offer.grade, provenance));
        assert_eq!(
            (&offer.race, offer.grade, provenance),
            (&initial.0, initial.1, initial.2)
        );
    }
    Ok(())
}
