//! Play the published Roshamuul milestones, then claim the outfit and both addons.
//! The world has already defeated Gaz'haragoth and passed its next server save.
//! Only Premium, off-route purchases and travel between distant sites are prepared.
use super::classic_quest_native_fixtures::{use_object, use_tool};
use super::classic_quests_fixtures::{install_positions, progress};
use super::fixture::{Harness, debug, id, run};
use super::qengine_kill_stories_fixtures::move_actor;
use super::qengine_outfit_stories_fixtures::quantity;
use super::qengine_rewards_fixtures::{counts, wire_reward};
use super::quest_world_callbacks_fixtures::{local, world_cells};
use super::{
    AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult, prepare_current_session,
};
use crate::content::{NativeEntryStart, channel_content_pin::ChannelContentPin};
use crate::foundation::{ChannelRuntimeV1, NodeId};
use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority};
use oteryn_gameplay_quests::quest::{
    loader, reward_callbacks,
    world_callbacks::{self, Position, Trigger},
};
use oteryn_protocol_oteryn::world_object::{
    MapUseTarget, UseIntent, UseTarget, encode_item_use_intent,
};
use oteryn_protocol_oteryn::{
    npc_service::NpcIntentDisposition, world_object::UseDisposition, world_spatial::StepDirection,
};
use std::{num::NonZeroU64, time::Instant};

const NAME: &str = "dream_warden_outfits_journey";

