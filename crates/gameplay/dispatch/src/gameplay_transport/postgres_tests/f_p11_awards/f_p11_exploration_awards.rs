//! Full Hrodmir discovery should award its account achievement.
use super::super::cyclopedia_fixtures::support;
use super::super::fixture::{Harness, debug, id};
use super::super::kill_reward_e2e_fixtures::scenario_thread;
use super::super::{Dependencies, TestResult, prepare_current_session};
use crate::domain::cyclopedia::BasicArea;
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::{ChannelContentPin, ChannelRuntimeV1, NodeId};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority};
use crate::gameplay_transport::guild_intent::GuildReply;
use crate::map::overlay::TilePos;
use oteryn_protocol_oteryn::cyclopedia::{
    CAPABILITY_CYCLOPEDIA_MAP_V1, COMMAND_TYPE_CYCLOPEDIA_INTENT, decode_result,
};

#[test]
fn f_p11_last_hrodmir_discovery_awards_race_to_the_pole() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run_async(async |admin| {
        super::super::reset();
        let h =
            Harness::create_with_admission_seed(admin, "p11_hrodmir_award", true, false).await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let mut deps = Dependencies::new()?;
        let (controller, activation_pin) =
            super::super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                deps.admitted.world_id,
                "content-1",
            )?;
        let generation = controller.active().ok_or("active generation")?;
        let minimum = TilePos {
            x: 32325,
            y: 30990,
            floor: -7,
        };
        let maximum = TilePos {
            x: 32395,
            y: 31090,
            floor: -7,
        };
        let native = generation
            .native_gameplay()
            .ok_or("native Hrodmir content")?;
        let probe = super::super::source_world_crop::compiled_region(
            minimum,
            maximum,
            TilePos {
                x: 32366,
                y: 31058,
                floor: -7,
            },
            native,
        )?;
        let area = 23;
        let subarea = 109;
        let entry = probe
            .base()
            .subareas
            .runs
            .iter()
            .find(|run| run.subarea == subarea && run.begin < run.end)
            .map(|run| TilePos {
                x: run.begin,
                y: run.y,
                floor: run.floor,
            })
            .ok_or("walkable Nibelor mask")?;
        let world =
            super::super::source_world_crop::compiled_region(minimum, maximum, entry, native)?;
        let cells = world
            .movement_cells(deps.room.movement_cells())
            .map_err(debug)?;
        let table = &world.base().subareas;
        assert_eq!(
            table.resolve(entry.x, entry.y, entry.floor),
            Some((area, subarea))
        );
        support::seed(&h, world.base().digest()).await?;
        let mut subareas = serde_json::Map::new();
        for region in table
            .areas
            .iter()
            .filter(|entry| entry.parent == Some(area))
        {
            let progress = if region.id == subarea {
                let mut points =
                    vec![serde_json::json!({"x":entry.x,"y":entry.y,"floor":entry.floor})];
                for run in table.runs.iter().filter(|run| run.subarea == subarea) {
                    for x in run.begin..run.end {
                        let point = serde_json::json!({"x":x,"y":run.y,"floor":run.floor});
                        if points.len() < 7 && !points.contains(&point) {
                            points.push(point);
                        }
                    }
                }
                assert_eq!(points.len(), 7);
                points.rotate_left(1);
                serde_json::json!({"discovered":false,"exploration":{"points":points,"found":63}})
            } else {
                serde_json::json!({"discovered":true,"exploration":null})
            };
            subareas.insert(region.id.to_string(), progress);
        }
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            "INSERT INTO game_character_cyclopedia(character_id,bundle_digest,catalogue_digest,progress,occurrence)
             VALUES(encode($1,'hex')::uuid,$2,$3,$4,encode($5,'hex')::uuid)"
        ).bind(id(41).as_slice()).bind(world.base().digest().as_slice())
            .bind(BasicArea::content_digest().as_slice())
            .bind(serde_json::json!({"legacy":{"discovered":false,"exploration":null},"subareas":subareas}))
            .bind(id(87).as_slice()).execute(&mut *tx).await?;
        tx.commit().await?;
        let pin = ChannelContentPin::from_activation(
            deps.admitted.world_id,
            1,
            generation.identity().server_artifact_digest(),
            generation.identity().client_artifact_digest(),
            activation_pin.frame_binding().digest(),
            world.map_revision_digest(),
            (
                i32::from(entry.x),
                i32::from(entry.y),
                -i16::from(entry.floor),
            ),
        );
        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            deps.admitted.world_id,
            deps.admitted.channel_id,
            NodeId::decode(&id(1)).map_err(debug)?,
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            4,
            pin,
        )
        .map_err(debug)?;
        let reserve = runtime
            .reserve_fresh_session(deps.admitted.game_session_id)
            .map_err(debug)?;
        deps.actor = runtime.commit_fresh_session(reserve).map_err(debug)?;
        runtime
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        deps.runtime = tokio::sync::Mutex::new(runtime);
        let mut owner = deps.owner(&h, &authority);
        owner.movement_cells = (&cells).into();
        owner.active_generation = Some(generation);
        deps.initialize(&owner).await;
        let (current, _) = FreshAdmissionStore::from_root(h.root.clone())
            .current_session_at(deps.admitted.game_session_id)
            .await?;
        let mut admitted = deps.admitted;
        admitted.runtime_actor = Some(deps.actor);
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
        let offered = crate::gameplay_transport::cyclopedia::offered(
            owner.offered_capabilities(),
            owner.cyclopedia_available(),
        );
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(&offered, &[CAPABILITY_CYCLOPEDIA_MAP_V1])
                .ok_or("map offer")?;
        let mut find = vec![3];
        find.extend(1_u32.to_le_bytes());
        find.extend(0_u32.to_le_bytes());
        let GuildReply::Payload(reply) = owner
            .cyclopedia_command(admitted, 1, COMMAND_TYPE_CYCLOPEDIA_INTENT, &find)
            .await
        else {
            return Err("Cyclopedia last POI was refused".into());
        };
        let found = decode_result(&reply).map_err(debug)?;
        assert_eq!((found.code, found.found, found.area_percent), (0, 7, 100));
        // TibiaWiki Measuring Tibia Quest/Spoiler, Hrodmir awards Race to the Pole.
        let awards: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_account_achievements
             WHERE achievement_key='oteryn:achievement/race_to_the_pole'",
        )
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(awards, 1, "100% Hrodmir must award Race to the Pole");
        drop(authority);
        drop(seal);
        h.cleanup().await?;
        eprintln!("POSTGRES_CASE_COMPLETED f_p11_last_hrodmir_discovery_awards_race_to_the_pole");
        Ok(())
    })
}
