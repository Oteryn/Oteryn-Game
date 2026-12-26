//! A selected source must survive the craft owner's current-day and terrain checks.
use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::item_craft::{FishingQuestCredit, GatheringCraft, ItemCraftRequest, gathering_roll};
use crate::durability::terrain_tool::{TerrainMutation, TerrainScope};
use crate::foundation::{CommandId, CommandRef};
use crate::gameplay_transport::item_ref_admission::NativeItemWeights;
use oteryn_gameplay_items::fishing::{GatheringAttempt, FISHING_ROD, WORM};
use oteryn_gameplay_world_change::fishing::RIVER;
use oteryn_protocol_oteryn::world_object::UseDisposition;

#[test]
fn river_variant_fishing_commits_bait_terrain_and_journal_once() -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| scenario().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "variant fishing scenario panicked")??;
    Ok(())
}

fn scenario() -> TestResult {
    run(async |admin| {
        let h = Harness::create_with_admission_seed(admin, "variant_fishing", true, false).await?;
        super::reset();
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
        let deps = Dependencies::new()?;
        let world = deps.admitted.world_id;
        let session = deps.admitted.game_session_id;
        let (controller, pin) = crate::content::native_gameplay::test_support::activated_with_loot_tables(world, None);
        let native = controller.active().and_then(|a| a.native_gameplay()).ok_or("native catalogue")?;
        assert!(native.item_policy_for_source_id(u32::from(RIVER.fish)).is_some());
        let weights = NativeItemWeights(native);
        let current = crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
            .current_session_at(session).await?.0;
        let fence = crate::gameplay_transport::item_fence_of(current).ok_or("item fence")?;
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
            .bind(id(41).as_slice()).execute(&h.pool).await?;
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).bind(pin.identity().server_artifact_digest().as_slice())
            .bind(pin.identity().client_artifact_digest().as_slice()).bind(pin.frame_binding().digest().as_slice())
            .execute(&h.pool).await?;
        super::item_look_fixtures::seed_main_backpack(&h, &[(WORM, 3), (FISHING_ROD, 1)]).await?;
        let layers: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../../content/encounters/world-changes/layers.json"
        ))?;
        let sites = layers["layers"].as_array().ok_or("layers")?.iter()
            .find(|layer| layer["key"].as_str().is_some_and(|key| RIVER.admits_layer(key)))
            .and_then(|layer| layer["tiles"].as_array()).ok_or("fishing sites")?;
        let mut keys = Vec::new();
        for tile in sites.iter().take(2) {
            let [x, y, z]: [u16; 3] = serde_json::from_value(tile["position"].clone())?;
            let ordinal = tile["entries"].as_array().ok_or("entries")?.iter()
                .position(|entry| entry[0].as_u64() == Some(u64::from(RIVER.water)))
                .ok_or("water")?;
            keys.push((u64::from(x) << 32) | (u64::from(y) << 16) | (u64::from(z) << 8) | u64::try_from(ordinal)?);
        }
        let selected = |epoch, wet| {
            oteryn_gameplay_world_change::recipes::Selected::roll(world.as_bytes(), epoch)
                .is_ok_and(|day| day.active().any(|(d, _)| d.key == "river_runs_deep") == wet)
        };
        let dry = (1..100).find(|epoch| selected(*epoch, false)).ok_or("dry epoch")?;
        let wet = (dry + 1..200).find(|epoch| selected(*epoch, true)).ok_or("wet epoch")?;
        let map_digest = [0xA7_u8; 32];
        let map_revision = format!("sha256:{}", map_digest.iter().map(|b| format!("{b:02x}")).collect::<String>());
        let permit = crate::durability::spell_owner_commit::SpellLanePermit::of_fresh_scope(fence.runtime_scope)
            .await.map_err(debug)?;
        let lowered = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1").map_err(debug)?;
        let credit = FishingQuestCredit::from_catalogue(&RIVER, lowered.catalogue()).ok_or("journal binding")?;
        let craft = |request| h.root.craft_item(&permit, &authority, &h.node, fence, request, native, &weights, false);
        seed_epoch(&h, world, dry, &map_revision).await?;
        for (index, key) in keys.into_iter().enumerate() {
            let catch = index == 1;
            let intent = vec![91, u8::try_from(index)?];
            let start = 1000 * (1 + u64::try_from(index)?);
            let command = (start..start + 1000).find(|id| {
                gathering_roll(native.source_digest(), session, *id, &intent)
                    .is_some_and(|roll| RIVER.yield_item(roll).is_some() == catch)
            }).ok_or("bounded draw")?;
            let mut placement = map_digest.to_vec();
            placement.extend_from_slice(&key.to_be_bytes());
            let mut request = ItemCraftRequest {
                command: CommandRef::new(session, CommandId::new(command).map_err(debug)?),
                source: id(71),
                tool: Some(id(72)),
                ingredient: None,
                station: None,
                intent,
                enchanting: None,
                gathering: Some(GatheringCraft {
                    scope: TerrainScope {
                        map_revision: map_revision.clone(),
                        content_generation: native.source_digest(),
                        reset_epoch: i64::try_from(wet)?,
                    },
                    mutation: TerrainMutation {
                        quest_catalogue: None,
                        tool: id(72),
                        tool_key: FISHING_ROD.into(),
                        tool_revision: "definition-r1".into(),
                        placement,
                        expected_revision: 0,
                        before: RIVER.water.into(),
                        after: RIVER.spent.into(),
                        decay: vec![(RIVER.water.into(), RIVER.decay_ms)],
                    },
                    attempt: GatheringAttempt {
                        after: Some(RIVER.spent),
                        yield_item: catch.then_some(RIVER.fish),
                        consumes_bait: true,
                    },
                    fishing_credit: catch.then(|| credit.clone()),
                }),
            };
            if index == 0 {
                // The desert-water gate answers first: no river is projected for a retired or dry day.
                assert_eq!(craft(request.clone()).await?, Some(UseDisposition::NothingToUse));
                request.gathering.as_mut().ok_or("cast")?.scope.reset_epoch = i64::try_from(dry)?;
                assert_eq!(craft(request.clone()).await?, Some(UseDisposition::NothingToUse));
                request.gathering.as_mut().ok_or("cast")?.scope.reset_epoch = i64::try_from(wet)?;
                let bait: i64 = sqlx::query_scalar(
                    "SELECT quantity FROM game_item_instances WHERE definition_production_key=$1",
                ).bind(WORM).fetch_one(&h.pool).await?;
                assert_eq!(bait, 3, "a retired reset cannot debit bait");
                seed_epoch(&h, world, wet, &map_revision).await?;
            }
            let mut wrong_member = request.clone();
            wrong_member.gathering.as_mut().ok_or("cast")?.mutation.placement[39] = 63;
            assert_eq!(craft(wrong_member).await?, Some(UseDisposition::StaleState));
            assert_eq!(craft(request.clone()).await?, Some(UseDisposition::Committed));
            assert_eq!(craft(request).await?, Some(UseDisposition::Committed));
        }
        for (query, expected) in [
            ("SELECT count(*) FROM game_item_craft_records", 2),
            ("SELECT count(*) FROM game_terrain_tool_receipts", 2),
            ("SELECT quantity FROM game_item_instances WHERE definition_production_key='oteryn:item.tibia.i3492'", 1),
            ("SELECT quantity FROM game_item_instances WHERE definition_production_key='oteryn:item.tibia.i13992'", 1),
            ("SELECT count(*) FROM game_character_quest_receipts WHERE completes", 1),
        ] {
            assert_eq!(sqlx::query_scalar::<_, i64>(query).fetch_one(&h.pool).await?, expected, "{query}");
        }
        let copy = h.root.read_character_quest_state(&authority, fence.character_id).await.map_err(debug)?;
        assert_eq!(copy.tracks().get(RIVER.track), Some(&1));
        let grants: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_account_achievement_grant_requests
             WHERE achievement_key=$1 AND source_kind='world_change_fishing'",
        ).bind(RIVER.achievement).fetch_one(&h.pool).await?;
        assert_eq!(grants, 1);
        drop(permit);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}