#[test]
fn dream_warden_outfits_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result =
        super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(NAME, 256 << 20, journey);
    eprintln!(
        "POSTGRES_CASE_COMPLETED {NAME} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

fn npc_position(key: &str) -> TestResult<Position> {
    let row = super::npc_placement_fixtures::published(key)?.ok_or("NPC placement")?;
    let mut position: Position = serde_json::from_value(row["cell"].clone())?;
    position.floor = -position.floor;
    Ok(position)
}

fn beside(at: Position) -> Position {
    Position { x: at.x - 1, ..at }
}

fn journey() -> TestResult {
    let catalog = std::sync::Arc::new(
        loader::load_embedded_quest_state("content-1")
            .map_err(debug)?
            .catalogue()
            .clone(),
    );
    let world_rows = world_callbacks::load_for(&catalog)?;
    let rewards = reward_callbacks::load_for(&catalog)?;
    let reward = |name: &str| {
        rewards
            .iter()
            .find(|r| r.key == format!("oteryn:quest-reward/{name}"))
            .ok_or_else(|| format!("reward {name}"))
    };
    let base = reward("q115-dream-warden-base")?;
    let mask = reward("l8-dream-warden-mask")?;
    let claw = reward("l8-dream-warden-claw")?;
    let tea = reward("q115-private-investigator")?;
    let ancient = reward("q115-ancient-dreams")?;
    let waters = reward("q115-waters-of-life")?;
    let mend = reward("q115-mend-broken-dreams")?;
    let keys = [tea.npc.as_str(), mend.npc.as_str(), base.npc.as_str()];
    let [morax, butterfly, eruaran] = keys.map(npc_position);
    let places = [morax?, butterfly?, eruaran?];
    let missions = [
        (
            tea,
            0,
            &["tea-cup", "tea-leaves", "tea-spoon", "spring-water"][..],
        ),
        (ancient, 0, &["trace-1", "trace-2", "trace-3"][..]),
        (waters, 0, &["cistern-entrance", "cistern-exit"][..]),
        (mend, 1, &["face-1", "face-2", "face-3"][..]),
    ];
    let site = |name: &str| {
        world_rows
            .iter()
            .find(|r| r.key == format!("oteryn:quest-callback/authored-q115-{name}"))
            .ok_or_else(|| format!("site {name}"))
    };
    let native_site = |name: &str| {
        let row = world_rows
            .iter()
            .find(|r| r.key == format!("oteryn:quest-callback/roshamuul-{name}"))
            .ok_or_else(|| format!("site {name}"))?;
        let target = row.selector.native.as_ref().ok_or("native site")?;
        Ok::<_, String>((row, target))
    };
    let first = site("tea-cup")?;
    let trigger = first.selector.position.ok_or("cup position")?;
    let mut cells = Vec::new();
    let mut objects = Vec::new();
    let mut purchases = Vec::new();
    for at in places {
        cells.extend([at, beside(at)]);
    }
    for (_, _, sites) in missions {
        for name in sites {
            let row = site(name)?;
            let at = row.selector.position.ok_or("site position")?;
            cells.extend([at, beside(at)]);
            if at != trigger
                && let Some(appearance) = row.selector.appearance
            {
                objects.push((at, appearance));
            }
            if let Some(tool) = &row.item_on_target
                && !tool.reusable
            {
                purchases.push((tool.item.as_str(), i64::from(tool.count)));
            }
        }
    }
    // Retain the intervening map layers below each native use target.
    for (name, layers) in [
        ("morax-pillow", &[19959, 19958][..]),
        ("stony-pond", &[19867][..]),
        ("pond-chest", &[][..]),
    ] {
        let (_, target) = native_site(name)?;
        let at = target.position;
        cells.extend([at, beside(at)]);
        assert_eq!(usize::from(target.ordinal), layers.len() + 1);
        objects.extend(layers.iter().map(|&appearance| (at, appearance)));
        objects.push((at, target.appearance));
    }
    // Keep a spare claw so a replay cannot fail merely for lack of an item.
    for exchange in [mask, claw, claw] {
        let [item] = exchange.take.as_slice() else {
            return Err("addon cost".into());
        };
        purchases.push((item.item.as_str(), i64::from(item.count)));
    }
    let world = world_cells(
        first,
        trigger,
        first.selector.appearance.ok_or("cup pottery")?,
        1,
        &objects,
        &[],
        None,
        &cells,
    )?;
    run(async |admin| {
        let h = Harness::create_quest_reward(admin, NAME, true).await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let mut deps = Dependencies::new()?;
        let (controller, activation) =
            super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                deps.admitted.world_id,
                "content-1",
            )?;
        let generation = controller.active().ok_or("generation")?;
        let room = activation.qualified_room();
        let cells = world.movement_cells(room.movement_cells()).map_err(debug)?;
        let origin = local(beside(places[2]));
        let map_revision = world.map_revision_digest();
        let frame = activation.frame_binding().digest();
        deps.combat_room = Some(
            room.bundle_view(
                cells.clone(),
                frame,
                map_revision,
                NativeEntryStart {
                    x: origin.x,
                    y: origin.y,
                    floor: origin.floor,
                },
            )
            .ok_or("bundle room")?,
        );
        let pin = ChannelContentPin::from_activation(
            deps.admitted.world_id,
            1,
            generation.identity().server_artifact_digest(),
            generation.identity().client_artifact_digest(),
            frame,
            map_revision,
            (origin.x, origin.y, origin.floor),
        );
        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            deps.admitted.world_id,
            deps.admitted.channel_id,
            NodeId::decode(&id(1)).map_err(debug)?,
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            1 + places.len(),
            pin,
        )
        .map_err(debug)?;
        let session = deps.admitted.game_session_id;
        let reservation = runtime.reserve_fresh_session(session).map_err(debug)?;
        deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .initialize_pinned_test_position(deps.actor, origin)
            .map_err(debug)?;
        deps.runtime = tokio::sync::Mutex::new(runtime);
        let mut admitted = deps.admitted;
        admitted.runtime_actor = Some(deps.actor);
        admitted.first_entry = FirstEntryOutcome::Positioned;
        let premium = super::qengine_endgame_stories_fixtures::current_premium(&h).await?;
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = Some(generation);
        owner.movement_cells = (&cells).into();
        owner.quest_catalogue = Some(catalog);
        owner.premium_coordinator = Some(&premium);
        owner.admit_premium(id(40), session);
        let fence = owner
            .current_quest_fence(session)
            .await
            .map_err(debug)?
            .ok_or("fence")?;
        admitted.item_fence = Some(fence.item_fence());
        super::item_look_fixtures::seed_main_backpack(&h, &purchases).await?;
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1) ON CONFLICT(character_id) DO NOTHING").bind(fence.character_id.as_bytes().as_slice()).execute(&h.pool).await?;
        owner.admit_progression_session(&mut admitted).await;
        owner.admit_quest_session(&admitted).await;
        // A World-admitted callback commits only against the channel's recorded activation
        // (quest_world_callback.rs `context_facts_are_current`).
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice())
            .bind(generation.identity().server_artifact_digest().as_slice())
            .bind(generation.identity().client_artifact_digest().as_slice())
            .bind(frame.as_slice()).execute(&h.pool).await?;
        deps.initialize(&owner).await;
        let raid = &base
            .requires_raid_reset
            .as_ref()
            .ok_or("opening raid")?
            .raid_key;
        for epoch in [1, 2] {
            world_reset(&h, &owner, raid, epoch).await?;
        }
        // The use evidence names the World day the holder serves.
        owner.reset_epoch = 2;
        // Tea preparation needs carried-item and world targets as well as outfit grants.
        let offered = crate::gameplay_transport::appearance_change::offer::offered(
            owner.offered_capabilities(),
            owner.appearance_available(),
        );
        admitted.continuity.selected_capabilities =
            crate::gameplay_transport::capabilities::SelectedCapabilities::select(
                &offered,
                &[3, 4, 6, 11, 15, 18, 25],
            )
            .ok_or("capabilities")?;
        assert!(owner.track_restored(
            session,
            deps.actor,
            &crate::gameplay_transport::last_position::AdmissionPosition::FirstLogin,
            fence
        ));
        let npcs = install_positions(&owner, &admitted, keys, places).await?;
        let before = counts(&h).await?;
        wire_reward(&mut owner, &mut admitted, npcs[2], base, false).await?;
        assert_eq!(counts(&h).await?, before, "premature base");
        assert_eq!(
            progress(&owner, &admitted, &authority, &base.storage[0].track).await?,
            0
        );
        for (mission, npc, sites) in missions {
            for name in sites {
                if *name == "spring-water" {
                    let blend = reward("q115-blend")?;
                    let leaves = blend.carried_item.as_deref().ok_or("leaves")?;
                    let cup = blend.carried_target.as_deref().ok_or("cup")?;
                    craft(&mut owner, &mut admitted, leaves, cup).await?;
                    assert_eq!(quantity(&h, leaves).await?, 0);
                    assert_eq!(quantity(&h, cup).await?, 0);
                    assert_eq!(
                        quantity(&h, &blend.give.as_ref().ok_or("blend")?.item).await?,
                        1
                    );
                    assert_eq!(
                        progress(&owner, &admitted, &authority, &blend.storage[0].track).await?,
                        1
                    );
                }
                let row = site(name)?;
                let at = row.selector.position.ok_or("site")?;
                move_actor(&owner, deps.actor, local(beside(at))).await?;
                if row.trigger == Trigger::StepIn {
                    super::annihilator_route_fixtures::step(
                        &mut owner,
                        &mut admitted,
                        StepDirection::East,
                    )
                    .await?;
                } else if let Some(tool) = &row.item_on_target {
                    let item = tool
                        .item
                        .strip_prefix("oteryn:item.tibia.i")
                        .ok_or("broken dream")?
                        .parse()?;
                    let before = quantity(&h, &tool.item).await?;
                    tokio::time::sleep(
                        crate::gameplay_transport::map_door::WORLD_USE_WITH_COOLDOWN,
                    )
                    .await;
                    assert_eq!(
                        use_tool(&mut owner, &mut admitted, item, at, 1, 0).await?,
                        UseDisposition::Committed,
                        "{name}"
                    );
                    assert_eq!(
                        quantity(&h, &tool.item).await?,
                        before
                            - if tool.reusable {
                                0
                            } else {
                                i64::from(tool.count)
                            }
                    );
                } else {
                    let gift = row.item_reward.as_ref().ok_or("site reward")?;
                    let before = quantity(&h, &gift.item).await?;
                    assert_eq!(
                        use_object(&mut owner, &mut admitted, at, 1).await?,
                        UseDisposition::Committed,
                        "{name}"
                    );
                    assert_eq!(
                        quantity(&h, &gift.item).await?,
                        before + i64::from(gift.count)
                    );
                }
                assert_eq!(
                    progress(&owner, &admitted, &authority, &row.storage[0].track).await?,
                    1,
                    "{name}"
                );
            }
            if mission.key == tea.key {
                let stir = reward("q115-stir")?;
                let spoon = stir.carried_item.as_deref().ok_or("spoon")?;
                let cup = stir.carried_target.as_deref().ok_or("filled cup")?;
                craft(&mut owner, &mut admitted, spoon, cup).await?;
                assert_eq!(quantity(&h, spoon).await?, 0);
                assert_eq!(quantity(&h, cup).await?, 1);
                assert_eq!(
                    progress(&owner, &admitted, &authority, &stir.storage[0].track).await?,
                    1
                );
                let (pillow, target) = native_site("morax-pillow")?;
                move_actor(&owner, deps.actor, local(beside(target.position))).await?;
                assert_eq!(
                    use_object(&mut owner, &mut admitted, target.position, target.ordinal).await?,
                    UseDisposition::Committed
                );
                assert_eq!(
                    progress(&owner, &admitted, &authority, &pillow.storage[0].track).await?,
                    1
                );
                assert_eq!(mission.keywords, ["parched"]);
            }
            move_actor(&owner, deps.actor, local(beside(places[npc]))).await?;
            for cost in &mission.take {
                assert_eq!(quantity(&h, &cost.item).await?, i64::from(cost.count));
            }
            let (result, _, _) =
                wire_reward(&mut owner, &mut admitted, npcs[npc], mission, false).await?;
            assert_eq!(result, NpcIntentDisposition::Ok, "{}", mission.key);
            assert_eq!(
                progress(&owner, &admitted, &authority, &mission.storage[0].track).await?,
                1,
                "{}",
                mission.key
            );
            for cost in &mission.take {
                assert_eq!(quantity(&h, &cost.item).await?, 0);
            }
            if mission.key == tea.key || mission.key == ancient.key {
                let gift = mission.give.as_ref().ok_or("mission reward")?;
                assert_eq!(gift.count, 1);
                assert_eq!(quantity(&h, &gift.item).await?, 1);
            }
            if mission.key == mend.key {
                for name in ["stony-pond", "pond-chest"] {
                    let (row, target) = native_site(name)?;
                    move_actor(&owner, deps.actor, local(beside(target.position))).await?;
                    assert_eq!(
                        use_object(&mut owner, &mut admitted, target.position, target.ordinal)
                            .await?,
                        UseDisposition::Committed,
                        "{name}"
                    );
                    assert_eq!(
                        progress(&owner, &admitted, &authority, &row.storage[0].track).await?,
                        1
                    );
                }
                let gift = native_site("pond-chest")?
                    .0
                    .item_reward
                    .as_ref()
                    .ok_or("pond reward")?;
                assert_eq!(gift.count, 2);
                assert_eq!(quantity(&h, &gift.item).await?, 2);
            }
        }
        move_actor(&owner, deps.actor, local(beside(places[2]))).await?;
        let achievement = || async {
            sqlx::query_scalar::<_,i64>("SELECT count(*) FROM game_account_achievements WHERE achievement_key='oteryn:achievement/dream_warden'").fetch_one(&h.pool).await
        };
        let outfit = &base.outfit.as_ref().ok_or("base outfit")?.outfit;
        assert_eq!(outfit, "oteryn:outfit.dream_warden");
        let mut addons = 0;
        for exchange in [base, mask, claw] {
            if exchange.key == mask.key {
                let before = counts(&h).await?;
                wire_reward(&mut owner, &mut admitted, npcs[2], claw, false).await?;
                assert_eq!(counts(&h).await?, before, "claw before mask");
                assert_eq!(
                    progress(&owner, &admitted, &authority, &claw.storage[0].track).await?,
                    0
                );
                assert_eq!(
                    quantity(&h, &claw.take[0].item).await?,
                    2 * i64::from(claw.take[0].count)
                );
            }
            let (result, views, _) =
                wire_reward(&mut owner, &mut admitted, npcs[2], exchange, true).await?;
            assert_eq!(result, NpcIntentDisposition::Ok, "{}", exchange.key);
            assert_eq!(
                progress(&owner, &admitted, &authority, &exchange.storage[0].track).await?,
                1
            );
            let grant = exchange.outfit.as_ref().ok_or("outfit grant")?;
            assert_eq!(grant.outfit, *outfit);
            addons |= grant.addons;
            assert!(views.iter().any(|view| {
                view.outfits
                    .iter()
                    .any(|o| o.key == *outfit && o.permitted_addons == addons)
            }));
            let unlocked: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM game_account_appearance_unlocks WHERE unlock_key=$1",
            )
            .bind(grant.grant_key(grant.addons))
            .fetch_one(&h.pool)
            .await?;
            assert_eq!(unlocked, 1);
            for cost in &exchange.take {
                assert_eq!(
                    quantity(&h, &cost.item).await?,
                    if exchange.key == claw.key {
                        i64::from(cost.count)
                    } else {
                        0
                    }
                );
            }
            assert_eq!(achievement().await?, i64::from(exchange.key == claw.key));
        }
        let before = counts(&h).await?;
        wire_reward(&mut owner, &mut admitted, npcs[2], claw, false).await?;
        assert_eq!(counts(&h).await?, before, "duplicate claw");
        assert_eq!(
            quantity(&h, &claw.take[0].item).await?,
            i64::from(claw.take[0].count)
        );
        assert_eq!(achievement().await?, 1);
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}

