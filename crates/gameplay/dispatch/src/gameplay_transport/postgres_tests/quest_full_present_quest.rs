//! Crystal 201189f8 chest.lua:1448-1455 and seymour.lua:100-107.
//! Follow Present Quest/Spoiler's helmet route with the actual nested Present.
use super::{
    TestResult,
    classic_quests_fixtures::{install_positions, talk},
    explorer_society_journey_fixtures::relocate,
    fixture::id,
    mintwallin_cyclops_quest_journey_fixtures::{Journey, Route, cell, run_journey},
    quest_catalogue_chests_fixtures::{CatalogueChest, cases_including},
};
use crate::gameplay_transport::{
    connection::{FreshAdmissionAuthority, UseCommand},
    item_move::{LoopMove, LoopMoveResult, LoopTarget},
    item_view::ItemKey,
};
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::world_object::UseDisposition;
use std::time::Instant;

#[test]
fn present_quest_full_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "present_quest",
        256 << 20,
        journey,
    );
    eprintln!(
        "Present Quest duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

fn journey() -> TestResult {
    const QUEST: &str = "oteryn:quest.present_quest";
    const CLAIM: &str = "oteryn:reward-claim.kv.present_box";
    let definitions: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/quests/definitions/quests-00000-00099.json"
    )))?;
    let quest = &definitions["records"]
        .as_array()
        .ok_or("quests")?
        .iter()
        .find(|row| row["definition"]["identity"]["key"] == QUEST)
        .ok_or("Present Quest")?["definition"];
    assert_eq!(quest["claims"][0]["key"], CLAIM);
    let cases = cases_including(|key| key == CLAIM)?;
    let chest = cases
        .iter()
        .find(|c| c.servable && c.claim == CLAIM)
        .ok_or("Present chest")?;
    let exchange: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/services/trade/exchanges.json"
    )))?;
    let npc = exchange["seymour"].as_str().ok_or("Seymour")?;
    let present = exchange["present"].as_str().ok_or("Present")?;
    let helmet = exchange["present_reward"].as_str().ok_or("Legion Helmet")?;
    assert_eq!(helmet, "oteryn:item.tibia.i3374");
    assert_eq!(present, "oteryn:item.tibia.i2856");
    assert_eq!(chest.root, "oteryn:item.tibia.i2854");
    assert_eq!(
        chest
            .contents
            .iter()
            .map(|(item, _, _)| item.as_str())
            .collect::<Vec<_>>(),
        [
            "oteryn:item.tibia.i2882",
            present,
            "oteryn:item.tibia.i2881",
            "oteryn:item.tibia.i2905"
        ]
    );
    let placement = super::npc_placement_fixtures::published(npc)?.ok_or("Academy")?;
    let p = &placement["cell"];
    let contact = Position {
        x: serde_json::from_value(p["x"].clone())?,
        y: serde_json::from_value(p["y"].clone())?,
        floor: -serde_json::from_value::<i8>(p["floor"].clone())?,
    };
    let (x, y, z) = chest.position;
    let at = cell(x, y, z);
    let start = cell(x, y + 1, z);
    run_journey(
        Route {
            name: "present_quest",
            quest: QUEST,
            claim: CLAIM,
            reward: ("oteryn:item.tibia.i2854", i64::from(chest.quantity)),
            // The region loader includes the Academy on its own floor. Only the chest
            // approach is contiguous. Relocation validates the distant landing.
            bounds: [at, start],
            start,
            ground_loot: &[],
            level: None,
            tools: &[],
        },
        async |j| {
            let tile = j.world.base().tile(x, y, z).ok_or("chest tile")?;
            let ordinal = super::qc_pinned_world::ordinal(tile, chest.appearance, None)?;
            for expected in [UseDisposition::Committed, UseDisposition::NothingToUse] {
                j.use_at(at, ordinal, expected).await?;
                j.checkpoint(true).await?;
                check_contents(j, chest, None).await?;
            }
            unpack(j, present).await?;
            check_contents(j, chest, Some(present)).await?;
            check_pack(j, &chest.root, present).await?;

            // Only the trip from Bear Room to the Academy is repositioned.
            relocate(
                &j.owner,
                &j.admitted,
                Position {
                    x: contact.x + 1,
                    ..contact
                },
            )
            .await?;
            let [seymour] = install_positions(&j.owner, &j.admitted, [npc], [contact]).await?;
            let command = j.admitted.continuity.next_command_id;
            let greeting = talk(&mut j.owner, &j.admitted, seymour, command, "hi").await?;
            assert!(
                greeting.iter().any(|s| s.contains("Academy of Rookgaard")),
                "{greeting:?}"
            );
            // A confirmation without an offer cannot consume the box.
            talk(&mut j.owner, &j.admitted, seymour, command + 1, "yes").await?;
            check_pack(j, &chest.root, present).await?;
            let prompt = ["Do you have a suitable present box for me?"];
            assert_eq!(
                talk(
                    &mut j.owner,
                    &j.admitted,
                    seymour,
                    command + 2,
                    "present box"
                )
                .await?,
                prompt
            );
            check_pack(j, &chest.root, present).await?;
            assert_eq!(
                talk(&mut j.owner, &j.admitted, seymour, command + 3, "yes").await?,
                ["THANK YOU! Here is a helmet that will serve you well."]
            );
            check_pack(j, &chest.root, helmet).await?;
            assert_eq!(
                talk(&mut j.owner, &j.admitted, seymour, command + 4, "box").await?,
                prompt
            );
            assert_eq!(
                talk(&mut j.owner, &j.admitted, seymour, command + 5, "yes",).await?,
                [
                    "HEY! You don't have one! Stop playing tricks on me or I'll give you some extra work!"
                ]
            );
            check_pack(j, &chest.root, helmet).await?;
            check_contents(j, chest, Some(present)).await?;
            let trades: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM game_npc_trades WHERE npc_key=$1 AND side=3",
            )
            .bind(npc)
            .fetch_one(&j.h.pool)
            .await?;
            assert_eq!(
                trades, 1,
                "the missing-box reply must not commit a second trade"
            );
            let farewell = talk(&mut j.owner, &j.admitted, seymour, command + 6, "bye").await?;
            assert!(
                farewell.iter().any(|s| s.contains("No running")),
                "{farewell:?}"
            );
            Ok(())
        },
    )
}

