//! Earn Sven's clearance in play, then continue on the same Premium character.
//! Only travel between sites, purchased supplies and the initial level are prepared.
use super::TestResult;
use super::classic_quests_fixtures::{install_published, progress, travel};
use super::fixture::{Harness, debug, id};
use super::qm48_mammoth_fixtures as trials;
use super::quest_world_callbacks_fixtures as world;
use super::shards_research_fixtures::{quantity, speak_quest_wire as speak};
use super::{Dependencies, prepare_current_session};
use crate::content::NativeEntryStart;
use crate::durability::starter_grant::StarterTemplate;
use crate::foundation::{ChannelContentPin, ChannelRuntimeV1, NodeId};
use crate::gameplay_transport::connection::FirstEntryOutcome;
use crate::gameplay_transport::item_ref_admission::NativeItemWeights;
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::world_object::UseDisposition;
use std::{sync::Arc, time::Instant};

#[test]
fn ice_islands_from_sven_to_nibelor() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_async_with_stack(
        256 << 20,
        async move |admin| {
            let h = Harness::create_quest_reward(admin, "ice_islands", true).await?;
            let result = Box::pin(play(&h)).await;
            let cleanup = h.cleanup().await;
            result.and(cleanup)
        },
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED ice-islands duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

async fn play(h: &Harness) -> TestResult {
    let start = trials::horn_start(trials::BARREL);
    let (bytes, _) = super::qc_pinned_world::artifact()?;
    // Locate the actual Tiquanda ant hill closest to Fandom's map marker.
    let mut hill_site = None;
    let npcs = oteryn_world_bundle::bundle::visit(&bytes, |manifest, sector| {
        if sector.floor == -7 {
            for tile in sector.tiles {
                if tile.items.iter().any(|item| {
                    item.depth == 0
                        && manifest.palette[item.palette as usize].key == "oteryn:item.tibia.i1079"
                }) {
                    let distance = u32::from(tile.x.abs_diff(127 * 256 + 92))
                        + u32::from(tile.y.abs_diff(128 * 256 + 83));
                    if hill_site.is_none_or(|(best, _)| distance < best) {
                        hill_site = Some((
                            distance,
                            Position {
                                x: tile.x,
                                y: tile.y,
                                floor: sector.floor,
                            },
                        ));
                    }
                }
            }
        }
        Ok(())
    })?
    .npcs;
    let (_, hill) = hill_site.ok_or("Tiquanda ant hill")?;
    let mast = world::callback("ice-islands/ship-mast")?
        .selector
        .native
        .ok_or("mast")?;
    let mut seals = Vec::new();
    // Three different published Tyrsung seals.
    for id in [181, 182, 183] {
        seals.push(
            oteryn_gameplay_quests::quest::ice_islands_seals::callbacks::definition(id)?
                .selector
                .native
                .ok_or("seal")?,
        );
    }
    drop(bytes);
    let contacts = [
        "oteryn:npc.iskan",
        "oteryn:npc.a_starving_dog",
        "oteryn:npc.hjaern",
        "oteryn:npc.siflind",
        "oteryn:npc.nilsor",
    ];
    let [musher, dog, shaman, witch, kennels] = contacts.map(|key| {
        npcs.npcs
            .iter()
            .find(|n| n.key == key)
            .and_then(|n| n.placements.first())
            .map(|p| Position {
                x: p.x,
                y: p.y,
                floor: p.floor,
            })
            .ok_or(key)
    });
    let (musher, dog, shaman, witch, kennels) = (musher?, dog?, shaman?, witch?, kennels?);
    let passage: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/services/travel/crystal-helpers.json"
    )))?;
    let route = passage
        .as_array()
        .ok_or("routes")?
        .iter()
        .find(|r| r["key"] == "oteryn:service.travel.iskan/passage")
        .ok_or("Iskan passage")?;
    let destination = Position {
        x: serde_json::from_value(route["x"].clone())?,
        y: serde_json::from_value(route["y"].clone())?,
        floor: -serde_json::from_value::<i8>(route["floor"].clone())?,
    };
    let mut sites = vec![
        trials::BARREL,
        trials::BEAR,
        trials::AT,
        musher,
        dog,
        shaman,
        witch,
        destination,
    ];
    sites.extend([hill, mast.position, kennels]);
    sites.extend(seals.iter().map(|s| s.position));
    let mut cracks = Vec::new();
    for name in ["ice-crack-0", "ice-crack-1", "ice-crack-2-last"] {
        let source = world::callback(name)?.selector.native.ok_or("ice crack")?;
        sites.push(source.position);
        cracks.push(source);
    }
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut deps = Dependencies::new()?;
    let (controller, activated) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            deps.admitted.world_id,
            "content-1",
        )?;
    let generation = controller.active().ok_or("generation")?;
    let native = generation.native_gameplay().ok_or("native gameplay")?;

    // Set up a level 130 character as in the quest NPC scenarios.
    let initial_level = 130_u32;
    let policy = generation
        .native_gameplay()
        .and_then(|n| n.progression())
        .ok_or("native progression")?
        .policy_for("profile-1", "ruleset-1", "content-1")
        .map_err(debug)?;
    let binding = crate::gameplay_transport::SessionProgressionBinding::from_content(policy);
    let xp = binding
        .policy
        .thresholds
        .iter()
        .find(|t| t.level == initial_level)
        .ok_or("native initial level threshold")?
        .minimum_experience
        .get();
    let inserted = sqlx::query("INSERT INTO game_character_progression_state VALUES(encode($1,'hex')::uuid,1,$2,$3,'profile-1','ruleset-1','content-1',$4,$5,$6,$7,$8)")
                .bind(id(41).as_slice()).bind(i64::from(initial_level)).bind(xp).bind(&binding.context.simulation).bind(&binding.context.evidence)
                .bind(&binding.context.declaration).bind(&binding.policy_revision).bind(&binding.reward_revision).execute(&h.pool).await?;
    assert_eq!(inserted.rows_affected(), 1);
    let world = super::qc_pinned_world::crop(native, start, &sites)?;
    let origin = super::quest_world_callbacks_fixtures::local(start);
    let cells = world
        .movement_cells(activated.qualified_room().movement_cells())
        .map_err(debug)?;
    let frame = world.frame_binding_digest(deps.admitted.world_id);
    let room = activated
        .qualified_room()
        .bundle_view(
            cells.clone(),
            frame,
            world.map_revision_digest(),
            NativeEntryStart {
                x: origin.x,
                y: origin.y,
                floor: origin.floor,
            },
        )
        .ok_or("native Bundle room")?;
    let pin = ChannelContentPin::from_activation(
        deps.admitted.world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        frame,
        world.map_revision_digest(),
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
        16,
        pin,
    )
    .map_err(debug)?;
    runtime.use_classic_creature_deaths().map_err(debug)?;
    let reservation = runtime
        .reserve_fresh_session(deps.admitted.game_session_id)
        .map_err(debug)?;
    deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    runtime
        .initialize_pinned_test_position(deps.actor, origin)
        .map_err(debug)?;
    deps.runtime = tokio::sync::Mutex::new(runtime);

    let (premium, _expire) =
        crate::gameplay_transport::spell_premium_coordinator::purchase_fixture::expiring_travel(
            id(40),
            &h.root,
        )
        .await?;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();

    world::scenario::install_rooms(&mut owner, &room, true);
    owner.test_step_wait_receipts = Some(true);
    owner.premium_coordinator = Some(&premium);
    let loaded = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
        .map_err(debug)?;
    let journal = oteryn_gameplay_quests::quest::log::loader::load_embedded_quest_log(&loaded)?;
    owner.quest_log_content = Some(
        crate::gameplay_transport::quest_log::QuestLogLines::new(journal.content)
            .ok_or("journal")?,
    );
    owner.quest_catalogue = Some(Arc::new(loaded.catalogue().clone()));
    let mut admitted = deps.admitted;
    admitted.runtime_actor = Some(deps.actor);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "quest fence")?
        .ok_or("quest fence")?;
    owner
        .runtime
        .lock()
        .await
        .bind_attacker_lease(
            deps.actor,
            admitted.game_session_id,
            crate::foundation::CharacterLease::new(
                crate::foundation::CharacterId::decode(fence.character_id.as_bytes())
                    .map_err(debug)?,
                fence.character_lease_generation,
            )
            .map_err(debug)?,
        )
        .map_err(debug)?;
    admitted.item_fence = Some(fence.item_fence());
    sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid, encode($2,'hex')::uuid, 1, NULL, $3, $4, $5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice())
        .bind(generation.identity().server_artifact_digest().as_slice())
        .bind(generation.identity().client_artifact_digest().as_slice())
        .bind(frame.as_slice()).execute(&h.pool).await?;
    let fresh = super::fresh_fixture::fresh::Source::new(0)?.request()?;
    h.root
        .initialize_admission_equipment(
            &authority,
            &h.node,
            &fence.item_fence(),
            generation.identity().server_artifact_digest(),
            fresh.operation(),
        )
        .await
        .map_err(debug)?;
    let template = StarterTemplate {
        definition: crate::durability::item_mint::TypedDefinitionRef {
            family: "Item".into(),
            production_key: "oteryn:item.tibia.i2854".into(),
            revision_ref: "definition-r1".into(),
        },
        ..StarterTemplate::main()
    };
    h.root
        .grant_starter_items(
            &authority,
            &h.node,
            &fence.item_fence(),
            &NativeItemWeights(native),
            &template,
        )
        .await
        .map_err(debug)?;
    owner.admit_progression_session(&mut admitted).await;
    deps.initialize(&owner).await;
    owner.admit_premium(id(40), admitted.game_session_id);
    assert!(
        owner
            .session_premium_gate(admitted.game_session_id)
            .await
            .premium_current()
    );
    owner.admit_quest_session(&admitted).await;
    let (owner, admitted) = (&mut owner, &mut admitted);
    // This shared trial also exercises old definition hashes. All stage changes
    // are earned by talk, shop, drink and map use, including the mammoth report.
    Box::pin(trials::journey(owner, admitted, h)).await?;
    {
        let mut runtime = owner.runtime.lock().await;
        for key in ["oteryn:npc.sven", "oteryn:npc.dankwart"] {
            runtime.remove_dynamic_npc(key).map_err(debug)?;
        }
    }
    let [iskan, sniffler, hjaern, siflind, nilsor] =
        install_published(owner, admitted, contacts, &npcs).await?;
    super::nihaka_fixtures::carried_prerequisites(owner, admitted, start, &[3577, 3456]).await?;
    macro_rules! stage {
        ($name:literal,$value:expr) => {
            assert_eq!(
                progress(
                    owner,
                    admitted,
                    owner.character,
                    concat!("oteryn:quest-progress/quest/u8_0/the_ice_islands/", $name)
                )
                .await?,
                $value,
                $name
            )
        };
    }
    macro_rules! approach {
        ($site:expr) => {{
            let site = $site;
            let mut reached = false;
            for (x, y) in [
                (site.x, site.y + 1),
                (site.x - 1, site.y),
                (site.x + 1, site.y),
                (site.x, site.y - 1),
            ] {
                if travel(owner, admitted, Position { x, y, ..site })
                    .await
                    .is_ok()
                {
                    reached = true;
                    break;
                }
            }
            assert!(reached, "no walkable approach to {site:?}");
        }};
    }
    stage!("questline", 1);
    approach!(dog);
    speak(owner, admitted, sniffler, &["sniffler"]).await?;
    super::classic_quests_fixtures::talk_expecting(
        owner,
        admitted,
        sniffler,
        9999,
        "meat",
        oteryn_protocol_oteryn::npc_service::NpcIntentDisposition::Rejected,
    )
    .await?;
    stage!("mission01", 0);
    assert_eq!(quantity(h, owner, 3577).await?, 1);
    approach!(musher);
    speak(owner, admitted, iskan, &["hi", "mission", "yes"]).await?;
    stage!("mission01", 1);
    assert_eq!(quantity(h, owner, 3577).await?, 1);
    approach!(dog);
    speak(owner, admitted, sniffler, &["sniffler", "meat"]).await?;
    stage!("mission01", 2);
    stage!("questline", 2);
    assert_eq!(quantity(h, owner, 3577).await?, 0);
    approach!(musher);
    speak(owner, admitted, iskan, &["hi", "mission"]).await?;
    stage!("mission01", 3);
    stage!("questline", 3);
    speak(owner, admitted, iskan, &["passage", "yes"]).await?;
    let pos = owner
        .runtime
        .lock()
        .await
        .read_actor_position(admitted.runtime_actor.ok_or("actor")?)
        .map_err(debug)?
        .position();
    assert_eq!(pos, world::local(destination));
    approach!(shaman);
    speak(owner, admitted, hjaern, &["hi", "mission"]).await?;
    stage!("mission02", 1);
    for (index, crack) in cracks.iter().enumerate() {
        approach!(crack.position);
        assert_eq!(
            super::classic_quest_native_fixtures::use_tool(
                owner,
                admitted,
                3456,
                crack.position,
                crack.ordinal,
                0
            )
            .await?,
            UseDisposition::Committed
        );
        stage!("mission02", i64::try_from(index)? + 2);
        assert_eq!(quantity(h, owner, 3456).await?, 1);
        if index == 0 {
            assert_eq!(
                super::classic_quest_native_fixtures::use_tool(
                    owner,
                    admitted,
                    3456,
                    crack.position,
                    crack.ordinal,
                    0
                )
                .await?,
                UseDisposition::Rejected
            );
            stage!("mission02", 2);
        }
    }
    stage!("questline", 4);
    approach!(shaman);
    speak(owner, admitted, hjaern, &["hi", "mission"]).await?;
    stage!("mission02", 5);
    stage!("questline", 5);
    approach!(witch);
    speak(owner, admitted, siflind, &["hi", "mission", "yes"]).await?;
    stage!("mission03", 1);
    stage!("questline", 6);
    assert_eq!(quantity(h, owner, 7243).await?, 1);
    use super::classic_quest_native_fixtures::use_tool;
    use oteryn_gameplay_quests::quest::world_callbacks::Offering;
    // Repeating the confirmation cannot create a second jug.
    super::classic_quests_fixtures::talk_expecting(
        owner,
        admitted,
        siflind,
        10_000,
        "yes",
        oteryn_protocol_oteryn::npc_service::NpcIntentDisposition::Rejected,
    )
    .await?;
    assert_eq!(quantity(h, owner, 7243).await?, 1);
    stage!("questline", 6);
    approach!(hill);
    let ordinal = super::qc_pinned_world::ordinal(
        world
            .base()
            .tile(hill.x, hill.y, hill.floor)
            .ok_or("ant hill tile")?,
        1079,
        None,
    )?;
    assert_eq!(
        use_tool(owner, admitted, 7243, hill, ordinal, 0).await?,
        UseDisposition::Committed
    );
    stage!("mission03", 2);
    assert_eq!(quantity(h, owner, 7243).await?, 0);
    assert_eq!(quantity(h, owner, 7244).await?, 1);
    approach!(mast.position);
    assert_eq!(
        use_tool(owner, admitted, 7244, mast.position, mast.ordinal, 0).await?,
        UseDisposition::Committed
    );
    stage!("mission03", 3);
    stage!("questline", 7);
    assert_eq!(quantity(h, owner, 7244).await?, 0);

    approach!(witch);
    speak(owner, admitted, siflind, &["hi", "mission", "yes", "yes"]).await?;
    stage!("mission04", 1);
    stage!("questline", 8);
    assert_eq!(quantity(h, owner, 7253).await?, 1);
    for (i, seal) in seals.iter().enumerate() {
        approach!(seal.position);
        assert_eq!(
            use_tool(owner, admitted, 7253, seal.position, seal.ordinal, 0).await?,
            UseDisposition::Committed
        );
        stage!("mission04", if i == 2 { 2 } else { 1 });
        assert_eq!(quantity(h, owner, 7253).await?, i64::from(i < 2));
    }
    stage!("questline", 9);
    approach!(witch);
    speak(owner, admitted, siflind, &["hi", "mission"]).await?;
    stage!("questline", 10);
    speak(owner, admitted, siflind, &["mission"]).await?;
    stage!("questline", 11);
    stage!("mission05", 1);
    for (item, count, stage, mission) in [
        (5894, 5, 13, 2),
        (5896, 4, 15, 3),
        (5898, 3, 17, 4),
        (5895, 2, 19, 5),
        (5920, 1, 20, 6),
    ] {
        let offer = Offering {
            position: witch,
            item: format!("oteryn:item.tibia.i{item}"),
            count,
        };
        world::input_item(owner, fence.item_fence(), &offer, u64::from(item), true).await?;
        assert_eq!(quantity(h, owner, item).await?, i64::from(count));
        speak(owner, admitted, siflind, &["mission", "yes"]).await?;
        stage!("questline", stage);
        stage!("mission05", mission);
        assert_eq!(quantity(h, owner, item).await?, 0);
    }
    approach!(kennels);
    speak(owner, admitted, nilsor, &["hi", "mission", "yes"]).await?;
    stage!("mission06", 1);
    stage!("questline", 21);
    Ok(())
}
