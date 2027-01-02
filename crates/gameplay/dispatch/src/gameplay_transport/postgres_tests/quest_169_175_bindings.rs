use super::TestResult;
use super::fixture::{debug, id};
use super::l6_world_pickups_fixtures::{ExpectedTile, NativeCrop, native_crop};
use crate::content::native_cell_lookup::NativeMovementCollisionIndex;
use crate::foundation::WorldId;
use crate::gameplay_transport::quest_callbacks::matches;
use crate::map::boot::BundleCollisionIndexExt;
use crate::map::overlay::TilePos;
use crate::map::view::placement_key;
use oteryn_gameplay_quests::quest::loader::load_embedded_quest_state;
use oteryn_gameplay_quests::quest::world_callbacks::{Trigger, load_for};
use std::collections::BTreeMap;

#[test]
fn q169_coordinate_notes_use_binds_to_the_source_uid() -> TestResult {
    let loaded = load_embedded_quest_state("content-1").map_err(debug)?;
    let catalogue = loaded.catalogue();
    let callbacks = load_for(catalogue)?;
    let notes = callbacks
        .iter()
        .find(|row| row.key.ends_with("/liquid-black-coordinates-notes"))
        .ok_or("notes USE callback")?;
    assert_eq!(notes.trigger, Trigger::Use);
    assert_eq!(notes.selector.unique, Some(57743));
    let source = notes
        .selector
        .native
        .as_ref()
        .ok_or("retained notes placement")?;
    let (x, y) = (source.position.x, source.position.y);
    let world_id = WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, pin) = super::death_ml_loss_composed_fixtures::production_generation_with_pin(
        world_id,
        "content-1",
    )?;
    let native = controller
        .active()
        .and_then(|generation| generation.native_gameplay())
        .ok_or("native content")?;
    let world = native_crop(
        native,
        NativeCrop {
            bytes: include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../../content/world/placements/region-z08-x130-y122.b3"
            )),
            region: (8, 130, 122),
            // Crop maxima are exclusive; the start tile (x, y + 1) must be inside.
            bounds: (x, y, x + 1, y + 2),
            start: (x, y + 1),
            expected: vec![ExpectedTile {
                position: (x, y),
                ids: vec![10605, 6477, u32::from(source.appearance)],
                counted_entry: None,
            }],
        },
    )?;
    let cells = world.movement_cells(pin.qualified_room().movement_cells())?;
    let NativeMovementCollisionIndex::Bundle(index) = cells.index() else {
        return Err("bundle collision index".into());
    };
    let pos = TilePos {
        x,
        y,
        floor: source.position.floor,
    };
    assert!(matches(
        index.map(),
        notes,
        placement_key(pos, source.ordinal).ok_or("notes chest")?
    ));
    assert!(!matches(
        index.map(),
        notes,
        placement_key(pos, 0).ok_or("ground")?
    ));
    let transition = catalogue.transition(&notes.key).ok_or("notes transition")?;
    let track = &notes.storage[0].track;
    assert!(catalogue.evaluate(transition, &BTreeMap::new(), 0).is_err());
    let changes = catalogue
        .evaluate(transition, &BTreeMap::from([(track.clone(), 1)]), 0)
        .map_err(debug)?;
    assert_eq!((changes[0].before, changes[0].after), (1, 2));
    assert!(
        catalogue
            .evaluate(transition, &BTreeMap::from([(track.clone(), 2)]), 0)
            .is_err()
    );
    let reward = notes
        .item_reward()
        .as_ref()
        .ok_or("coordinate notes reward")?;
    assert_eq!(
        (&*reward.item, reward.count),
        ("oteryn:item.tibia.i14176", 1)
    );
    Ok(())
}

#[test]
fn q170_war_plans_use_matches_the_captured_blackboard_only() -> TestResult {
    let world_id = WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, pin) = super::death_ml_loss_composed_fixtures::production_generation_with_pin(
        world_id,
        "content-1",
    )?;
    let generation = controller.active().ok_or("content generation")?;
    let native = generation.native_gameplay().ok_or("native content")?;
    let loaded = load_embedded_quest_state("content-1").map_err(debug)?;
    let callbacks = load_for(loaded.catalogue())?;
    let plans = callbacks
        .iter()
        .find(|row| row.key.ends_with("/authored-machinery-war-plans"))
        .ok_or("war plans USE callback")?;
    let source = plans
        .selector
        .native
        .as_ref()
        .ok_or("blackboard selector")?;
    let (x, y) = (source.position.x, source.position.y);
    let world = native_crop(
        native,
        NativeCrop {
            bytes: include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../../content/world/placements/region-z09-x128-y123.b3"
            )),
            region: (9, 128, 123),
            // Crop maxima are exclusive; the start tile (x + 1, y + 3) must be inside.
            bounds: (x, y, x + 2, y + 4),
            start: (x + 1, y + 3),
            expected: vec![ExpectedTile {
                position: (x, y),
                ids: vec![1128, 1450, u32::from(source.appearance)],
                counted_entry: None,
            }],
        },
    )?;
    let cells = world.movement_cells(pin.qualified_room().movement_cells())?;
    let NativeMovementCollisionIndex::Bundle(index) = cells.index() else {
        return Err("bundle collision index".into());
    };
    let pos = TilePos {
        x,
        y,
        floor: source.position.floor,
    };
    let key = placement_key(pos, source.ordinal).ok_or("blackboard key")?;
    assert!(matches(index.map(), plans, key));
    let wall = placement_key(pos, source.ordinal - 1).ok_or("wall key")?;
    assert!(!matches(index.map(), plans, wall));
    Ok(())
}

