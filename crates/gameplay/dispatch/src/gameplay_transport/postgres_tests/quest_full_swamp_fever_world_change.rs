//! Only the five-pouch hand-in completes the daily quest. Personal exchanges
//! and epidemic donations have independent receipts.
use super::classic_quests_fixtures::{install_positions, talk, talk_expecting};
use super::fixture::{Harness, debug, id, run};
use super::quest_collect_owed_fixtures::move_item;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::content::native_gameplay::test_support::activated_with_loot_tables;
use crate::foundation::{ChannelContentPin, WorldId};
use crate::gameplay_transport::item_move::{LoopMoveResult, LoopTarget};
use crate::gameplay_transport::{
    connection::FreshAdmissionAuthority,
    item_view::{ItemKey, ItemViewContinuity, SessionItemView},
};
use oteryn_gameplay_quests::quest::{
    authored_bindings::{Occurrence, Trigger},
    loader::load_embedded_quest_state,
    reward_callbacks,
    world_callbacks::{self, Offering, Position},
};
use oteryn_protocol_oteryn::item_look::ItemLookResult;
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;
use std::{sync::Arc, time::Instant};

const NAME: &str = "swamp_fever_collection";

#[test]
fn collect_then_exchange_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result =
        super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(NAME, 256 << 20, || {
            run(play)
        });
    eprintln!(
        "POSTGRES_CASE_COMPLETED {NAME} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

async fn carried(h: &Harness, item: &str) -> TestResult<i64> {
    Ok(sqlx::query_scalar("SELECT coalesce(sum(i.quantity),0)::bigint FROM game_item_container_entries e JOIN game_item_instances i USING(item_instance_id) WHERE i.definition_production_key=$1 AND i.lifecycle=1")
        .bind(item).fetch_one(&h.pool).await?)
}

async fn play(admin: String) -> TestResult {
    let loaded = load_embedded_quest_state("content-1").map_err(debug)?;
    let catalogue = loaded.catalogue();
    let binding = catalogue
        .authored_bindings()
        .ok_or("authored bindings")?
        .quests
        .iter()
        .find(|q| q.quest == "oteryn:quest.swamp_fever_world_change")
        .ok_or("Swamp Fever")?;
    let Occurrence::ServerSave { restart, .. } =
        binding.occurrence.as_ref().ok_or("save opening")?;
    let stage = binding
        .stages
        .iter()
        .find(|s| s.key == "s2")
        .ok_or("collection stage")?;
    let Trigger::Collect { collection } = &stage.trigger else {
        return Err("collection trigger".into());
    };
    let [pouches] = collection.items.as_slice() else {
        return Err("medicine pouches".into());
    };
    let callbacks = reward_callbacks::load()?;
    let trade = callbacks
        .iter()
        .find(|r| {
            r.npc == restart.npc
                && r.give.is_some()
                && r.take.iter().any(|t| t.item == pouches.item)
        })
        .ok_or("personal exchange")?;
    let bag = trade.give.as_ref().ok_or("belongings")?;
    assert_eq!(bag.item, "oteryn:item.tibia.i12413");
    let donation = callbacks
        .iter()
        .find(|row| row.quest == binding.quest && row.world_contribution.is_some())
        .ok_or("epidemic donation")?;
    let change = donation
        .world_contribution
        .as_deref()
        .ok_or("world change")?;
    let rule = oteryn_gameplay_world_change::owner::contribution_rule(change)
        .ok_or("medicine contribution rule")?;
    assert_eq!(rule.item, pouches.item);
    let h = Harness::create_with_admission_seed(admin, NAME, true, false).await?;
    prepare_current_session(&h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let placement =
        super::npc_placement_fixtures::published(&restart.npc)?.ok_or("Ottokar placement")?;
    let cell = &placement["cell"];
    let ottokar = Position {
        x: u16::try_from(cell["x"].as_u64().ok_or("placement x")?)?,
        y: u16::try_from(cell["y"].as_u64().ok_or("placement y")?)?,
        floor: -i8::try_from(cell["floor"].as_u64().ok_or("placement floor")?)?,
    };
    let start = Position {
        x: ottokar.x.checked_sub(1).ok_or("Ottokar approach x")?,
        ..ottokar
    };
    let world = WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, pin) = activated_with_loot_tables(world, None);
    let room = crate::content::qualify_native_entry_room(world).map_err(debug)?;
    let geometry = world_callbacks::load()?
        .into_iter()
        .find(|callback| callback.key.ends_with("behemoth"))
        .ok_or("bundle geometry seed")?;
    let bundle = super::quest_world_callbacks_fixtures::world(&geometry, start)?;
    let cells = bundle
        .movement_cells(room.movement_cells())
        .map_err(debug)?;
    let channel_pin = ChannelContentPin::from_activation(
        world,
        pin.activation_sequence(),
        pin.identity().server_artifact_digest(),
        pin.identity().client_artifact_digest(),
        pin.frame_binding().digest(),
        bundle.map_revision_digest(),
        (
            i32::from(start.x),
            i32::from(start.y),
            -i16::from(start.floor),
        ),
    );
    let deps = Dependencies::with_content(
        channel_pin,
        room,
        crate::spell::cast::v1_spell_book().map_err(debug)?,
    )?;

    let mut owner = deps.owner(&h, &authority);
    owner.active_generation = controller.active();
    owner.movement_cells = (&cells).into();
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(owner.world_id.as_bytes().as_slice())
        .bind(owner.channel_id.as_bytes().as_slice())
        .execute(&h.pool)
        .await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3::numeric,NULL,$4,$5,$6)")
        .bind(owner.world_id.as_bytes().as_slice())
        .bind(owner.channel_id.as_bytes().as_slice())
        .bind(i64::try_from(pin.activation_sequence())?)
        .bind(pin.identity().server_artifact_digest().as_slice())
        .bind(pin.identity().client_artifact_digest().as_slice())
        .bind(pin.frame_binding().digest().as_slice())
        .execute(&h.pool)
        .await?;

    owner.quest_catalogue = Some(Arc::new(catalogue.clone()));
    let mut admitted = deps.admitted;
    let epoch = 1_i64;
    sqlx::query(
                "INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month)
                 VALUES(encode($1,'hex')::uuid,$2,$3,'map-1',$3,$3,$3,'TIBIA_SERVER_SAVE_BERLIN_06',1,'2031-06-13T12:00:00Z','2031-06')",
            )
            .bind(owner.world_id.as_bytes().as_slice())
            .bind(epoch)
            .bind([7_u8; 32].as_slice())
            .execute(&h.pool)
            .await?;
    sqlx::query(
                "INSERT INTO game_world_event_epochs(world_id,reset_epoch,active,announcement,seasonal_calendar_revision,seasonal_event_keys)
                 VALUES(encode($1,'hex')::uuid,$2,false,'',1,'{}')",
            )
            .bind(owner.world_id.as_bytes().as_slice())
            .bind(epoch)
            .execute(&h.pool)
            .await?;
    sqlx::query("INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,1)")
        .bind(owner.world_id.as_bytes().as_slice())
        .execute(&h.pool)
        .await?;

    owner.reset_epoch = u64::try_from(epoch)?;
    let day = h
        .root
        .world_changes(world, owner.reset_epoch)
        .await?
        .ok_or("outbreak day")?;
    assert!(oteryn_gameplay_world_change::owner::is_active(&day, change));
    super::w11_journey_session::prepare(&deps, &owner, &mut admitted).await?;
    super::item_look_fixtures::seed_main_backpack(&h, &[]).await?;
    let [npc] = install_positions(&owner, &admitted, [restart.npc.as_str()], [ottokar]).await?;
    let progress = || async {
        sqlx::query_as::<_, (String, bool)>(
            "SELECT transition_key,completes FROM game_character_event_quest_progress
             WHERE quest_key=$1 AND reset_epoch=$2 ORDER BY committed_character_revision LIMIT 4",
        )
        .bind(&binding.quest)
        .bind(epoch)
        .fetch_all(&h.pool)
        .await
    };
    talk(&mut owner, &admitted, npc, 8001, "hi").await?;
    let reply = talk(&mut owner, &admitted, npc, 8002, &restart.keywords[0]).await?;
    assert_eq!(reply, restart.reply);
    let opening = (restart.key.clone(), false);
    assert_eq!(progress().await?, std::slice::from_ref(&opening));
    talk(&mut owner, &admitted, npc, 8003, "medicine").await?;
    talk_expecting(
        &mut owner,
        &admitted,
        npc,
        8004,
        "yes",
        NpcIntentDisposition::Rejected,
    )
    .await?;
    assert_eq!(carried(&h, &bag.item).await?, 0);

    // Prepare loose troll loot at the player's feet. Both pickups go through dispatch.
    let fence = admitted.item_fence.ok_or("item fence")?;
    for (seed, count) in [(8010, pouches.count - 1), (8020, 1)] {
        let loot = Offering {
            position: start,
            item: pouches.item.clone(),
            count,
        };
        super::quest_world_callbacks_fixtures::offering(&owner, fence, &loot, seed).await?;
        let item: Vec<u8> = sqlx::query_scalar(
            "SELECT uuid_send(i.item_instance_id) FROM game_item_ground_locations g
             JOIN game_item_instances i USING(item_instance_id)
             WHERE i.definition_production_key=$1 AND i.lifecycle=1 LIMIT 1",
        )
        .bind(&pouches.item)
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(
            move_item(
                &owner,
                deps.actor,
                fence,
                seed,
                item.as_slice().try_into()?,
                LoopTarget::MainBackpack
            )
            .await,
            LoopMoveResult::Committed
        );
        if seed == 8010 {
            assert_eq!(carried(&h, &pouches.item).await?, i64::from(count));
            assert_eq!(progress().await?, std::slice::from_ref(&opening));
        }
    }
    let collected = [opening, (collection.key.clone(), false)];
    assert_eq!(progress().await?, collected);
    assert_eq!(carried(&h, &pouches.item).await?, i64::from(pouches.count));
    assert_eq!(carried(&h, &bag.item).await?, 0);

    talk(&mut owner, &admitted, npc, 8030, "medicine").await?;
    assert_eq!(
        talk(&mut owner, &admitted, npc, 8031, "yes").await?,
        trade.reply
    );
    for replay in [false, true] {
        if replay {
            talk(&mut owner, &admitted, npc, 8030, "medicine").await?;
            talk(&mut owner, &admitted, npc, 8031, "yes").await?;
        }
        assert_eq!(
            carried(&h, &pouches.item).await?,
            i64::from(pouches.count - trade.take[0].count)
        );
        assert_eq!(carried(&h, &bag.item).await?, i64::from(bag.count));
        let credit: i64 = sqlx::query_scalar(
            "SELECT progress FROM game_character_achievement_progress WHERE achievement_key=$1",
        )
        .bind(&trade.achievement_progress[0].key)
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(credit, 1);
        assert_eq!(progress().await?, collected);
    }
    // The remaining pouches can fund the world change, without a second bag
    // or an event completion. A fresh personal request now has no payment.
    let remaining = pouches.count - trade.take[0].count;
    for n in 0..remaining / donation.take[0].count {
        let command = 8040 + 2 * u64::from(n);
        talk(&mut owner, &admitted, npc, command, "donate medicine").await?;
        assert_eq!(
            talk(&mut owner, &admitted, npc, command + 1, "yes").await?,
            donation.reply
        );
    }
    assert_eq!(carried(&h, &pouches.item).await?, 0);
    let donated: String = sqlx::query_scalar(
        "SELECT tally::text FROM game_world_change_tallies
         WHERE world_id=encode($1,'hex')::uuid AND reset_epoch=$2 AND resource=$3",
    )
    .bind(world.as_bytes().as_slice())
    .bind(epoch)
    .bind(rule.resource.key())
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(donated, remaining.to_string());
    talk(&mut owner, &admitted, npc, 8100, "medicine").await?;
    talk_expecting(
        &mut owner,
        &admitted,
        npc,
        8101,
        "yes",
        NpcIntentDisposition::Rejected,
    )
    .await?;
    assert_eq!(carried(&h, &bag.item).await?, i64::from(bag.count));
    assert_eq!(progress().await?, collected);
    let session = admitted.game_session_id;
    // The chosen recipe calls for inspection, with no guaranteed rare roll.
    let bytes:Vec<u8>=sqlx::query_scalar("SELECT uuid_send(item_instance_id) FROM game_item_instances WHERE definition_production_key=$1 AND lifecycle=1").bind(&bag.item).fetch_one(&h.pool).await?;
    let key = ItemKey::Instance(bytes.try_into().map_err(|_| "bag UUID")?);
    let inventory = owner
        .observe_character_inventory(deps.actor, session)
        .await
        .ok_or("inventory")?;
    let mut views = SessionItemView::resume(ItemViewContinuity::default());
    views.snapshot(inventory, None).map_err(debug)?;
    let handle = views.table().handle(&key).ok_or("bag handle")?;
    let ItemLookResult::Text(text) = owner
        .look_item(deps.actor, session, Some(fence), &views, handle)
        .await
        .result
    else {
        return Err("bag inspection refused".into());
    };
    assert!(
        text.to_lowercase().contains("belongings of a deceased"),
        "{text}"
    );

    assert_eq!(carried(&h, &bag.item).await?, i64::from(bag.count));
    assert_eq!(progress().await?, collected);
    // Replace the pouches spent on the two independent services. Collection
    // has already been credited, but completion still requires actual custody.
    let finish = binding
        .stages
        .iter()
        .find(|s| s.completes)
        .ok_or("daily hand-in")?;
    let Trigger::NpcDialogue { callback, .. } = &finish.trigger else {
        return Err("expected Ottokar hand-in".into());
    };
    assert_eq!(callback.give.as_ref(), Some(bag));
    assert_eq!(callback.take.len(), 1);
    assert_eq!(callback.take[0].item, pouches.item);
    assert_eq!(callback.take[0].count, pouches.count);
    let keyword = callback.keywords.first().ok_or("hand-in keyword")?;
    talk(&mut owner, &admitted, npc, 8110, "hi").await?;
    talk_expecting(
        &mut owner,
        &admitted,
        npc,
        8111,
        keyword,
        NpcIntentDisposition::Rejected,
    )
    .await?;
    assert_eq!(progress().await?, collected);
    let batch = Offering {
        position: start,
        item: pouches.item.clone(),
        count: pouches.count,
    };
    super::quest_world_callbacks_fixtures::input_item(&owner, fence, &batch, 8112, true).await?;
    assert_eq!(
        talk(&mut owner, &admitted, npc, 8113, keyword).await?,
        callback.reply
    );
    let mut completed = collected.to_vec();
    completed.push((callback.key.clone(), true));
    assert_eq!(progress().await?, completed);
    assert_eq!(carried(&h, &pouches.item).await?, 0);
    assert_eq!(carried(&h, &bag.item).await?, 2 * i64::from(bag.count));
    let credit: i64 = sqlx::query_scalar(
        "SELECT progress FROM game_character_achievement_progress WHERE achievement_key=$1",
    )
    .bind(&trade.achievement_progress[0].key)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(
        credit, 1,
        "the daily hand-in is not a second personal exchange"
    );
    drop(seal);
    h.cleanup().await
}