// External world history only. All character tracks are earned above.
async fn world_reset(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    key: &str,
    epoch: i64,
) -> TestResult {
    let world = owner.world_id;
    let firing = super::fixture::id(97);
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month)
                 VALUES(encode($1,'hex')::uuid,$2::bigint,$3,'q115-test-map',$3,$3,$3,'TIBIA_SERVER_SAVE_BERLIN_06',1,to_timestamp(0),'1970-01')")
        .bind(world.as_bytes().as_slice()).bind(epoch).bind([7_u8; 32].as_slice())
        .execute(&mut *tx).await?;
    sqlx::query(
        "INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,$2::bigint)
                 ON CONFLICT(world_id) DO UPDATE SET reset_epoch=EXCLUDED.reset_epoch",
    )
    .bind(world.as_bytes().as_slice())
    .bind(epoch)
    .execute(&mut *tx)
    .await?;
    if epoch == 1 {
        sqlx::query("INSERT INTO game_world_raid_schedules VALUES(encode($1,'hex')::uuid,$2,2,1,1,2,60000,0,NULL,false)")
            .bind(world.as_bytes().as_slice()).bind(key).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_world_raid_firings VALUES(encode($1,'hex')::uuid,$2,1,encode($3,'hex')::uuid,1,0,0,$4,2)")
            .bind(world.as_bytes().as_slice()).bind(key).bind(firing.as_slice()).bind([7_u8; 32].as_slice())
            .execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_world_raid_first_defeats VALUES(encode($1,'hex')::uuid,$2,1,encode($3,'hex')::uuid)")
            .bind(world.as_bytes().as_slice()).bind(key).bind(firing.as_slice()).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(())
}
async fn craft(
    o: &mut ComposedFreshAdmission<'_, '_, '_>,
    p: &mut AdmittedSession,
    source: &str,
    target: &str,
) -> TestResult {
    o.clock_origin -= std::time::Duration::from_millis(500);
    let index = o
        .active_generation
        .and_then(|g| g.native_gameplay())
        .and_then(|n| n.item_index())
        .ok_or("item index")?;
    let reference = |key: &str| {
        index
            .definition_ref("Item", key, "definition-r1")
            .ok_or("craft ingredient")
    };
    let intent = UseIntent {
        target: UseTarget::Item(NonZeroU64::MIN),
        use_with: None,
        use_with_map_item: Some(MapUseTarget::Item(NonZeroU64::new(2).ok_or("target")?)),
        use_with_position: None,
    };
    let payload = encode_item_use_intent(&intent).map_err(debug)?;
    let (next, result, _) = super::item_craft_fixtures::exchange_carried(
        o,
        *p,
        p.continuity.next_command_id,
        &payload,
        Some(reference(source)?),
        Some(reference(target)?),
    )
    .await?;
    assert_eq!(result, UseDisposition::Committed, "{source} on {target}");
    *p = next;
    Ok(())
}
