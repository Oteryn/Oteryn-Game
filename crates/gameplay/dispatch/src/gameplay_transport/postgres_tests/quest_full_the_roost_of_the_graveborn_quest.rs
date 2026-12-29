//! Fandom 109735/109746, Visit Draconia. Prepare level, Premium and the
//! locations only. The carried head must come from the conversation.
use super::TestResult;
use super::classic_quests_fixtures::{install_positions, talk};
use super::fixture::{Harness, debug, id};
use super::m39_bone_journey_fixtures::carried;
use super::qengine_rewards_fixtures::talk_outcome;
use super::quest_world_callbacks_fixtures::{local, scenario::quest_npc_scenario};
use oteryn_gameplay_quests::quest::{reward_callbacks, world_callbacks::Position};
use oteryn_protocol_oteryn::world_object::{
    UseDisposition, UseIntent, UseTarget, encode_item_use_intent,
};
use std::{num::NonZeroU64, time::Instant};

#[test]
fn unrest_to_draconia() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "graveborn",
        256 << 20,
        journey,
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED graveborn duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

fn opening() -> TestResult<&'static reward_callbacks::RewardCallback> {
    reward_callbacks::embedded_callbacks()?
        .iter()
        .find(|row| row.key == "oteryn:quest-reward/graveborn/totem")
        .ok_or_else(|| "missing Graveborn opening".into())
}

async fn progress(h: &Harness) -> TestResult<Option<i64>> {
    let [storage] = opening()?.storage.as_slice() else {
        return Err("expected one totem track".into());
    };
    Ok(sqlx::query_scalar(
        "SELECT value FROM game_character_quest_tracks WHERE track_key=$1 AND character_id=encode($2,'hex')::uuid",
    ).bind(&storage.track).bind(id(41).as_slice()).fetch_optional(&h.pool).await?)
}

