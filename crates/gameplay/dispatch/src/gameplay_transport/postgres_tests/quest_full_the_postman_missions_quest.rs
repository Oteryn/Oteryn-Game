//! One character, paid passages, selected tools and native quest NPCs.
use super::{
    Dependencies, TestResult,
    fixture::{Harness, debug, id, run},
    npc_paid_travel_fixtures::talk,
    prepare_current_session, qengine_outfit_stories_fixtures as progression,
    quest_world_callbacks_fixtures as world, reset,
};
use crate::foundation::ChannelContentPin;
use crate::gameplay_transport::{
    connection::{FirstEntryOutcome, FreshAdmissionAuthority},
    spell_premium_coordinator::{SpellPremiumCoordinator, purchase_fixture},
};
use crate::map::view::MapFacts;
use oteryn_gameplay_quests::quest::world_callbacks::{Callback, Position};
use oteryn_protocol_oteryn::world_object::{
    MapUseTarget, UseDisposition, UseIntent, UseTarget, WorldObjectTarget, encode_item_use_intent,
    encode_use_intent,
};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

#[derive(serde::Deserialize)]
struct Passage {
    key: String,
    x: u16,
    y: u16,
    floor: i8,
}

fn tour() -> TestResult<Vec<Passage>> {
    let routes: Vec<Passage> = serde_json::from_str(include_str!(
        "../../../../content/src/content/npc_catalogue/travel_routes.json"
    ))?;
    let passes: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../content/npcs/travel-passes.json"
    ))?;
    let mut legs = Vec::new();
    for row in passes["tour"].as_array().ok_or("tour")? {
        let key = format!(
            "{}/{}",
            row[0].as_str().ok_or("service")?,
            row[1].as_str().ok_or("destination")?
        );
        let route = routes.iter().find(|r| r.key == key).ok_or("tour route")?;
        legs.push(Passage {
            key,
            x: route.x,
            y: route.y,
            floor: -route.floor,
        });
    }
    Ok(legs)
}

async fn stage(h: &Harness, quest: &str, track: &str) -> TestResult<i64> {
    Ok(sqlx::query_scalar("SELECT COALESCE(MAX(value),0) FROM game_character_quest_tracks WHERE quest_key=$1 AND split_part(track_key,'/',-1)=$2")
 .bind(quest).bind(track).fetch_one(&h.pool).await?)
}

async fn count(h: &Harness, key: &str) -> TestResult<i64> {
    Ok(sqlx::query_scalar("SELECT COALESCE(SUM(quantity),0)::bigint FROM game_item_instances JOIN game_item_container_entries USING(item_instance_id) WHERE lifecycle=1 AND definition_production_key=$1")
 .bind(key).fetch_one(&h.pool).await?)
}

#[test]
fn postman_missions() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "postman_missions",
        256 << 20,
        scenario,
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED postman_missions duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

