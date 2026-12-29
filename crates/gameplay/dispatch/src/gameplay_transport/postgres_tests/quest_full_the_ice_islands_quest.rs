//! Earn Sven's clearance in play, then continue on the same Premium character.
//! Only travel between sites, purchased supplies, the initial level and the age of the
//! memory crystal stamp are prepared.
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
    // Select the nearest matching live map item to each Fandom mapper marker.
    // The purple kiss bushes are next to the giant mushroom.
    let markers = [
        (1079, 127 * 256 + 92, 128 * 256 + 83, -7),
        (3647, 129 * 256 + 115, 128 * 256 + 115, -7),
        (7106, 126 * 256 + 140, 121 * 256 + 103, -8),
        (390, 125 * 256 + 86, 127 * 256 + 76, -7),
        (7261, 126 * 256 + 102, 122 * 256 + 11, -3),
        (3753, 127 * 256 + 216, 128 * 256 + 6, -7),
        (3920, 127 * 256 + 216, 128 * 256 + 6, -7),
    ];
    let mut targets = std::collections::BTreeMap::<u16, (u32, Position)>::new();
    let mut palette = None;
    let npcs = oteryn_world_bundle::bundle::visit(&bytes, |manifest, sector| {
        let ids = palette.get_or_insert_with(|| {
            let mut ids = vec![None; manifest.palette.len()];
            for (index, entry) in manifest.palette.iter().enumerate() {
                for &(appearance, x, y, z) in &markers {
                    if entry.key == format!("oteryn:item.tibia.i{appearance}") {
                        ids[index] = Some((appearance, x, y, z));
                    }
                }
            }
            ids
        });
        for tile in sector.tiles {
            for item in tile.items.iter().filter(|item| item.depth == 0) {
                let Some((appearance, x, y, z)) = ids[item.palette as usize] else {
                    continue;
                };
                if sector.floor != z {
                    continue;
                }
                let distance = u32::from(tile.x.abs_diff(x)) + u32::from(tile.y.abs_diff(y));
                if targets
                    .get(&appearance)
                    .is_none_or(|(best, _)| distance < *best)
                {
                    targets.insert(
                        appearance,
                        (
                            distance,
                            Position {
                                x: tile.x,
                                y: tile.y,
                                floor: sector.floor,
                            },
                        ),
                    );
                }
            }
        }
        Ok(())
    })?
    .npcs;
    let hill = targets.get(&1079).ok_or("Tiquanda ant hill")?.1;
    let mast = world::callback("ice-islands/ship-mast")?
        .selector
        .native
        .ok_or("mast")?;
    let mut seals = Vec::new();
    // Published Tyrsung group. Some are surrounded by water or other seals.
    for id in 134..=185 {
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
        "oteryn:npc.lurik",
        "oteryn:npc.nor",
        "oteryn:npc.a_restless_soul",
        "oteryn:npc.rose",
    ];
    let [
        musher,
        dog,
        shaman,
        witch,
        kennels,
        society,
        camp,
        ghost,
        florist,
    ] = contacts.map(|key| {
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
    let (society, camp, ghost) = (society?, camp?, ghost?);
    let florist = florist?;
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
    let object =
        |name: &str| -> TestResult<oteryn_gameplay_quests::quest::world_callbacks::NativeSelector> {
            world::callback(name)?
                .selector
                .native
                .ok_or_else(|| format!("missing {name}").into())
        };
    let altar = object("ice-islands/helheim-altar")?;
    let note = object("ice-islands/tylaf-note")?;
    let mut obelisks = Vec::new();
    for i in 1..=4 {
        obelisks.push(object(&format!("ice-islands/obelisk-{i}"))?);
    }
    sites.extend([society, camp, ghost, florist, altar.position, note.position]);
    sites.extend(obelisks.iter().map(|o| o.position));
    sites.extend(targets.values().map(|(_, at)| *at));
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
    super::shards_research_fixtures::enable_native_views(owner, admitted)?;
    super::qd_world_fixtures::select_talk_capabilities(
        owner,
        admitted,
        &[oteryn_protocol_oteryn::world_spatial::CAPABILITY_PACED_MOVEMENT_V1],
    )?;
    // Chat accepts its book once. Install the server's reward speakers before
    // Sven's smaller two-NPC fixture, or Nor cannot open a conversation.
    {
        use crate::content::{NpcDataCatalogue, npc_catalogue_preproduction_limits};
        use crate::gameplay_transport::npc_talk::NpcTalkBook;
        use oteryn_gameplay_quests::quest::{authored_bindings, npc_rules, reward_callbacks};
        let catalogue = NpcDataCatalogue::load(
            std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content")),
            std::ffi::OsStr::new("world"),
            npc_catalogue_preproduction_limits(),
        )
        .map_err(debug)?;
        let model = catalogue.service_model_for_project().map_err(debug)?;
        let programs = npc_rules::NpcRuleCatalog::runtime().map_err(debug)?;
        let authored = authored_bindings::native_dialogue_npcs().map_err(debug)?;
        let rewards = reward_callbacks::load().map_err(debug)?;
        let speakers = programs
            .programs()
            .iter()
            .flat_map(|p| p.document.rules.iter().map(|r| r.npc.as_str()))
            .chain(
                rewards
                    .iter()
                    .filter(|r| r.carried_item.is_none())
                    .map(|r| r.npc.as_str()),
            )
            .chain(authored.iter().map(String::as_str))
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect::<Vec<_>>();
        let book = NpcTalkBook::from_model_with_native_quests(&model, &speakers);
        for key in contacts {
            assert!(book.get(key).is_some(), "missing quest speaker {key}");
        }
        let tyrsung = book
            .get("oteryn:npc.buddel")
            .ok_or("Buddel")?
            .travel_routes
            .iter()
            .find(|route| route.route.key == "tyrsung")
            .ok_or("Buddel to Tyrsung")?;
        let gates = &tyrsung.route.required_quest_tracks;
        assert!(gates.iter().any(|r| r.track
            == "oteryn:quest-progress/quest/u8_0/barbarian_test/questline"
            && r.minimum == 8));
        assert!(gates.iter().any(|r| r.track
            == "oteryn:quest-progress/quest/u8_0/the_ice_islands/questline"
            && r.minimum == 6
            && r.maximum.is_none()));
        let crystal = rewards
            .iter()
            .find(|r| r.key == "oteryn:quest-reward/waterskin-of-mead-memory-crystal")
            .ok_or("Nor's crystal")?;
        assert!(crystal.matches_keyword("crystal"));
        let finale = rewards
            .iter()
            .find(|r| r.key == "oteryn:quest-reward/l5-norseman-base")
            .ok_or("Hjaern's finale")?;
        assert_eq!(finale.reply.len(), 4);
        assert!(finale.reply[1].contains("frostheart shards"));
        owner.states.chat.install_npc_talk(Arc::new(book));
    }
    // This shared trial also exercises old definition hashes. All stage changes
    // are earned by talk, shop, drink and map use, including the mammoth report.
    Box::pin(trials::journey(owner, admitted, h))
        .await
        .map_err(|e| format!("Barbarian trials: {e}"))?;
    {
        let mut runtime = owner.runtime.lock().await;
        for key in ["oteryn:npc.sven", "oteryn:npc.dankwart"] {
            runtime.remove_dynamic_npc(key).map_err(debug)?;
        }
    }
    let [
        iskan,
        sniffler,
        hjaern,
        siflind,
        nilsor,
        lurik,
        nor,
        soul,
        rose,
    ] = install_published(owner, admitted, contacts, &npcs).await?;
    super::nihaka_fixtures::carried_prerequisites(owner, admitted, start, &[3577, 3456]).await?;
    macro_rules! stage {
        ($name:literal,$value:expr) => {{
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
            );
            eprintln!("Ice Islands {} = {}", $name, $value);
        }};
    }
    macro_rules! try_approach {
        ($site:expr) => {{
            let site = $site;
            owner.clock_origin -= crate::gameplay_transport::map_door::WORLD_USE_WITH_COOLDOWN;
            let mut reached = false;
            for (x, y) in [
                (site.x, site.y + 1),
                (site.x - 1, site.y),
                (site.x + 1, site.y),
                (site.x, site.y - 1),
                (site.x - 1, site.y - 1),
                (site.x + 1, site.y - 1),
                (site.x - 1, site.y + 1),
                (site.x + 1, site.y + 1),
            ] {
                if travel(owner, admitted, Position { x, y, ..site })
                    .await
                    .is_ok()
                {
                    reached = true;
                    break;
                }
            }
            reached
        }};
    }
    macro_rules! approach {
        ($site:expr) => {{
            let site = $site;
            assert!(try_approach!(site), "no walkable approach to {site:?}");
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
    speak(owner, admitted, iskan, &["hi", "passage", "yes"]).await?;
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
            owner.clock_origin -= crate::gameplay_transport::map_door::WORLD_USE_WITH_COOLDOWN;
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
                UseDisposition::NothingToUse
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
    speak(owner, admitted, siflind, &["hi"]).await?;
    let ignored = super::classic_quests_fixtures::talk_expecting(
        owner,
        admitted,
        siflind,
        10_000,
        "yes",
        oteryn_protocol_oteryn::npc_service::NpcIntentDisposition::Ok,
    )
    .await?;
    assert!(
        ignored.is_empty(),
        "unexpected second jug reply: {ignored:?}"
    );
    stage!("mission03", 1);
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
    let mut painted = 0;
    for seal in &seals {
        if !try_approach!(seal.position) {
            continue;
        }
        assert_eq!(
            use_tool(owner, admitted, 7253, seal.position, seal.ordinal, 0).await?,
            UseDisposition::Committed
        );
        painted += 1;
        stage!("mission04", if painted == 3 { 2 } else { 1 });
        assert_eq!(quantity(h, owner, 7253).await?, i64::from(painted < 3));
        if painted == 3 {
            break;
        }
    }
    assert_eq!(painted, 3);
    stage!("questline", 9);
    approach!(witch);
    speak(owner, admitted, siflind, &["hi", "mission"]).await?;
    stage!("questline", 10);
    speak(owner, admitted, siflind, &["hi", "mission"]).await?;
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
        speak(owner, admitted, siflind, &["hi", "mission", "yes"]).await?;
        stage!("questline", stage);
        stage!("mission05", mission);
        assert_eq!(quantity(h, owner, item).await?, 0);
    }
    approach!(kennels);
    speak(owner, admitted, nilsor, &["hi", "mission", "yes"]).await?;
    stage!("mission06", 1);
    stage!("questline", 21);
    approach!(florist);
    let purse = Offering {
        position: florist,
        item: "oteryn:item.tibia.i3031".into(),
        count: 100,
    };
    world::input_item(owner, fence.item_fence(), &purse, 7250, true).await?;
    let before = quantity(h, owner, 3031).await?;
    assert_eq!(quantity(h, owner, 7250).await?, 0);
    speak(owner, admitted, rose, &["hi", "hydra tongue", "no"]).await?;
    assert_eq!(quantity(h, owner, 3031).await?, before);
    assert_eq!(quantity(h, owner, 7250).await?, 0);
    speak(owner, admitted, rose, &["hi", "hydra tongue", "yes"]).await?;
    assert_eq!(quantity(h, owner, 3031).await?, before - 100);
    assert_eq!(quantity(h, owner, 7250).await?, 1);
    stage!("questline", 21);
    approach!(kennels);
    // Prepare Chephan's spoon and knife and the waterskin fee.
    for item in [3468_u32, 3469, 3031] {
        let offer = Offering {
            position: kennels,
            item: format!("oteryn:item.tibia.i{item}"),
            count: if item == 3031 { 25 } else { 1 },
        };
        world::input_item(owner, fence.item_fence(), &offer, u64::from(item), true).await?;
    }
    let gold = quantity(h, owner, 3031).await?;
    speak(owner, admitted, nilsor, &["hi", "waterskin", "yes"]).await?;
    assert_eq!(quantity(h, owner, 3031).await?, gold - 25);
    assert_eq!(quantity(h, owner, 7286).await?, 1);
    for (appearance, tool, ingredient) in [
        (3647, 3469, 7245),
        (7106, 7286, 7246),
        (390, 3468, 7247),
        (7261, 3469, 7248),
        (3753, 3469, 7249),
        (3920, 3468, 7251),
    ] {
        let at = targets.get(&appearance).ok_or("harvest site")?.1;
        approach!(at);
        let ordinal = super::qc_pinned_world::ordinal(
            world
                .base()
                .tile(at.x, at.y, at.floor)
                .ok_or("harvest tile")?,
            appearance,
            None,
        )?;
        assert_eq!(
            use_tool(owner, admitted, tool, at, ordinal, 0).await?,
            UseDisposition::Committed,
            "harvest {ingredient} at {at:?}"
        );
        assert_eq!(quantity(h, owner, ingredient).await?, 1);
        assert_eq!(
            quantity(h, owner, u32::from(tool)).await?,
            i64::from(tool != 7286)
        );
    }
    approach!(kennels);
    for (i, word) in [
        "cactus",
        "water",
        "sulphur",
        "herb",
        "blossom",
        "hydra tongue",
        "spores",
    ]
    .into_iter()
    .enumerate()
    {
        let item = 7245 + u32::try_from(i)?;
        assert_eq!(quantity(h, owner, item).await?, 1);
        speak(owner, admitted, nilsor, &["hi", word, "yes"]).await?;
        stage!("mission06", i64::try_from(i)? + 2);
        stage!("questline", i64::try_from(i)? + 22);
        assert_eq!(quantity(h, owner, item).await?, 0);
    }
    speak(owner, admitted, nilsor, &["hi", "mission"]).await?;
    stage!("questline", 29);
    stage!("mission07", 1);
    approach!(shaman);
    speak(owner, admitted, hjaern, &["hi", "mission", "yes"]).await?;
    stage!("mission07", 2);
    stage!("questline", 30);
    let at = altar.position;
    travel(owner, admitted, Position { y: at.y + 1, ..at }).await?;
    super::classic_quest_native_fixtures::expect_step(
        owner,
        admitted,
        oteryn_protocol_oteryn::world_spatial::StepDirection::North,
        oteryn_protocol_oteryn::world_spatial::StepDisposition::Moved,
    )
    .await?;
    stage!("mission07", 3);
    stage!("questline", 31);
    approach!(shaman);
    speak(owner, admitted, hjaern, &["hi", "mission", "yes"]).await?;
    stage!("questline", 32);
    stage!("mission08", 1);
    approach!(society);
    speak(owner, admitted, lurik, &["hi", "mission", "yes"]).await?;
    stage!("questline", 33);
    stage!("mission08", 2);
    approach!(camp);
    speak(owner, admitted, nor, &["hi", "memory crystal"]).await?;
    stage!("mission08", 3);
    assert_eq!(quantity(h, owner, 7281).await?, 1);
    approach!(society);
    speak(owner, admitted, lurik, &["hi", "mission", "yes"]).await?;
    stage!("mission08", 4);
    stage!("questline", 34);
    assert_eq!(quantity(h, owner, 7281).await?, 0);
    let stamp = progress(
        owner,
        admitted,
        owner.character,
        "oteryn:quest-progress/quest/u8_0/the_ice_islands/memory_crystal",
    )
    .await?;
    assert!(stamp > 0);
    speak(owner, admitted, lurik, &["hi"]).await?;
    super::classic_quests_fixtures::talk_expecting(
        owner,
        admitted,
        lurik,
        10_002,
        "mission",
        oteryn_protocol_oteryn::npc_service::NpcIntentDisposition::Rejected,
    )
    .await?;
    stage!("questline", 34);
    stage!("mission09", 0);
    let handoff = oteryn_gameplay_quests::quest::reward_callbacks::load()?
        .into_iter()
        .find(|r| r.key == "oteryn:quest-reward/waterskin-of-mead-mine-handoff")
        .ok_or("Lurik mine handoff")?;
    let delay = handoff
        .state_ops
        .iter()
        .find_map(|op| match op.from {
            oteryn_gameplay_quests::quest::reward_callbacks::StateCondition::ElapsedAtLeast {
                seconds,
            } => Some(i64::from(seconds)),
            _ => None,
        })
        .ok_or("memory crystal evaluation delay")?;
    assert_eq!(delay, 300);
    // Migration 1002 compares the stored stamp with the database clock. Age the stamp
    // by the full delay instead of waiting five minutes; the refusal above covers "too early".
    super::qengine_outfit_stories_fixtures::seed_quest_prerequisites(
        h,
        owner,
        admitted,
        &[(
            "oteryn:quest-progress/quest/u8_0/the_ice_islands/memory_crystal".into(),
            stamp - delay,
        )],
        71,
    )
    .await?;
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    speak(owner, admitted, lurik, &["hi", "mission"]).await?;
    stage!("questline", 35);
    stage!("mission09", 1);
    stage!("formorgar_mines_door", 1);
    approach!(note.position);
    assert_eq!(
        super::classic_quest_native_fixtures::use_object(
            owner,
            admitted,
            note.position,
            note.ordinal
        )
        .await?,
        UseDisposition::Committed
    );
    assert_eq!(quantity(h, owner, 2820).await?, 1);
    stage!("questline", 36);
    stage!("mission09", 2);
    approach!(shaman);
    speak(owner, admitted, hjaern, &["hi", "tylaf"]).await?;
    stage!("questline", 37);
    stage!("mission10", 1);
    approach!(ghost);
    speak(owner, admitted, soul, &["hi", "story"]).await?;
    stage!("mission10", 2);
    stage!("mission11", 1);
    stage!("questline", 38);
    approach!(shaman);
    speak(owner, admitted, hjaern, &["hi", "mission"]).await?;
    stage!("mission11", 2);
    stage!("mission12", 1);
    stage!("questline", 39);
    for (i, obelisk) in obelisks.iter().enumerate() {
        approach!(obelisk.position);
        assert_eq!(
            use_tool(owner, admitted, 7289, obelisk.position, obelisk.ordinal, 0).await?,
            UseDisposition::Committed
        );
        stage!("mission12", i64::try_from(i)? + 2);
        assert_eq!(quantity(h, owner, 7289).await?, 1);
    }
    approach!(shaman);
    speak(owner, admitted, hjaern, &["hi", "mission"]).await?;
    stage!("questline", 40);
    stage!("mission12", 6);
    stage!("yakchal_door", 1);
    stage!("norseman_outfit", 1);
    assert_eq!(quantity(h, owner, 7289).await?, 0);
    let grants:i64=sqlx::query_scalar("SELECT count(*) FROM game_account_appearance_unlock_receipts WHERE unlock_key='oteryn:outfit.norseman/quest-grant/0'").fetch_one(&h.pool).await?;
    assert_eq!(grants, 1);
    speak(owner, admitted, hjaern, &["hi"]).await?;
    super::classic_quests_fixtures::talk_expecting(
        owner,
        admitted,
        hjaern,
        10_001,
        "mission",
        oteryn_protocol_oteryn::npc_service::NpcIntentDisposition::Rejected,
    )
    .await?;
    stage!("questline", 40);
    stage!("norseman_outfit", 1);
    let after:i64=sqlx::query_scalar("SELECT count(*) FROM game_account_appearance_unlock_receipts WHERE unlock_key='oteryn:outfit.norseman/quest-grant/0'").fetch_one(&h.pool).await?;
    assert_eq!(after, grants);
    Ok(())
}
