//! Blood Brothers, Crystal 201189f8 data-global/npc/julius.lua:119-169,229-241,306-327
//! and Tibia Fandom Blood Brothers Quest/Spoiler, Gaining Trust.
use super::{
    AdmittedSession, ComposedFreshAdmission, TestResult,
    classic_quests_fixtures::{install_positions, talk},
    death_ml_loss_composed_fixtures::current_fence,
    fixture::Harness,
    m39_bone_journey_fixtures::{carried, stage},
    npc_placement_fixtures::published,
    qengine_rewards_fixtures::talk_outcome,
    quest_world_callbacks_fixtures::input_item,
    quest_world_callbacks_fixtures::scenario::quest_npc_scenario,
};
use crate::gameplay_transport::{
    connection::UseCommand,
    equipment_move::move_equipment,
    item_move::{EquipmentMove, EquipmentMoveResult},
    item_view::ItemKey,
};
use oteryn_gameplay_quests::quest::world_callbacks::{Offering, Position};
use oteryn_protocol_oteryn::item_view::EquipmentSlot;
use serde_json::Value;
use std::time::Instant;

const NAME: &str = "blood-brothers-gaining-trust";

fn rules() -> TestResult<Value> {
    Ok(serde_json::from_str(include_str!(
        "../../../../../../content/dialogues/quest-rules/quest-batch3-qn3-blood_brothers.json"
    ))?)
}

fn julius(rules: &Value) -> TestResult<&str> {
    Ok(rules["rules"][0]["npc"].as_str().ok_or("Julius")?)
}

fn placement() -> TestResult<Position> {
    let row = published(julius(&rules()?)?)?.ok_or("Julius placement")?;
    let part = |key: &str| row["cell"][key].as_i64().ok_or("published cell");
    Ok(Position {
        x: u16::try_from(part("x")?)?,
        y: u16::try_from(part("y")?)?,
        floor: i8::try_from(-part("floor")?)?,
    })
}

async fn wear_necklace(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    h: &Harness,
    rules: &Value,
    at: Position,
) -> TestResult {
    let item = rules["rules"][0]["guards"]
        .as_array()
        .ok_or("proof guards")?
        .iter()
        .find(|guard| guard["slot"] == "necklace")
        .and_then(|guard| guard["item"].as_str())
        .ok_or("garlic necklace")?;
    let session = admitted.game_session_id;
    input_item(
        owner,
        current_fence(owner, session).await?.item_fence(),
        &Offering {
            position: Position { x: at.x - 1, ..at },
            item: item.into(),
            count: 1,
        },
        80,
        true,
    )
    .await?;
    let instance: Vec<u8> = sqlx::query_scalar(
        "SELECT uuid_send(item_instance_id) FROM game_item_instances WHERE definition_production_key=$1 AND lifecycle=1",
    ).bind(item).fetch_one(&h.pool).await?;
    let command = UseCommand {
        game_session_id: session,
        command_id: 600,
        item_fence: Some(current_fence(owner, session).await?.item_fence()),
    };
    let result = move_equipment(
        owner,
        admitted.runtime_actor.ok_or("player")?,
        command,
        EquipmentMove::Equip {
            item: ItemKey::Instance(instance.try_into().map_err(|_| "necklace instance")?),
            to: EquipmentSlot::Necklace,
        },
    )
    .await;
    assert!(matches!(result, EquipmentMoveResult::Committed));
    Ok(())
}

#[test]
fn blood_brothers_gaining_trust() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    // Crystal actions_blood_goblet.lua:1-20: the bone pile yields one goblet, once.
    let goblet = super::quest_world_callbacks_fixtures::callback("blood-brothers-blood-goblet")?;
    let reward = goblet.effects.item_reward.as_ref().ok_or("goblet")?;
    assert_eq!(reward.item, "oteryn:item.tibia.i8531");
    let start = Instant::now();
    let result =
        super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(NAME, 256 << 20, || {
            // Fandom minimum level and Premium. Supply a necklace and, after the refusal, one externally baked loaf.
            quest_npc_scenario(placement()?, Some(40), true, 16, |owner, admitted, h| {
                Box::pin(async move {
                    let rules = rules()?;
                    let mission = rules["tracks"][0]["key"].as_str().ok_or("Mission 1")?;
                    let at = placement()?;
                    let [npc] = install_positions(owner, admitted, [julius(&rules)?], [at]).await?;
                    wear_necklace(owner, admitted, h, &rules, at).await?;
                    assert_eq!(stage(h, mission).await?, None);
                    let greeting = talk(owner, admitted, npc, 601, "hi").await?;
                    eprintln!("greeting {greeting:?}");
                    assert!(!greeting.is_empty());
                    talk_outcome(owner, admitted, npc, 602, "yes").await?;
                    assert_eq!(stage(h, mission).await?, None, "no acceptance before offer");
                    for (id, word, expected) in [
                        (603, "mission", None),
                        (604, "yes", Some(1)),
                        (605, "mission", Some(2)),
                        (606, "garlic bread", Some(2)),
                        (607, "yes", Some(3)),
                    ] {
                        let lines = talk(owner, admitted, npc, id, word).await?;
                        assert!(!lines.is_empty(), "{id} {word}");
                        assert_eq!(stage(h, mission).await?, expected, "{id} {word}");
                    }
                    let refused = talk(owner, admitted, npc, 608, "mission").await?;
                    assert!(
                        refused
                            .iter()
                            .any(|line| line.contains("don't have the garlic bread"))
                    );
                    talk_outcome(owner, admitted, npc, 609, "aaah").await?;
                    assert_eq!(stage(h, mission).await?, Some(3));

                    let fence = current_fence(owner, admitted.game_session_id).await?;
                    input_item(
                        owner,
                        fence.item_fence(),
                        &Offering {
                            position: Position { x: at.x - 1, ..at },
                            item: "oteryn:item.tibia.i8194".into(),
                            count: 1,
                        },
                        81,
                        true,
                    )
                    .await?;
                    talk(owner, admitted, npc, 610, "mission").await?;
                    assert_eq!(carried(h, 8194).await?, 1);
                    talk(owner, admitted, npc, 611, "aaah").await?;
                    assert_eq!(stage(h, mission).await?, Some(4));
                    assert_eq!(carried(h, 8194).await?, 0);
                    let suspects = rules["tracks"]
                        .as_array()
                        .ok_or("tracks")?
                        .iter()
                        .filter_map(|row| row["key"].as_str())
                        .find(|key| key.ends_with("/mission02"))
                        .ok_or("Bad Eggs")?;
                    talk(owner, admitted, npc, 612, "yes").await?;
                    assert_eq!(stage(h, suspects).await?, None);
                    talk(owner, admitted, npc, 613, "yes").await?;
                    assert_eq!(stage(h, suspects).await?, Some(1));
                    assert_eq!(carried(h, 9041).await?, 0);
                    Ok(())
                })
            })
        });
    eprintln!(
        "POSTGRES_CASE_COMPLETED {NAME} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}