fn scenario() -> TestResult {
    run(async |admin| {
        reset();
        let h = Harness::create_with_admission_seed(admin, "postman_missions", true, false).await?;
        prepare_current_session(&h).await?;
        eprintln!("POSTGRES_STARTED postman_missions");
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world_id = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
        let (controller, pin) =
            super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                world_id,
                "content-1",
            )?;
        let generation = controller.active().ok_or("generation")?;
        let folda = world::callback("postman-folda-mailbox")?;
        let quest = folda.quest.as_str();
        let present = world::callback("postman-dermot-present")?;
        let waldo = world::callback("postman-waldo-posthorn")?;
        let santa = world::callback("postman-santa-letterbag")?;
        let vega = world::callback("postman-letterbag-delivery")?;
        let legs = tour()?;
        assert_eq!(legs.len(), 4);
        let mut extra = legs
            .iter()
            .map(|r| Position {
                x: r.x,
                y: r.y,
                floor: r.floor,
            })
            .collect::<Vec<_>>();
        let mut objects = Vec::new();
        for cb in [&present, &waldo, &santa, &vega] {
            let n = cb.selector.native.as_ref().ok_or("native selector")?;
            extra.push(n.position);
            // The B3 stacks under Waldo and Santa's mailbox each have one
            // decoration between ground and the selected object.
            if n.ordinal == 2 {
                objects.push((n.position, if cb.key == waldo.key { 1772 } else { 6758 }));
            }
            objects.push((n.position, n.appearance));
        }
        let mailbox = folda.selector.native.as_ref().ok_or("Folda")?;
        let bundle = world::world_cells(
            &folda,
            mailbox.position,
            mailbox.appearance,
            mailbox.ordinal,
            &objects,
            &[],
            None,
            &extra,
        )?;
        let cells = bundle
            .movement_cells(pin.qualified_room().movement_cells())
            .map_err(debug)?;
        let start = bundle.start();
        let origin = Position {
            x: start.x,
            y: start.y,
            floor: start.floor,
        };
        let channel_pin = ChannelContentPin::from_activation(
            world_id,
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
        let deps = Dependencies::with_content_and_capacity(
            channel_pin,
            pin.qualified_room().clone(),
            crate::spell::cast::v1_spell_book().map_err(debug)?,
            32,
        )?;
        let mut admitted = deps.admitted;
        let session = admitted.game_session_id;
        deps.runtime
            .lock()
            .await
            .initialize_pinned_test_position(deps.actor, world::local(origin))
            .map_err(debug)?;
        // Premium for travel, level 100 for capacity. The backpack holds
        // fares, wagers and externally obtainable supplies only.
        let (consumer, clock, activation, _) = purchase_fixture::current(id(40));
        h.root
            .latch_premium_activation(
                &activation.activation_id,
                activation.switch_over_us,
                activation.switch_over_us + 60_000_000,
            )
            .await
            .map_err(debug)?;
        let premium = SpellPremiumCoordinator::new(
            consumer,
            Some(clock),
            Some(activation),
            Some(h.root.clone()),
        );
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = Some(generation);
        owner.movement_cells = (&cells).into();
        owner.premium_coordinator = Some(&premium);
        owner.admit_premium(id(40), session);
        owner.quest_catalogue = Some(Arc::new(
            oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
                .map_err(debug)?
                .catalogue()
                .clone(),
        ));
        sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid, encode($2,'hex')::uuid, 1, NULL, $3, $4, $5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).bind(generation.identity().server_artifact_digest().as_slice())
            .bind(generation.identity().client_artifact_digest().as_slice()).bind(pin.frame_binding().digest().as_slice()).execute(&h.pool).await?;
        deps.initialize(&owner).await;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        progression::seed_production_progression_context(&h, &owner, session).await?;
        owner.admit_progression_session(&mut admitted).await;
        progression::earn_level(&owner, &admitted, &authority, 100).await?;
        sqlx::query(
            "INSERT INTO game_type2_audit_activation VALUES(1,now()) ON CONFLICT DO NOTHING",
        )
        .execute(&h.pool)
        .await?;
        super::item_look_fixtures::seed_main_backpack(
            &h,
            &[
                ("oteryn:item.tibia.i3035", 20),
                ("oteryn:item.tibia.i3304", 1),
                ("oteryn:item.tibia.i3115", 20),
                ("oteryn:item.tibia.i3104", 1),
                ("oteryn:item.tibia.i3105", 1),
                ("oteryn:item.tibia.i3120", 1),
                ("oteryn:item.tibia.i3447", 12),
                ("oteryn:item.tibia.i3592", 1),
            ],
        )
        .await?;
        let doc: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../../content/dialogues/quest-rules-supplemental/postman.json"
        ))?;
        assert_eq!(doc["quest"], quest);
        let mut keys = doc["rules"]
            .as_array()
            .ok_or("rules")?
            .iter()
            .filter_map(|r| r["npc"].as_str())
            .collect::<Vec<_>>();
        keys.sort_unstable();
        keys.dedup();
        let captains = legs
            .iter()
            .map(|r| {
                r.key
                    .split('/')
                    .next()
                    .unwrap_or_default()
                    .replace("oteryn:service.travel.", "oteryn:npc.")
            })
            .collect::<Vec<_>>();
        keys.extend(captains.iter().map(String::as_str));
        let npcs =
            super::classic_quests_fixtures::install_npcs(&owner, &admitted, &keys, None, |i| {
                (i % 5 - 2, if i < 10 { i / 5 - 2 } else { i / 5 - 1 })
            })
            .await?;
        owner.refresh_quest_session(session, true).await;
        let mut command = 0;
        macro_rules! say {
            ($name:expr,$words:expr) => {{
                let name = $name;
                let npc = npcs[keys
                    .iter()
                    .position(|k| k.ends_with(name))
                    .ok_or(name.to_owned())?];
                deps.runtime
                    .lock()
                    .await
                    .place_admitted_respawn(deps.actor, session, Some(world::local(origin)), |_| {
                        true
                    })
                    .map_err(debug)?;
                for word in $words {
                    command += 1;
                    owner.clock_origin -= Duration::from_secs(1);
                    let outcome = Box::pin(talk(&owner, &deps, npc, command, word)).await?;
                    eprintln!(
                        "{} {} {}",
                        name,
                        word,
                        super::npc_paid_travel_fixtures::line(&outcome)
                    );
                }
            }};
        }
        macro_rules! check {
            ($track:literal,$value:expr) => {
                assert_eq!(stage(&h, quest, $track).await?, $value, $track)
            };
        }
        say!("kevin", ["hi", "advancement", "yes"]);
        check!("rank", 0);
        say!(
            "kevin",
            ["mission", "yes", "yes", "yes", "yes", "yes", "yes"]
        );
        check!("mission01", 0);
        say!("kevin", ["yes", "bye"]);
        check!("mission01", 1);
        for (i, leg) in legs.iter().enumerate() {
            let (_, dest) = leg.key.split_once('/').ok_or("destination")?;
            // Paid travel waits three seconds of database time after an arrival.
            tokio::time::sleep(Duration::from_millis(3_100)).await;
            say!(captains[i].as_str(), ["hi", dest, "yes please"]);
            check!("mission01", i64::try_from(i)? + 2);
        }
        say!("kevin", ["hi", "mission", "yes", "bye"]);
        check!("mission01", 6);
        check!("mission02", 1);
        macro_rules! use_object {
            ($cb:ident) => {{
                command += 1;
                Box::pin(use_target(&mut owner, &mut admitted, &$cb, command)).await?;
            }};
        }
        macro_rules! item {
            ($key:literal,$expected:literal) => {
                assert_eq!(
                    count(&h, concat!("oteryn:item.tibia.i", $key)).await?,
                    $expected,
                    stringify!($key)
                )
            };
        }
        use_object!(folda);
        check!("mission02", 2);
        item!(3304, 1);
        say!("kevin", ["hi", "mission", "yes"]);
        check!("mission02", 3);
        check!("rank", 1);
        say!("kevin", ["yes", "bye"]);
        check!("mission03", 1);
        item!(3216, 1);
        say!(
            "a_strange_fellow",
            ["hi", "hat", "hat", "hat", "hat", "bill", "yes", "bye"]
        );
        check!("mission03", 2);
        item!(3216, 0);
        say!("kevin", ["hi", "mission", "yes"]);
        check!("mission03", 3);
        check!("mission04", 1);
        say!("kevin", ["mission", "all"]);
        check!("mission04", 1);
        say!("kevin", ["yes"]);
        check!("mission04", 2);
        item!(3115, 0);
        say!("kevin", ["advancement", "yes"]);
        check!("rank", 2);
        item!(3576, 1);
        say!("kevin", ["mission", "yes", "bye"]);
        check!("mission05", 1);
        use_object!(present);
        check!("mission05", 2);
        item!(3218, 1);
        say!("dermot", ["hi", "present", "yes", "bye"]);
        item!(3218, 0);
        check!("mission05", 3);
        say!("kevin", ["hi", "mission", "yes", "bye"]);
        check!("mission05", 4);
        check!("mission06", 1);
        say!("hugo", ["hi", "uniforms", "dress pattern", "bye"]);
        check!("mission06", 2);
        say!("kevin", ["hi", "dress pattern", "bye"]);
        check!("mission06", 3);
        say!(
            "talphion",
            [
                "hi",
                "dress pattern",
                "dress pattern",
                "dress pattern",
                "dress pattern",
                "dress pattern",
                "bye"
            ]
        );
        check!("mission06", 4);
        say!("kevin", ["hi", "dress pattern", "bye"]);
        check!("mission06", 5);
        say!("queen_eloise", ["hi", "uniforms", "bye"]);
        check!("mission06", 6);
        say!("kevin", ["hi", "dress pattern", "yes", "bye"]);
        check!("mission06", 7);
        say!("noodles", ["hi", "sniff banana skin", "do you like that?"]);
        check!("mission06", 8);
        say!("noodles", ["sniff dirty fur", "do you like that?"]);
        check!("mission06", 9);
        say!(
            "noodles",
            ["sniff mouldy cheese", "do you like that?", "bye"]
        );
        check!("mission06", 10);
        say!("kevin", ["hi", "dress pattern", "bye"]);
        check!("mission06", 11);
        say!("hugo", ["hi", "dress pattern", "bye"]);
        check!("mission06", 12);
        say!("kevin", ["hi", "mission", "advancement", "yes"]);
        check!("mission06", 13);
        check!("rank", 3);
        say!("kevin", ["yes", "bye"]);
        check!("mission07", 1);
        say!("chrystal", ["hi", "measurements", "bye"]);
        check!("mission07", 2);
        say!("liane", ["hi", "measurements", "yes", "bye"]);
        item!(3447, 0);
        check!("mission07", 3);
        say!("benjamin", ["hi", "measurements", "bye"]);
        check!("mission07", 4);
        // Ask Lokur before the remaining officers. His referral may only
        // count once, including when we visit another office before Kroox.
        say!("lokur", ["hi", "measurements", "bye"]);
        check!("mission07", 5);
        check!("measurements_kroox", 2);
        say!("dove", ["hi", "measurements", "yes", "bye"]);
        item!(3592, 0);
        check!("mission07", 6);
        say!("lokur", ["hi", "measurements", "bye"]);
        check!("mission07", 6);
        say!("kroox", ["hi", "lokurs measurements", "bye"]);
        check!("measurements_kroox", 1);
        check!("mission07", 7);
        say!("olrik", ["hi", "measurements"]);
        // Real paid die rolls. Stop on the first win, with a finite budget.
        for roll in 1..=200_i64 {
            say!("olrik", ["yes"]);
            let paid:i64=sqlx::query_scalar("SELECT COALESCE(SUM(fee_gold_units),0)::bigint FROM game_item_fee_burns WHERE purchase_service_key='oteryn:quest-npc/postman/olrik/roll'").fetch_one(&h.pool).await?;
            assert_eq!(paid, roll * 5);
            if stage(&h, quest, "measurements_olrik").await? == 1 {
                break;
            }
        }
        check!("measurements_olrik", 1);
        say!("olrik", ["bye"]);
        check!("mission07", 8);
        say!("kevin", ["hi", "mission", "yes", "yes", "bye"]);
        check!("mission07", 9);
        check!("mission08", 1);
        use_object!(waldo);
        check!("mission08", 2);
        item!(3219, 1);
        say!("kevin", ["hi", "mission", "yes"]);
        check!("mission08", 3);
        item!(3219, 0);
        say!("kevin", ["advancement", "yes"]);
        check!("rank", 4);
        item!(2957, 1);
        say!("kevin", ["mission", "yes", "bye"]);
        check!("mission09", 1);
        use_object!(santa);
        check!("mission09", 2);
        item!(3217, 1);
        use_object!(vega);
        check!("mission09", 3);
        item!(3217, 0);
        item!(2859, 1);
        say!("kevin", ["hi", "mission", "yes", "bye"]);
        check!("mission09", 4);
        check!("mission10", 1);
        item!(3220, 1);
        say!("markwin", ["hi", "letter", "yes", "bye"]);
        item!(3220, 0);
        check!("mission10", 2);
        say!("kevin", ["hi", "mission", "advancement", "yes"]);
        check!("mission10", 3);
        check!("rank", 5);
        check!("door", 1);
        for replay in [false, true] {
            if replay {
                say!("kevin", ["advancement", "yes"]);
            }
            let claims:i64=sqlx::query_scalar("SELECT count(*) FROM game_character_quest_receipts WHERE quest_key=$1 AND completes").bind(quest).fetch_one(&h.pool).await?;
            assert_eq!(claims, 1);
            let awards:i64=sqlx::query_scalar("SELECT count(*) FROM game_account_achievements WHERE achievement_key='oteryn:achievement/archpostman'").fetch_one(&h.pool).await?;
            assert_eq!(awards, 1);
            item!(2957, 1);
            item!(3576, 1);
        }
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await?;
        Ok(())
    })
}