async fn seed_epoch(h: &Harness, world: crate::foundation::WorldId, epoch: u64, map_revision: &str) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month) VALUES(encode($1,'hex')::uuid,$2::text::numeric,$3,$4,$3,$3,$3,'TIBIA_SERVER_SAVE_BERLIN_06',1,make_timestamptz(2031,1,2,12,0,0,'UTC'),'2031-01')")
        .bind(world.as_bytes().as_slice()).bind(epoch.to_string()).bind([7_u8; 32].as_slice()).bind(map_revision).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,$2::text::numeric) ON CONFLICT(world_id) DO UPDATE SET reset_epoch=excluded.reset_epoch")
        .bind(world.as_bytes().as_slice()).bind(epoch.to_string()).execute(&mut *tx).await?;
    // Only a new reset installs the variant recipes that own the river water.
    crate::durability::world_event::changes::finalize_reset_for_test(&mut tx, world, epoch).await?;
    tx.commit().await?;
    let day = h.root.world_changes(world, epoch).await?;
    assert!(day.is_some());
    Ok(())
}

#[test]
fn a_new_reset_gives_the_drain_one_daily_state() -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| drain_scenario().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "drain reset scenario panicked")??;
    Ok(())
}

fn drain_scenario() -> TestResult {
    run(async |admin| {
        let h =
            Harness::create_with_admission_seed(admin, "drain_daily_state", true, false).await?;
        super::reset();
        prepare_current_session(&h).await?;
        let world = Dependencies::new()?.admitted.world_id;
        let drawn = |epoch| {
            oteryn_gameplay_world_change::recipes::Selected::roll(world.as_bytes(), epoch)
                .is_ok_and(|day| day.active().any(|(d, _)| d.key == "down_the_drain"))
        };
        let rolled = |epoch| {
            crate::durability::world_event::changes::roll(world, epoch, 0)
                .ok()
                .and_then(|day| day.down_the_drain)
        };
        // Days on which the two draws disagree, one in each direction.
        let mut epochs = Vec::new();
        for want in [true, false] {
            let epoch = (1..500)
                .find(|epoch| drawn(*epoch) == want && rolled(*epoch) == Some(!want))
                .ok_or("disagreeing epoch")?;
            epochs.push((epoch, want));
        }
        epochs.sort_unstable();
        let map_revision = format!("sha256:{}", "a7".repeat(32));
        for (epoch, want) in epochs {
            seed_epoch(&h, world, epoch, &map_revision).await?;
            let day = h
                .root
                .world_changes(world, epoch)
                .await?
                .ok_or("stored day")?;
            assert_eq!(day.down_the_drain, Some(want));
        }
        h.cleanup().await
    })
}
