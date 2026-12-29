//! Crusader Helmet Quest/Spoiler, last part. Stop at the intact web.
//! The older cache journey clears this placement directly before walking.
use super::{
    TestResult,
    classic_quest_native_fixtures::{p, use_object, use_tool, walk_to, walkable},
    explorer_brooch_journey_fixtures::{self as journey, Route, cell},
    l6_paradox_native_fixtures::at,
    quest_world_callbacks_fixtures::input_item,
    questpc6_fibula_route_fixtures::level,
};
use oteryn_gameplay_quests::quest::world_callbacks::Offering;
use oteryn_protocol_oteryn::world_object::UseDisposition;
use serde_json::Value;

#[test]
fn expertise_gate_to_blocking_web_slice() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    // Route borrows a static quest key from the shipped definitions.
    static DEFINITIONS: std::sync::OnceLock<Value> = std::sync::OnceLock::new();
    let definitions = serde_json::from_str(include_str!(
        "../../../../../../content/quests/definitions/quests-00000-00099.json"
    ))?;
    let definition = DEFINITIONS.get_or_init(|| definitions)["records"]
        .as_array()
        .ok_or("quest records")?
        .iter()
        .map(|record| &record["definition"])
        .find(|row| row["display_name"] == "Crusader Helmet Quest")
        .ok_or("Crusader Helmet definition")?;
    let quest = definition["identity"]["key"].as_str().ok_or("quest key")?;
    assert_eq!(definition["requirements"]["premium"], false);
    let minimum = u32::try_from(
        definition["requirements"]["min_level"]
            .as_u64()
            .ok_or("level")?,
    )?;
    assert_eq!(minimum, 35);

    // Native B3 placements, as in classic_quest_native_fixtures::crusader_helmet.
    let gate = p(32475, 31946, 13);
    let web = p(32460, 31928, 14);
    let start = cell(gate.x, gate.y + 1, -gate.floor);
    journey::run(
        "crusader-helmet-journey",
        Route {
            quest,
            start,
            spawn: None,
        },
        async move |owner, h, mut player, _| {
            level(owner, &mut player, minimum - 1).await?;
            assert_eq!(
                use_object(owner, &mut player, gate, 1).await?,
                UseDisposition::Locked
            );
            journey::assert_at(owner, &player, start).await?;
            level(owner, &mut player, minimum).await?;
            assert_eq!(
                use_object(owner, &mut player, gate, 1).await?,
                UseDisposition::Committed
            );
            assert_eq!(at(owner, &player).await?, gate);

            walk_to(owner, &mut player, web, 1).await?;
            let beside = at(owner, &player).await?;
            assert_eq!(beside.floor, web.floor);
            assert_eq!(beside.x.abs_diff(web.x).max(beside.y.abs_diff(web.y)), 1);
            assert!(!walkable(owner, web));
            // Crystal 201189f8 destroy.lua and actions_fire_bug.lua:123-134.
            for (serial, tool) in [(900, 3274), (901, 5467)] {
                input_item(
                    owner,
                    player.item_fence.ok_or("item fence")?,
                    &Offering {
                        position: beside,
                        item: format!("oteryn:item.tibia.i{tool}"),
                        count: 1,
                    },
                    serial,
                    true,
                )
                .await?;
                let result = use_tool(owner, &mut player, tool, web, 1, 0).await?;
                eprintln!("Crusader web tool={tool} result={result:?}");
                assert_eq!(result, UseDisposition::NothingToUse);
                assert!(!walkable(owner, web));
            }
            journey::claims(h, &player, &[], 0).await?;
            assert!(journey::rewards(h, &player).await?.is_empty());
            Ok(())
        },
    )
}