async fn use_target(
    owner: &mut super::ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut super::AdmittedSession,
    cb: &Callback,
    command: u64,
) -> TestResult {
    let n = cb.selector.native.as_ref().ok_or("native use")?;
    let p = n.position;
    let beside = Position { y: p.y - 1, ..p };
    owner
        .runtime
        .lock()
        .await
        .place_admitted_respawn(
            admitted.runtime_actor.ok_or("actor")?,
            admitted.game_session_id,
            Some(world::local(beside)),
            |_| true,
        )
        .map_err(debug)?;
    let map = owner.bundle_map().ok_or("map")?;
    let key = oteryn_world_bundle::bundle::placement_key(p.floor, p.x, p.y, n.ordinal)
        .ok_or("placement")?;
    let mut placement = map.overlay.base().digest().to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    let target = WorldObjectTarget {
        placement,
        expected_revision: map.facts.object_revision(key),
    };
    let (payload, source) = if let Some(tool) = &cb.item_on_target {
        let reference = owner
            .active_generation
            .and_then(|g| g.native_gameplay())
            .and_then(|native| native.item_index())
            .and_then(|index| index.definition_ref("Item", &tool.item, "definition-r1"))
            .ok_or("tool")?;
        (
            encode_item_use_intent(&UseIntent {
                target: UseTarget::Item(std::num::NonZeroU64::MIN),
                use_with_map_item: Some(MapUseTarget::Object(target)),
                use_with: None,
                use_with_position: None,
            })
            .map_err(debug)?,
            Some(reference),
        )
    } else {
        (encode_use_intent(&target).map_err(debug)?, None)
    };
    admitted.item_fence = Some(
        owner
            .current_quest_fence(admitted.game_session_id)
            .await
            .map_err(|_| "fence")?
            .ok_or("session")?
            .item_fence(),
    );
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(
            owner.offered_capabilities(),
            &[4, 6, 11, 15, 18],
        )
        .ok_or("USE capabilities")?;
    // The intervening NPC and travel commands ran directly, outside the wire ledger.
    owner
        .states
        .command_ingress
        .start_at_for_test(admitted.game_session_id, command)
        .ok_or("Postman USE command continuity")?;
    admitted.continuity.next_command_id = command;
    owner.clock_origin -= Duration::from_secs(2);
    let (next, result, _) =
        super::item_craft_fixtures::exchange(owner, *admitted, command, &payload, source).await?;
    assert_eq!(result, UseDisposition::Committed, "{}", cb.key);
    *admitted = next;
    Ok(())
}