async fn check_pack(j: &Journey<'_, '_, '_>, bag: &str, other: &str) -> TestResult {
    let items: Vec<(String, i64)> = sqlx::query_as(
        "SELECT i.definition_production_key,i.quantity::bigint FROM game_item_container_entries e
         JOIN game_item_instances i USING(item_instance_id)
         WHERE e.character_id=encode($1,'hex')::uuid AND i.lifecycle=1
         ORDER BY i.definition_production_key LIMIT 3",
    )
    .bind(id(41).as_slice())
    .fetch_all(&j.h.pool)
    .await?;
    assert_eq!(items, [(bag.to_owned(), 1), (other.to_owned(), 1)]);
    Ok(())
}

async fn check_contents(
    j: &Journey<'_, '_, '_>,
    chest: &CatalogueChest,
    removed: Option<&str>,
) -> TestResult {
    let items: Vec<(String, i64, Option<i32>)> = sqlx::query_as(
        "SELECT i.definition_production_key,i.quantity::bigint,f.fluid_subtype::integer
         FROM game_reward_claim_mint_receipts r
         JOIN game_item_container_entries b ON b.item_instance_id=r.item_instance_id
         JOIN game_item_nested_entries n ON n.parent_item_instance_id=b.item_instance_id
         JOIN game_item_instances i ON i.item_instance_id=n.item_instance_id
         LEFT JOIN game_item_fluid_states f ON f.item_instance_id=i.item_instance_id
         WHERE b.character_id=encode($1,'hex')::uuid AND i.lifecycle=1
         ORDER BY n.placement_ordinal LIMIT 5",
    )
    .bind(id(41).as_slice())
    .fetch_all(&j.h.pool)
    .await?;
    let expected: Vec<_> = chest
        .contents
        .iter()
        .filter(|(key, _, _)| Some(key.as_str()) != removed)
        .map(|(key, count, _)| {
            (
                key.clone(),
                *count,
                chest
                    .fluids
                    .iter()
                    .find(|(item, _)| item == key)
                    .map(|(_, fluid)| *fluid),
            )
        })
        .collect();
    assert_eq!(items, expected);
    Ok(())
}

async fn unpack(j: &Journey<'_, '_, '_>, present: &str) -> TestResult {
    let key: Vec<u8> = sqlx::query_scalar(
        "SELECT uuid_send(i.item_instance_id) FROM game_reward_claim_mint_receipts r
         JOIN game_item_nested_entries n ON n.parent_item_instance_id=r.item_instance_id
         JOIN game_item_instances i ON i.item_instance_id=n.item_instance_id
         WHERE i.definition_production_key=$1 LIMIT 1",
    )
    .bind(present)
    .fetch_one(&j.h.pool)
    .await?;
    let session = j.admitted.game_session_id;
    let fence = j
        .owner
        .current_quest_fence(session)
        .await
        .map_err(|()| "item fence")?
        .ok_or("session")?;
    assert_eq!(
        j.owner
            .move_loop_item(
                j.admitted.runtime_actor.ok_or("actor")?,
                UseCommand {
                    game_session_id: session,
                    command_id: 90_002,
                    item_fence: Some(fence.item_fence())
                },
                LoopMove {
                    item: ItemKey::Instance(key.try_into().map_err(|_| "Present identity")?),
                    count: None,
                    target: LoopTarget::MainBackpack,
                    slot: None
                }
            )
            .await,
        LoopMoveResult::Committed
    );
    Ok(())
}
