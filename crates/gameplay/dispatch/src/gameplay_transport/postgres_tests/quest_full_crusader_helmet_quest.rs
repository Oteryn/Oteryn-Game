//! Fandom Crusader Helmet Quest/Spoiler, last part via the melee route.
//! The older cache journey clears this placement directly before walking.
use super::{
    TestResult,
    classic_quest_native_fixtures::{p, reward, use_object, use_tool, walk_to, walkable},
    explorer_brooch_journey_fixtures::{self as journey, Route, cell},
    l6_paradox_native_fixtures::at,
    quest_world_callbacks_fixtures::input_item,
    questpc6_fibula_route_fixtures::level,
};
use oteryn_gameplay_quests::quest::world_callbacks::Offering;
use oteryn_protocol_oteryn::world_object::UseDisposition;
use serde_json::Value;

#[test]
fn expertise_gate_through_web_to_helmet() -> TestResult {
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

    let claim = definition["claims"][0]["key"]
        .as_str()
        .ok_or("helmet claim")?;
    let cache = super::quest_catalogue_chests_fixtures::cases_including(|key| key == claim)?
        .into_iter()
        .find(|row| row.servable && row.claim == claim)
        .ok_or("native helmet cache")?;
    // Crystal 201189f8 data-global/startup/tables/chest.lua:1865-1872.
    assert_eq!((cache.unique, cache.appearance), (6164, 3990));
    assert_eq!(
        (cache.root.as_str(), cache.quantity),
        ("oteryn:item.tibia.i3391", 1)
    );
    let (x, y, floor) = cache.position;
    let skeleton = p(x, y, -floor);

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
            journey::claims(h, &player, &[], 0).await?;
            assert!(journey::rewards(h, &player).await?.is_empty());

            input_item(
                owner,
                player.item_fence.ok_or("item fence")?,
                &Offering {
                    position: beside,
                    item: "oteryn:item.tibia.i5467".into(),
                    count: 1,
                },
                899,
                true,
            )
            .await?;
            for roll in [3, 10] {
                owner
                    .states
                    .quest_callbacks
                    .fixture_outcome_roll
                    .store(roll, std::sync::atomic::Ordering::Relaxed);
                owner.clock_origin -= crate::gameplay_transport::map_door::WORLD_USE_WITH_COOLDOWN;
                assert_eq!(
                    use_tool(owner, &mut player, 5467, web, 1, 0).await?,
                    UseDisposition::Committed
                );
                assert_eq!(walkable(owner, web), roll == 10);
            }
            let map = owner.bundle_map().ok_or("mine map")?;
            let due = map
                .facts
                .next_movement_decay_time()
                .ok_or("burned web decay")?;
            assert_eq!(map.facts.expire_movement_items(due - 1), 0);
            assert_eq!(map.facts.expire_movement_items(due), 1);
            assert!(!walkable(owner, web));

            // Crystal register_actions.lua:236-237,276-277. A missed swing
            // also commits, so wait for the real passage to open.
            input_item(
                owner,
                player.item_fence.ok_or("item fence")?,
                &Offering {
                    position: beside,
                    item: "oteryn:item.tibia.i3280".into(),
                    count: 1,
                },
                900,
                true,
            )
            .await?;
            let mut started = owner.owner_now().get();
            for _ in 0..80 {
                owner.clock_origin = owner
                    .clock_origin
                    .checked_sub(crate::gameplay_transport::map_door::WORLD_USE_WITH_COOLDOWN)
                    .ok_or("weapon cooldown")?;
                started = owner.owner_now().get();
                assert_eq!(
                    use_tool(owner, &mut player, 3280, web, 1, 0).await?,
                    UseDisposition::Committed
                );
                if walkable(owner, web) {
                    break;
                }
            }
            assert!(walkable(owner, web));
            // Crystal items.xml:306-309 restores the east-west web after 60s.
            let due = owner
                .bundle_map()
                .ok_or("mine map")?
                .facts
                .next_movement_decay_time()
                .ok_or("web decay")?;
            let decay = 60_000_000;
            assert!((started + decay..=owner.owner_now().get() + decay).contains(&due));
            walk_to(owner, &mut player, web, 0).await?;
            assert_eq!(at(owner, &player).await?, web);
            walk_to(owner, &mut player, skeleton, 1).await?;
            journey::claims(h, &player, &[], 0).await?;
            reward(owner, &mut player, skeleton, 1).await?;
            journey::claims(h, &player, &[claim], 0).await?;
            let rewards = journey::rewards(h, &player).await?;
            let [(key, item, quantity, _, _)] = rewards.as_slice() else {
                return Err(format!("expected one helmet after replay, got {rewards:?}").into());
            };
            assert_eq!(key, claim);
            assert_eq!(item, &cache.root);
            assert_eq!(*quantity, i64::from(cache.quantity));
            Ok(())
        },
    )
}