#[test]
fn q175_fernlor_opens_journal_and_lai_consumes_first_essences() -> TestResult {
    use oteryn_gameplay_quests::quest::reward_callbacks::offered_for;
    use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;

    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async |admin| {
        let h = super::fixture::Harness::create_with_admission_seed(
            admin,
            "q175_fernlor_lai",
            true,
            false,
        )
        .await?;
        let result = async {
            super::prepare_current_session(&h).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
            // The player and both NPCs hold one actor slot each.
            let world_id = WorldId::decode(&id(42)).map_err(debug)?;
            let (controller, pin) =
                super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                    world_id, "content-1",
                )?;
            let deps = super::Dependencies::with_content_and_capacity(
                pin.into_channel_pin(),
                crate::content::qualify_native_entry_room(world_id).map_err(debug)?,
                crate::spell::cast::v1_spell_book().map_err(debug)?,
                3,
            )?;
            let loaded = load_embedded_quest_state("content-1").map_err(debug)?;
            let callbacks = offered_for(loaded.catalogue())?;
            let fernlor = callbacks.iter().find(|row| row.key.ends_with("/nrwicked-fernlor-investigation"))
                .ok_or("Fernlor callback")?;
            let lai = callbacks.iter().find(|row| row.key.ends_with("/nrwicked-lai-initial-essences"))
                .ok_or("Lai callback")?;
            let premium = super::qengine_endgame_stories_fixtures::current_premium(&h).await?;
            let mut owner = deps.owner(&h, &authority);
            owner.premium_coordinator = Some(&premium);
            owner.admit_premium(id(40), deps.admitted.game_session_id);
            owner.active_generation = controller.active();
            owner.quest_catalogue = Some(std::sync::Arc::new(loaded.catalogue().clone()));
            let mut admitted = deps.admitted;
            // The NPC wire connections join a session that has already entered the world.
            admitted.first_entry = super::FirstEntryOutcome::Positioned;
            // This room has no Bundle map, so its own offer has no NPC service. The talk needs
            // no map view: select only what it uses from the production offer.
            crate::gameplay_transport::capabilities::SelectedCapabilities::select(
                crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES,
                &[3, 4, 6],
            )
                .map(|capabilities| admitted.continuity.selected_capabilities = capabilities)
                .ok_or("NPC capabilities")?;
            let fence = owner.current_quest_fence(admitted.game_session_id).await
                .map_err(|()| "initial quest fence")?.ok_or("initial quest fence")?;
            admitted.item_fence = Some(fence.item_fence());
            owner.runtime.lock().await
                .initialize_first_entry_position(deps.actor)
                .map_err(debug)?;
            // Lai takes the essences from the Character's own backpack.
            let essence = &lai.take[0];
            super::item_look_fixtures::seed_main_backpack(
                &h, &[(essence.item.as_str(), i64::from(essence.count))],
            ).await?;
            let content_pin = owner.runtime.lock().await.content_pin().clone();
            super::e2e_mkt_rows::record_activation(&h, &content_pin).await?;
            super::qengine_outfit_stories_fixtures::seed_production_progression_context(
                &h, &owner, admitted.game_session_id,
            ).await?;
            owner.admit_progression_session(&mut admitted).await;
            // Fernlor asks for level 250 and Premium.
            super::qengine_outfit_stories_fixtures::earn_level(
                &owner, &admitted, &authority, 250,
            ).await?;
            let [fernlor_actor, lai_actor] = super::classic_quests_fixtures::install(
                &owner, &admitted, [&fernlor.npc, &lai.npc],
            ).await?;
            // Nothing admitted a quest copy yet: NPC dialogue reads the one inserted here.
            owner.refresh_quest_session(admitted.game_session_id, true).await;
            assert_eq!(
                super::qengine_rewards_fixtures::wire_reward(
                    &mut owner, &mut admitted, fernlor_actor, fernlor, false,
                ).await?.0,
                NpcIntentDisposition::Ok
            );
            let progress = async |track: &str| -> TestResult<i64> {
                Ok(sqlx::query_scalar(
                    "SELECT value FROM game_character_quest_tracks WHERE quest_key=$1 AND track_key=$2",
                ).bind(&fernlor.quest).bind(track).fetch_one(&h.pool).await?)
            };
            assert_eq!(progress(&fernlor.storage[0].track).await?, 1);

            let item = essence.item.strip_prefix("oteryn:item.tibia.i")
                .ok_or("essence item key")?.parse()?;
            assert_eq!(
                super::qengine_rewards_fixtures::wire_reward(
                    &mut owner, &mut admitted, lai_actor, lai, false,
                ).await?.0,
                NpcIntentDisposition::Ok
            );
            assert_eq!(progress(&lai.storage[0].track).await?, 1);
            assert_eq!(super::qengine_voucher_stories_fixtures::quantity(&h, item).await?, 0);
            eprintln!("POSTGRES_CASE_COMPLETED q175_fernlor_opens_journal_and_lai_consumes_first_essences");
            Ok(())
        }.await;
        result.and(h.cleanup().await)
    })
}