fn journey() -> TestResult {
    let row = opening()?;
    assert_eq!(row.quest, "oteryn:quest.the_roost_of_the_graveborn_quest");
    assert_eq!(row.minimum_level, Some(450));
    assert!(row.requires_premium);
    let at = placement(row)?;
    quest_npc_scenario(
        at,
        row.minimum_level,
        row.requires_premium,
        16,
        |owner, a, h| {
            Box::pin(async move {
                let row = opening()?;
                let at = placement(row)?;
                let head = row.give.as_ref().ok_or("Jade Dragon Head")?;
                assert_eq!(head.item, "oteryn:item.tibia.i51976");
                assert_eq!(head.count, 1);
                let spirit = reward_callbacks::embedded_callbacks()?
                    .iter()
                    .find(|r| {
                        r.quest == row.quest && r.key == "oteryn:quest-reward/graveborn/spirit"
                    })
                    .ok_or("Dragon Ancestor Spirit")?;
                let cemetery = placement(spirit)?;
                let [npc, ancestor] =
                    install_positions(owner, a, [&row.npc, &spirit.npc], [at, cemetery]).await?;
                talk(owner, a, npc, 601, "hi").await?;
                talk_outcome(owner, a, npc, 602, "yes").await?;
                assert_eq!(progress(h).await?, None);
                assert_eq!(carried(h, 51976).await?, 0);
                let offer = talk(owner, a, npc, 603, "unrest").await?;
                assert!(offer.iter().any(|s| s.contains("Draconia")), "{offer:?}");
                assert_eq!(progress(h).await?, None);
                assert_eq!(carried(h, 51976).await?, 0);
                let reply = talk(owner, a, npc, 604, "yes").await?;
                assert!(reply.iter().any(|s| s.contains("totem")), "{reply:?}");
                assert_eq!(progress(h).await?, Some(1));
                assert_eq!(carried(h, 51976).await?, 1);
                talk_outcome(owner, a, npc, 605, "unrest").await?;
                talk_outcome(owner, a, npc, 606, "yes").await?;
                assert_eq!(progress(h).await?, Some(1));
                assert_eq!(carried(h, 51976).await?, 1);

                talk_outcome(owner, a, npc, 607, "bye").await?;
                let islands: serde_json::Value = serde_json::from_str(include_str!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../../../content/world/areas/islands/islands-00000-00062.json"
                )))?;
                let island = islands["records"]
                    .as_array()
                    .ok_or("islands")?
                    .iter()
                    .map(|r| &r["declaration"])
                    .find(|d| d["identity"]["key"] == "oteryn:area.island.draconia")
                    .ok_or("Draconia")?;
                let anchor = &island["anchor"];
                let surface = Position {
                    x: serde_json::from_value(anchor["x"].clone())?,
                    y: serde_json::from_value(anchor["y"].clone())?,
                    floor: -serde_json::from_value::<i8>(anchor["floor"].clone())?,
                };
                super::qengine_kill_stories_fixtures::move_actor(
                    owner,
                    a.runtime_actor.ok_or("player")?,
                    local(surface),
                )
                .await?;
                super::qd_world_fixtures::select_talk_capabilities(owner, a, &[4, 6, 11, 15, 18])?;
                let source = owner
                    .active_generation
                    .and_then(|g| g.native_gameplay())
                    .and_then(|n| n.item_index())
                    .and_then(|i| i.definition_ref("Item", &head.item, "definition-r1"))
                    .ok_or("Jade Dragon Head definition")?;
                let payload = encode_item_use_intent(&UseIntent {
                    target: UseTarget::Item(NonZeroU64::MIN),
                    use_with: None,
                    use_with_map_item: None,
                    use_with_position: None,
                })
                .map_err(debug)?;
                let (next, outcome, _) = super::item_craft_fixtures::exchange(
                    owner,
                    *a,
                    a.continuity.next_command_id,
                    &payload,
                    Some(source),
                )
                .await?;
                *a = next;
                assert_eq!(outcome, UseDisposition::Committed);
                assert_eq!(progress(h).await?, Some(2));
                assert_eq!(carried(h, 51976).await?, 1);

                let actor = a.runtime_actor.ok_or("player")?;
                super::qengine_kill_stories_fixtures::move_actor(
                    owner,
                    actor,
                    local(Position {
                        x: cemetery.x - 1,
                        ..cemetery
                    }),
                )
                .await?;
                let greet = talk(owner, a, ancestor, 608, "hi").await?;
                assert_eq!(
                    greet,
                    ["This one knows you came here for the disturbance of the {spirit} world!"]
                );
                talk(owner, a, ancestor, 609, "spirit").await?;
                assert_eq!(progress(h).await?, Some(3));
                talk_outcome(owner, a, ancestor, 610, "bye").await?;
                super::qengine_kill_stories_fixtures::move_actor(
                    owner,
                    actor,
                    local(Position { x: at.x - 1, ..at }),
                )
                .await?;
                talk(owner, a, npc, 611, "hi").await?;
                let report = talk(owner, a, npc, 612, "mission").await?;
                assert!(
                    report.iter().any(|line| line.contains("Greenshore")),
                    "{report:?}"
                );
                assert_eq!(progress(h).await?, Some(4));
                assert_eq!(carried(h, 51976).await?, 1);
                Ok(())
            })
        },
    )
}

fn placement(row: &reward_callbacks::RewardCallback) -> TestResult<Position> {
    let mut families = oteryn_world_bundle_compiler::project::Families::default();
    families.add_npc_placements(include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/world/npc-placements/placements-00500-00999.json"
    )))?;
    families.add_npc_placements(include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/world/npc-placements/placements-00000-00055.json"
    )))?;
    let (x, y, z) = families
        .npc_placements
        .iter()
        .find(|p| p.npc == row.npc)
        .ok_or("Graveborn NPC placement")?
        .cell;
    Ok(Position {
        x,
        y,
        floor: -i8::try_from(z)?,
    })
}
