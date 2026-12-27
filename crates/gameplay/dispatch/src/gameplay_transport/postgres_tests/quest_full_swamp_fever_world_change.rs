use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::content::native_gameplay::test_support::activated_with_loot_tables;
use crate::foundation::{ChannelContentPin, WorldId};
use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority};
use oteryn_gameplay_quests::quest::{
    authored_bindings::{Occurrence, Trigger},
    loader::load_embedded_quest_state,
    reward_callbacks,
    world_callbacks::{self, Offering, Position},
};
use std::sync::Arc;

use super::classic_quests_fixtures::{talk, talk_expecting};
use super::quest_collect_owed_fixtures::{gameplay_fence, move_item};
use crate::gameplay_transport::{
    item_move::{LoopMoveResult, LoopTarget},
    item_view::{ItemKey, ItemViewContinuity, SessionItemView},
};
use oteryn_protocol_oteryn::{item_look::ItemLookResult, npc_service::NpcIntentDisposition};
use std::time::Instant;

#[test]
fn swamp_fever_collection_donations_and_belongings() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let started = Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "swamp-fever-journey",
        256 << 20,
        || {
            run(async |admin| {
                let h =
                    Harness::create_with_admission_seed(admin, "swamp_fever_journey", true, false)
                        .await?;
                prepare_current_session(&h).await?;
                let seal = h.recovery.seal_current().map_err(debug)?;
                let authority = h
                    .root
                    .open_character_authority(&seal)
                    .await
                    .map_err(debug)?;
                let callbacks = reward_callbacks::load()?;
                let donation = callbacks
                    .iter()
                    .find(|row| row.world_contribution.as_deref() == Some("swamp_fever"))
                    .ok_or("donation")?;
                let trade = callbacks
                    .iter()
                    .find(|row| row.key == "oteryn:quest-reward/l9-afflicted-pouch")
                    .ok_or("personal exchange")?;
                let bag = trade.give.as_ref().ok_or("belongings")?;
                let npc = donation.npc.as_str();
                assert_eq!(trade.npc, npc);
                let placement =
                    super::npc_placement_fixtures::published(npc)?.ok_or("Ottokar placement")?;
                let cell = &placement["cell"];
                let position = Position {
                    x: u16::try_from(cell["x"].as_u64().ok_or("placement x")?)?,
                    y: u16::try_from(cell["y"].as_u64().ok_or("placement y")?)?,
                    floor: -i8::try_from(cell["floor"].as_u64().ok_or("placement floor")?)?,
                };
                let start = Position {
                    x: position.x.checked_sub(1).ok_or("Ottokar approach x")?,
                    ..position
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
                owner
                    .runtime
                    .lock()
                    .await
                    .initialize_first_entry_position(deps.actor)
                    .map_err(debug)?;
                let mut admitted = deps.admitted;
                admitted.first_entry = FirstEntryOutcome::Positioned;
                let loaded = load_embedded_quest_state("content-1").map_err(debug)?;
                let catalogue = loaded.catalogue();
                let binding = catalogue
                    .authored_bindings()
                    .ok_or("bindings")?
                    .quests
                    .iter()
                    .find(|binding| binding.quest == donation.quest)
                    .ok_or("Swamp Fever binding")?;
                let [stage] = binding.stages.as_slice() else {
                    return Err("expected Medicine Pouch collection".into());
                };
                let Trigger::Collect { collection } = &stage.trigger else {
                    return Err("expected a native collection stage".into());
                };
                let [pouches] = collection.items.as_slice() else {
                    return Err("expected one Medicine Pouch identity".into());
                };
                owner.quest_catalogue = Some(Arc::new(catalogue.clone()));
                deps.initialize(&owner).await;
                let Some(Occurrence::ServerSave { restart, .. }) = &binding.occurrence else {
                    return Err("save opening".into());
                };
                assert_eq!(restart.npc, npc);
                assert_eq!(donation.take[0].item, pouches.item);
                assert_eq!(trade.take, donation.take);
                assert!(donation.give.is_none());
                owner.reset_epoch = 1;
                for epoch in [1_i64, 2] {
                    sqlx::query(
                    "INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month)
                     VALUES(encode($1,'hex')::uuid,$2,$3,'map-1',$3,$3,$3,'TIBIA_SERVER_SAVE_BERLIN_06',1,'2031-06-13T12:00:00Z','2031-06')",
                ).bind(owner.world_id.as_bytes().as_slice()).bind(epoch).bind([7_u8; 32].as_slice())
                    .execute(&h.pool).await?;
                    sqlx::query(
                    "INSERT INTO game_world_event_epochs(world_id,reset_epoch,active,announcement,seasonal_calendar_revision,seasonal_event_keys)
                     VALUES(encode($1,'hex')::uuid,$2,false,'',1,'{}')",
                ).bind(owner.world_id.as_bytes().as_slice()).bind(epoch).execute(&h.pool).await?;
                }
                sqlx::query("INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,1)")
                    .bind(owner.world_id.as_bytes().as_slice())
                    .execute(&h.pool)
                    .await?;

                owner.admit_quest_session(&admitted).await;
                let [ottokar] = super::classic_quests_fixtures::install_positions(
                    &owner,
                    &admitted,
                    [npc],
                    [position],
                )
                .await?;

                let collection_receipts = || async {
                    sqlx::query_scalar::<_, i64>(
                        "SELECT count(*) FROM game_character_event_quest_progress
                     WHERE quest_key=$1 AND transition_key=$2",
                    )
                    .bind(&binding.quest)
                    .bind(&collection.key)
                    .fetch_one(&h.pool)
                    .await
                };
                super::item_look_fixtures::seed_main_backpack(&h, &[]).await?;
                let session = admitted.game_session_id;
                let carried = async |item: &str| -> TestResult<i64> {
                    Ok(sqlx::query_scalar("SELECT coalesce(sum(i.quantity),0)::bigint FROM game_item_container_entries e JOIN game_item_instances i USING(item_instance_id) WHERE i.definition_production_key=$1 AND i.lifecycle=1").bind(item).fetch_one(&h.pool).await?)
                };
                talk(&mut owner, &admitted, ottokar, 1, "hi").await?;
                let reply = talk(&mut owner, &admitted, ottokar, 2, &restart.keywords[0]).await?;
                assert_eq!(reply, restart.reply);
                assert_eq!(collection_receipts().await?, 0);
                talk(&mut owner, &admitted, ottokar, 3, "medicine").await?;
                talk_expecting(
                    &mut owner,
                    &admitted,
                    ottokar,
                    4,
                    "yes",
                    NpcIntentDisposition::Rejected,
                )
                .await?;
                assert_eq!(carried(&bag.item).await?, 0);

                // Prepare dropped loot beside the player, then pick it up through command 9.
                for (command, count) in [(5_u64, pouches.count - 1), (6, 1)] {
                    let fence = gameplay_fence(&owner, session).await?.item_fence();
                    let loot = Offering {
                        position: start,
                        item: pouches.item.clone(),
                        count,
                    };
                    super::quest_world_callbacks_fixtures::input_item(
                        &owner,
                        fence,
                        &loot,
                        8000 + command,
                        false,
                    )
                    .await?;
                    let bytes:Vec<u8>=sqlx::query_scalar("SELECT uuid_send(item_instance_id) FROM game_item_ground_locations JOIN game_item_instances USING(item_instance_id) WHERE definition_production_key=$1").bind(&pouches.item).fetch_one(&h.pool).await?;
                    let item = bytes.try_into().map_err(|_| "item UUID")?;
                    assert_eq!(
                        move_item(
                            &owner,
                            deps.actor,
                            fence,
                            command,
                            item,
                            LoopTarget::MainBackpack
                        )
                        .await,
                        LoopMoveResult::Committed
                    );
                    assert_eq!(collection_receipts().await?, i64::from(command == 6));
                }
                assert_eq!(carried(&pouches.item).await?, i64::from(pouches.count));

                // WPKG-CONTRACT-NOTES keeps relief and the personal trade independent.
                let cost = i64::from(trade.take[0].count);
                let relief = i64::from(pouches.count) - cost;
                for n in 0..relief {
                    let command = 10 + 2 * u64::try_from(n)?;
                    talk(&mut owner, &admitted, ottokar, command, "donate medicine").await?;
                    let reply = talk(&mut owner, &admitted, ottokar, command + 1, "yes").await?;
                    assert_eq!(reply, donation.reply);
                    assert_eq!(carried(&pouches.item).await?, relief - n - 1 + cost);
                    assert_eq!(carried(&bag.item).await?, 0);
                }
                let tally:String=sqlx::query_scalar("SELECT tally::text FROM game_world_change_tallies WHERE world_id=encode($1,'hex')::uuid AND reset_epoch=1 AND resource=$2")
.bind(world.as_bytes().as_slice()).bind(oteryn_gameplay_world_change::owner::contribution_rule("swamp_fever").ok_or("policy")?.resource.key()).fetch_one(&h.pool).await?;
                assert_eq!(tally, relief.to_string());
                talk(&mut owner, &admitted, ottokar, 100, "medicine").await?;
                let reply = talk(&mut owner, &admitted, ottokar, 101, "yes").await?;
                assert_eq!(reply, trade.reply);
                assert_eq!(carried(&pouches.item).await?, 0);
                assert_eq!(carried(&bag.item).await?, i64::from(bag.count));
                talk(&mut owner, &admitted, ottokar, 102, "medicine").await?;
                talk_expecting(
                    &mut owner,
                    &admitted,
                    ottokar,
                    103,
                    "yes",
                    NpcIntentDisposition::Rejected,
                )
                .await?;
                let progress:i64=sqlx::query_scalar("SELECT progress FROM game_character_achievement_progress WHERE achievement_key=$1").bind(&trade.achievement_progress[0].key).fetch_one(&h.pool).await?;
                assert_eq!(progress, 1);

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
                let fence = gameplay_fence(&owner, session).await?.item_fence();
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
                assert_eq!(carried(&bag.item).await?, i64::from(bag.count));
                assert_eq!(collection_receipts().await?, 1);
                eprintln!(
                    "POSTGRES_CASE_COMPLETED swamp_fever_collection_donations_and_belongings"
                );
                drop(seal);
                h.cleanup().await
            })
        },
    );
    eprintln!(
        "Swamp Fever duration={:?} success={}",
        started.elapsed(),
        result.is_ok()
    );
    result
}