#[test]
fn q173_nightmare_diary_use_binds_the_twenty_creature_objective() -> TestResult {
    use oteryn_gameplay_quests::quest::native_kill_goals;

    let world_id = WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, pin) = super::death_ml_loss_composed_fixtures::production_generation_with_pin(
        world_id,
        "content-1",
    )?;
    let native = controller
        .active()
        .and_then(|generation| generation.native_gameplay())
        .ok_or("native content")?;
    let loaded = load_embedded_quest_state("content-1").map_err(debug)?;
    let catalogue = loaded.catalogue();
    let goal = native_kill_goals::load()?
        .iter()
        .find(|goal| goal.key.ends_with("/nightmare-isles"))
        .ok_or("Nightmare Isles goal")?;
    let callbacks = load_for(catalogue)?;
    let diary = callbacks
        .iter()
        .find(|row| row.key == goal.activation)
        .ok_or("diary USE callback")?;
    let pos = diary.selector.position.ok_or("diary position")?;
    let (x, y) = (pos.x, pos.y);
    let world = native_crop(
        native,
        NativeCrop {
            bytes: include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../../content/world/placements/region-z08-x130-y127.b3"
            )),
            region: (8, 130, 127),
            // Crop maxima are exclusive; the diary (x, y) and start (x + 1, y) must be inside.
            bounds: (x, y - 1, x + 2, y + 1),
            start: (x + 1, y),
            expected: vec![ExpectedTile {
                position: (x, y),
                ids: vec![
                    11942,
                    u32::from(diary.selector.appearance.ok_or("diary appearance")?),
                ],
                counted_entry: None,
            }],
        },
    )?;
    let cells = world.movement_cells(pin.qualified_room().movement_cells())?;
    let NativeMovementCollisionIndex::Bundle(index) = cells.index() else {
        return Err("bundle collision index".into());
    };
    let key = placement_key(
        TilePos {
            x,
            y,
            floor: pos.floor,
        },
        1,
    )
    .ok_or("diary key")?;
    assert!(matches(index.map(), diary, key));
    let activate = catalogue
        .transition(&goal.activation)
        .ok_or("hunt activation")?;
    let mut tracks = BTreeMap::new();
    assert!(catalogue.evaluate(activate, &tracks, 0).is_err());
    for callback in callbacks
        .iter()
        .filter(|row| row.key.contains("/nightmare-isles-entry/"))
    {
        let entry = catalogue
            .transition(&callback.key)
            .ok_or("entrance transition")?;
        for change in catalogue.evaluate(entry, &tracks, 0).map_err(debug)? {
            tracks.insert(change.track, change.after);
        }
    }
    for change in catalogue.evaluate(activate, &tracks, 0).map_err(debug)? {
        tracks.insert(change.track, change.after);
    }
    let death = catalogue
        .transition(&goal.key)
        .ok_or("native death transition")?;
    assert_eq!(goal.count, 20);
    for count in 1..=i64::from(goal.count) {
        assert!(goal.active(&tracks));
        let changes = catalogue.evaluate(death, &tracks, 0).map_err(debug)?;
        assert_eq!(changes.len(), 2);
        assert_eq!(changes[1].after, count);
        for change in changes {
            tracks.insert(change.track, change.after);
        }
    }
    assert!(!goal.active(&tracks));
    assert!(catalogue.evaluate(death, &tracks, 0).is_err());
    Ok(())
}
