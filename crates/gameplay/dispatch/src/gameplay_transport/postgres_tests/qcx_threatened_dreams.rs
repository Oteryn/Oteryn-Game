//! Global dialogue and Fairy Treasure through the fenced NPC and world-object routes.
use super::classic_quests_fixtures::{install_with_offsets, progress, talk, talk_expecting};
use super::fixture::{Harness, debug, id, run};
use super::l6_native_signs_fixtures::relocate;
use super::quest_world_callbacks_fixtures::{input_item, local, wire, world_cells};
use super::rust_lottery_fixtures::exchange;
use super::{
    AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult, prepare_current_session,
};
use crate::foundation::{ChannelContentPin, ChannelRuntimeV1};
use crate::map::view::MapFacts;
use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority, UseCommand};
use oteryn_gameplay_quests::quest::{threatened_dreams as quest, world_callbacks::{Offering, Position}};
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;
use oteryn_protocol_oteryn::world_object::{
    CAPABILITY_ITEM_USE_V1, COMMAND_TYPE_USE_INTENT, MapUseTarget, UseDisposition, UseIntent,
    UseTarget, WorldObjectTarget, decode_use_result, encode_item_use_intent,
};

const MOSAIC: Position = Position {
    x: 32363,
    y: 32416,
    floor: -7,
};
const STONE: &str = "oteryn:quest-progress/quest/u11_40/threatened_dreams/mission04/grumpy_stone";

// Active Threatened Dreams definition measured on the staging base.
const BEFORE_MAP_ASSEMBLY: &str = "270725e5daef3e43c211fc7f6061db2d4af2ccc1ed924bc942bf76240497e96a";
const QUEST: &str = "oteryn:quest.threatened_dreams_quest";
const MAP_PARTS: [&str; 4] = [
    "oteryn:item.tibia.i24943",
    "oteryn:item.tibia.i24944",
    "oteryn:item.tibia.i24945",
    "oteryn:item.tibia.i24946",
];
const COMPLETE_MAP: &str = "oteryn:item.tibia.i24947";
const RAKE: &str = "oteryn:item.tibia.i3452";
const PANPIPES: &str = "oteryn:item.tibia.i2953";
const PANPIPE_SITE: Position = ground(33541, 32245);
const AGARIC: Position = ground(32319, 31701);
const FAIRY_PRESENT: &str = "oteryn:item.tibia.i25302";
const MILK_TOOTH: &str = "oteryn:item.tibia.i25303";
const TOOTH: &str = "oteryn:quest-progress/quest/u11_40/threatened_dreams/mission04/tooth_fairy";
const BEDS: [(Position, &[u16]); 3] = [
    (Position { x: 32391, y: 32220, floor: -6 }, &[2487]),
    (Position { x: 33001, y: 32060, floor: -5 }, &[17533, 2487]),
    (Position { x: 32328, y: 31794, floor: -6 }, &[2487]),
];

// Depth-zero props above the ground in the published World stacks.
const STONES: [(Position, &[u16]); 5] = [
    (ground(32617, 31863), &[25448]),
    (ground(32616, 31864), &[4536, 25449]),
    (ground(32615, 31866), &[4535, 25459]),
    (ground(32620, 31864), &[4538, 4536, 25456]),
    (ground(32619, 31865), &[25454]),
];

const fn ground(x: u16, y: u16) -> Position {
    Position { x, y, floor: -7 }
}

const fn west(site: Position) -> Position {
    Position { x: site.x - 1, ..site }
}


#[test]
fn threatened_dreams_assembles_four_map_parts_and_claims_fairy_treasure_once() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let started = std::time::Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run("qcx-threatened-dreams", || scenario(Journey::Assemble));
    eprintln!(
        "PG qcx_threatened_dreams {:?}, passed={}",
        started.elapsed(),
        result.is_ok()
    );
    result
}

#[test]
fn threatened_dreams_delivers_the_presents_and_earns_each_fragment_before_claiming_the_treasure() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("fairy-treasure-fragments", || scenario(Journey::EarnFragments))
}

#[test]
fn tooth_fairy_trades_the_complete_collection_without_taking_partial_hand_ins() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("tooth-fairy-collection", || {
        scenario(Journey::CollectTeeth)
    })
}

#[test]
fn unlikely_couple_plays_panpipes_and_trades_notes_herb_and_gems_for_light_vessels() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("unlikely-couple-vessels", || {
        scenario(Journey::UnlikelyCouple)
    })
}

#[test]
fn maelyrra_counts_an_enfeebled_silencer_from_a_native_death() -> TestResult {
    super::srvenc_source_deaths_fixtures::scenario("maelyrra_enfeebled_silencer", "enfeebled_silencer")
}

#[test]
fn maelyrra_counts_a_weakened_frazzlemaw_from_a_native_death() -> TestResult {
    super::srvenc_source_deaths_fixtures::scenario("maelyrra_weakened_frazzlemaw", "weakened_frazzlemaw")
}

#[test]
fn maelyrra_records_kroazur_as_the_boss_objective_from_a_native_death() -> TestResult {
    super::srvenc_source_deaths_fixtures::scenario("maelyrra_kroazur", "kroazur")
}

#[test]
fn maelyrra_accepts_two_hundred_mixed_nightmares_and_kroazur_before_opening_the_fairies_assignment() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("maelyrra-nightmare-report", || {
        scenario(Journey::NightmareReport)
    })
}

#[derive(PartialEq, Eq)]
enum Journey {
    Assemble,
    EarnFragments,
    CollectTeeth,
    UnlikelyCouple,
    NightmareReport,
    Kroazur,
    CapturedFairies,
    Barrier,
    SwanCloak,
    GhostlyWolf,
}

fn scenario(journey: Journey) -> TestResult {
    let earn_fragments = journey == Journey::EarnFragments;
    let trigger = MOSAIC;
    // Use the exact source target independently of whether the quest registers it.
    let mut callback = oteryn_gameplay_quests::quest::world_callbacks::load()?
        .into_iter()
        .find(|callback| callback.key.ends_with("behemoth"))
        .ok_or("terrain fixture")?;
    callback.selector.position = Some(trigger);
    callback.selector.appearance = Some(25380);
    callback.selector.unique = None;
    callback.selector.action = None;
    let objects: Vec<_> = STONES
        .into_iter()
        .chain(BEDS)
        .flat_map(|(site, props)| props.iter().map(move |&appearance| (site, appearance)))
        .chain(CAPTURED_FAIRIES.map(|site| (site, 25796)))
        .chain([
            (AGARIC, 25385),
            (KROAZUR_ENTRY, 10840),
            (KROAZUR_EXIT, 10840),
            (MIRROR_STUMP, 25762),
        ])
        .collect();
    let cells: Vec<_> = STONES
        .into_iter()
        .chain(BEDS)
        .map(|(site, _)| west(site))
        .chain(CAPTURED_FAIRIES.map(west))
        .chain([
            west(MIRROR_STUMP),
            west(AGARIC), PANPIPE_SITE, west(KROAZUR_ENTRY), west(KROAZUR_EXIT),
            KROAZUR_LANDING, KROAZUR_POSITION, KROAZUR_RETURN,
        ])
        .collect();
    let appearances = if journey == Journey::CapturedFairies { &[25797][..] } else { &[] };
    let world = world_cells(&callback, trigger, 25380, 1, &objects, appearances, None, &cells)?;
    run(async |admin| {
        let h = Harness::create_with_admission_seed(admin, "quest_world_callbacks", false, false)
            .await?;
        prepare_current_session(&h).await?;
        eprintln!("threatened_dreams fairy treasure: PostgreSQL ready");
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
        let (world, start) = match journey {
            Journey::Barrier => (native_barrier_world(generation)?, BARRIER_CAMP),
            Journey::SwanCloak => (native_swan_world(generation)?, BARRIER_CAMP),
            Journey::GhostlyWolf => (native_ghostly_wolf_world(generation)?, BARRIER_CAMP),
            _ => (world, west(trigger)),
        };
        let cells = world
            .movement_cells(activated.qualified_room().movement_cells())
            .map_err(debug)?;
        let pin = ChannelContentPin::from_activation(
            deps.admitted.world_id,
            1,
            generation.identity().server_artifact_digest(),
            generation.identity().client_artifact_digest(),
            activated.frame_binding().digest(),
            world.map_revision_digest(),
            (
                i32::from(start.x),
                i32::from(start.y),
                -i16::from(start.floor),
            ),
        );
        let room = activated
            .qualified_room()
            .bundle_view(
                cells.clone(),
                activated.frame_binding().digest(),
                world.map_revision_digest(),
                crate::content::NativeEntryStart {
                    x: i32::from(start.x),
                    y: i32::from(start.y),
                    floor: -i16::from(start.floor),
                },
            )
            .ok_or("mosaic bundle room")?;
        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            deps.admitted.world_id,
            deps.admitted.channel_id,
            crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            16,
            pin,
        )
        .map_err(debug)?;
        if journey == Journey::Kroazur {
            use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
            generation
                .native_gameplay()
                .ok_or("native Kroazur generation")?
                .install_companion_policies(&mut runtime)
                .map_err(debug)?;
            runtime.companion_policy("oteryn:creature.kroazur").map_err(debug)?;
        }
        let reservation = runtime
            .reserve_fresh_session(deps.admitted.game_session_id)
            .map_err(debug)?;
        deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        let origin = local(start);
        runtime
            .initialize_pinned_test_position(deps.actor, origin)
            .map_err(debug)?;
        deps.runtime = tokio::sync::Mutex::new(runtime);
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = Some(generation);
        owner.movement_cells = (&cells).into();
        owner.rooms = crate::gameplay_transport::SeamRooms::new(None, Some(&room));
        let quests = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
            .map_err(debug)?;
        if matches!(journey, Journey::CapturedFairies | Journey::Barrier | Journey::SwanCloak | Journey::GhostlyWolf) {
            let log = oteryn_gameplay_quests::quest::log::loader::load_embedded_quest_log(&quests)?;
            owner.quest_log_content = Some(
                crate::gameplay_transport::quest_log::QuestLogLines::new(log.content)
                    .ok_or("Threatened Dreams journal bounds")?,
            );
        }
        owner.quest_catalogue = Some(std::sync::Arc::new(quests.catalogue().clone()));
        let mut admitted = deps.admitted;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        let mut capabilities = vec![
            oteryn_protocol_oteryn::item_view::CAPABILITY_ITEM_VIEW_MOVE_V1,
            oteryn_protocol_oteryn::world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES,
            oteryn_protocol_oteryn::world_interaction::CAPABILITY_WORLD_INTERACTION_V1,
            CAPABILITY_ITEM_USE_V1,
            oteryn_protocol_oteryn::world_map::CAPABILITY_WORLD_MAP_VIEW_V1,
        ];
        if matches!(journey, Journey::CapturedFairies | Journey::Barrier | Journey::SwanCloak | Journey::GhostlyWolf) {
            capabilities.push(oteryn_protocol_oteryn::quest_log::CAPABILITY_QUEST_LOG_V1);
        }
        admitted.continuity.selected_capabilities =
            crate::gameplay_transport::capabilities::SelectedCapabilities::select(
                owner.offered_capabilities(),
                &capabilities,
            )
            .ok_or("Threatened Dreams wire capabilities")?;
        let fence = owner
            .current_quest_fence(admitted.game_session_id)
            .await
            .map_err(|()| "fence")?
            .ok_or("fence")?;
        admitted.item_fence = Some(fence.item_fence());
        sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid, encode($2,'hex')::uuid, 1, NULL, $3, $4, $5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).bind(generation.identity().server_artifact_digest().as_slice())
            .bind(generation.identity().client_artifact_digest().as_slice()).bind(activated.frame_binding().digest().as_slice()).execute(&h.pool).await?;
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
        let native = generation.native_gameplay().ok_or("native")?;
        let template = crate::durability::starter_grant::StarterTemplate {
            definition: crate::durability::item_mint::TypedDefinitionRef {
                family: "Item".into(),
                production_key: "oteryn:item.tibia.i2854".into(),
                revision_ref: "definition-r1".into(),
            },
            ..crate::durability::starter_grant::StarterTemplate::main()
        };
        h.root
            .grant_starter_items(
                &authority,
                &h.node,
                &fence.item_fence(),
                &crate::gameplay_transport::item_ref_admission::NativeItemWeights(native),
                &template,
            )
            .await
            .map_err(debug)?;
        owner.admit_progression_session(&mut admitted).await;
        deps.initialize(&owner).await;
        owner.admit_quest_session(&admitted).await;

        if journey == Journey::Barrier {
            let [alkestios, maelyrra] = install_with_offsets(
                &owner,
                &admitted,
                [quest::ALKESTIOS, "oteryn:npc.maelyrra"],
                Some([(0, -1), (1, -1)]),
            ).await?;
            talk(&mut owner, &admitted, alkestios, 2200, "hi").await?;
            talk(&mut owner, &admitted, alkestios, 2201, "mission").await?;
            talk(&mut owner, &admitted, alkestios, 2202, "yes").await?;
            return restore_feyrist_barrier(&mut owner, &mut admitted, &h, &authority, maelyrra).await;
        }

        if journey == Journey::GhostlyWolf {
            return report_to_the_published_ghostly_wolf(&mut owner, &admitted, &h, &authority).await;
        }
        if journey == Journey::SwanCloak {
            return earn_swan_feather_cloak(&mut owner, &admitted, &h, &authority).await;
        }

        let fairy_key = "oteryn:npc.dancing_fairy";
        let wolf_key = "oteryn:npc.ghostly_wolf";
        let tree_key = "oteryn:npc.tired_tree";
        let [alkestios, aurita, fairy, wolf, tree, stone, tooth_fairy, taegen, maelyrra] = install_with_offsets(
            &owner,
            &admitted,
            [
                quest::ALKESTIOS,
                "oteryn:npc.aurita",
                fairy_key,
                wolf_key,
                tree_key,
                "oteryn:npc.grumpy_stone",
                "oteryn:npc.tooth_fairy",
                "oteryn:npc.taegen",
                "oteryn:npc.maelyrra",
            ],
            Some([(0, 1), (1, 1), (2, 1), (3, 1), (4, 1), (1, -1), (2, -1), (3, -1), (4, -1)]),
        )
        .await?;

        let early = use_site(&mut owner, &admitted, MOSAIC, 2199).await?;
        talk(&mut owner, &admitted, alkestios, 2200, "hi").await?;
        let offer = talk(&mut owner, &admitted, alkestios, 2201, "mission").await?;
        talk(&mut owner, &admitted, alkestios, 2202, "yes").await?;
        let animals = progress(&owner, &admitted, &authority, quest::ANIMALS).await?;

        talk(&mut owner, &admitted, aurita, 2203, "hi").await?;
        talk(&mut owner, &admitted, aurita, 2204, "mission").await?;
        talk(&mut owner, &admitted, aurita, 2205, "yes").await?;
        talk(&mut owner, &admitted, fairy, 2206, "hi").await?;
        let instructions = talk(&mut owner, &admitted, fairy, 2207, "fishtail").await?;
        let couple = progress(&owner, &admitted, &authority,
            "oteryn:quest-progress/crystalserver/quest/u11_40/threatened_dreams/mission03/unlikely_couple").await?;

        if journey == Journey::UnlikelyCouple {
            return help_the_unlikely_couple(&mut owner, &mut admitted, &h, &authority, [aurita, taegen]).await;
        }

        if journey == Journey::Kroazur {
            return exercise_kroazur_room(&mut owner, &mut admitted, &h, &authority, maelyrra).await;
        }
        if journey == Journey::CapturedFairies {
            return release_the_captured_fairies(&mut owner, &admitted, &h, &authority, maelyrra).await;
        }
        if journey == Journey::NightmareReport {
            return report_the_nightmare_hunt(&mut owner, &admitted, &h, &authority, maelyrra).await;
        }

        // Resume at the item-dependent prerequisites so only the NPC
        // commands below can commit the transitions under test.
        let tree_track =
            "oteryn:quest-progress/quest/u11_40/threatened_dreams/mission04/tired_tree";
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        for (track, value) in [(quest::ANIMALS, 9_i64), (TOOTH, 2)]
            .into_iter().filter(|(track, _)| !earn_fragments || *track != TOOTH)
        {
            sqlx::query("INSERT INTO game_character_quest_tracks(character_id,track_key,quest_key,value,committed_character_revision) SELECT character_id,$2,$3,$4,character_revision FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid ON CONFLICT(character_id,track_key) DO UPDATE SET value=EXCLUDED.value,committed_character_revision=EXCLUDED.committed_character_revision")
                .bind(id(41).as_slice())
                .bind(track)
                .bind(QUEST)
                .bind(value)
                .execute(&mut *tx).await?;
        }
        tx.commit().await?;
        owner
            .refresh_quest_session(admitted.game_session_id, false)
            .await;

        if journey == Journey::CollectTeeth {
            return trade_collected_teeth(&mut owner, &admitted, &h, tooth_fairy).await;
        }

        talk(&mut owner, &admitted, wolf, 2208, "hi").await?;
        let peace = talk(&mut owner, &admitted, wolf, 2209, "whelp").await?;
        let wolf_stage = progress(&owner, &admitted, &authority, quest::ANIMALS).await?;

        if earn_fragments {
            deliver_tooth_fairy_presents(&mut owner, &mut admitted, &authority, &h, tooth_fairy)
                .await?;
        }

        talk(&mut owner, &admitted, tree, 2210, "hi").await?;
        let map = talk(&mut owner, &admitted, tree, 2211, "map").await?;
        talk(&mut owner, &admitted, tree, 2212, "yes").await?;
        let tree_stage = progress(&owner, &admitted, &authority, tree_track).await?;

        assert_ne!(use_site(&mut owner, &admitted, MOSAIC, 2213).await?, UseDisposition::Committed);
        if journey == Journey::Assemble {
            // Resume the last chapter from a save made before map assembly shipped.
            let mut tx = h.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role=replica")
                .execute(&mut *tx)
                .await?;
            let saved = sqlx::query(
                "UPDATE game_character_quest_states SET definition_hash=decode($3,'hex')
                 WHERE character_id=encode($1,'hex')::uuid AND quest_key=$2",
            )
            .bind(id(41).as_slice())
            .bind(QUEST)
            .bind(BEFORE_MAP_ASSEMBLY)
            .execute(&mut *tx)
            .await?;
            assert_eq!(saved.rows_affected(), 1);
            tx.commit().await?;
            owner.refresh_quest_session(admitted.game_session_id, false).await;
        }

        let part_definition = native
            .item_index()
            .and_then(|index| index.definition_ref("Item", MAP_PARTS[0], "definition-r1"))
            .ok_or("map part definition")?;
        let assemble = encode_item_use_intent(&UseIntent {
            target: UseTarget::Item(std::num::NonZeroU64::MIN),
            use_with: None,
            use_with_map_item: None,
            use_with_position: None,
        })
        .map_err(debug)?;
        let part_position = Position { x: MOSAIC.x - 1, ..MOSAIC };
        if earn_fragments {
            input_item(
                &owner,
                fence.item_fence(),
                &Offering { position: part_position, item: RAKE.into(), count: 1 },
                2,
                true,
            )
            .await?;
            earn_map_fragments(&mut owner, &mut admitted, &h, &authority, [tree, stone]).await?;
        }
        for (index, item) in MAP_PARTS.into_iter().enumerate().filter(|_| !earn_fragments) {
            input_item(
                &owner,
                fence.item_fence(),
                &Offering { position: part_position, item: item.into(), count: 1 },
                u64::try_from(index)? + 1,
                true,
            )
            .await?;
            if index == 2 {
                let command = admitted.continuity.next_command_id;
                let (session, refused, _) =
                    exchange(&owner, admitted, command, &assemble, Some(part_definition), None).await?;
                admitted = session;
                assert_ne!(refused, UseDisposition::Committed);
                for part in &MAP_PARTS[..3] {
                    assert_eq!(quantity(&h, part).await?, 1);
                }
                assert_eq!(quantity(&h, COMPLETE_MAP).await?, 0);
                assert_eq!(progress(&owner, &admitted, &authority, STONE).await?, 0);
            }
        }
        let command = admitted.continuity.next_command_id;
        let (session, assembled, exact_use) =
            exchange(&owner, admitted, command, &assemble, Some(part_definition), None).await?;
        admitted = session;
        assert_eq!(assembled, UseDisposition::Committed, "ordinary carried USE assembles the Fairy Treasure map");
        let (session, replay, _) = exchange(&owner, admitted, command, &exact_use, None, None).await?;
        admitted = session;
        assert_eq!(replay, UseDisposition::Committed);
        for part in MAP_PARTS {
            assert_eq!(quantity(&h, part).await?, 0);
        }
        assert_eq!(quantity(&h, COMPLETE_MAP).await?, 1);
        assert_eq!(progress(&owner, &admitted, &authority, STONE).await?, 4);

        let claimed = use_site(&mut owner, &admitted, MOSAIC, 2214).await?;
        let repeated = use_site(&mut owner, &admitted, MOSAIC, 2215).await?;
        let treasure: Vec<(String, i64)> = sqlx::query_as("SELECT definition_production_key,sum(quantity)::bigint FROM game_item_instances WHERE lifecycle=1 AND definition_production_key IN ('oteryn:item.tibia.i24390','oteryn:item.tibia.i25698','oteryn:item.tibia.i25737') GROUP BY definition_production_key ORDER BY definition_production_key")
            .fetch_all(&h.pool).await?;

        assert_ne!(
            early,
            UseDisposition::Committed,
            "the map must be assembled"
        );
        assert_eq!(
            (
                claimed,
                repeated,
                progress(&owner, &admitted, &authority, STONE).await?,
                [animals, couple, wolf_stage, tree_stage],
            ),
            (
                UseDisposition::Committed,
                UseDisposition::Rejected,
                5,
                [1, 2, 10, 1]
            ),
            "Global dialogue advances each route and the mosaic pays exactly once",
        );
        assert_eq!(
            treasure,
            vec![
                ("oteryn:item.tibia.i24390".into(), 5),
                ("oteryn:item.tibia.i25698".into(), 1),
                ("oteryn:item.tibia.i25737".into(), 5),
            ]
        );
        assert_eq!(
            (
                offer.as_slice(),
                instructions.as_slice(),
                peace.as_slice(),
                map.as_slice()
            ),
            (
                quest::reply(quest::ALKESTIOS, 80).ok_or("offer")?,
                quest::reply(fairy_key, 58).ok_or("instructions")?,
                quest::reply(wolf_key, 74).ok_or("peace")?,
                quest::reply(tree_key, 66).ok_or("map offer")?,
            ),
        );
        Ok(())
    })
}

const KROAZUR_ENTRY: Position = Position {
    x: 33619,
    y: 32304,
    floor: -9,
};
const KROAZUR_EXIT: Position = Position {
    x: 33591,
    y: 32321,
    floor: -10,
};
const KROAZUR_RETURN: Position = Position {
    x: 33619,
    y: 32306,
    floor: -9,
};
const KROAZUR_LANDING: Position = Position {
    x: 33591,
    y: 32315,
    floor: -10,
};
const KROAZUR_POSITION: Position = Position {
    x: 33591,
    y: 32305,
    floor: -10,
};

#[test]
fn kroazur_room_needs_access_and_throttles_reentry_after_timed_ejection() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("kroazur-room", || {
        scenario(Journey::Kroazur)
    })
}

async fn exercise_kroazur_room(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    authority: &crate::durability::character_authority::ReconciledCharacterAuthority<'_, '_>,
    maelyrra: oteryn_protocol_oteryn::world_spatial_entities::EntityRef,
) -> TestResult {
    let actor = admitted.runtime_actor.ok_or("player actor")?;
    let session = admitted.game_session_id;
    let start = west(KROAZUR_ENTRY);
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(|()| "quest fence")?
        .ok_or("quest fence")?;
    owner
        .runtime
        .lock()
        .await
        .bind_attacker_lease(
            actor,
            session,
            crate::foundation::CharacterLease::new(
                crate::foundation::CharacterId::decode(fence.character_id.as_bytes())
                    .map_err(debug)?,
                fence.character_lease_generation,
            )
            .map_err(debug)?,
        )
        .map_err(debug)?;
    let read_position = |runtime: tokio::sync::MutexGuard<'_, ChannelRuntimeV1>| {
        runtime
            .read_actor_position(actor)
            .map(|snapshot| snapshot.position())
            .map_err(debug)
    };
    h.root.set_test_quest_clock(1_700_000_000)?;

    relocate(owner, actor, session, start).await?;
    step_east(owner, admitted).await?;
    assert_eq!(
        read_position(owner.runtime.lock().await)?,
        local(start),
        "access is required"
    );

    relocate(owner, actor, session, west(MOSAIC)).await?;
    talk(owner, admitted, maelyrra, 2450, "hi").await?;
    talk(owner, admitted, maelyrra, 2451, "mission").await?;
    talk(owner, admitted, maelyrra, 2452, "yes").await?;
    assert_eq!(progress(owner, admitted, authority,
        "oteryn:quest-progress/crystalserver/quest/u11_40/threatened_dreams/mission02/kroazur_access"
    ).await?, 1);

    relocate(owner, actor, session, start).await?;
    step_east(owner, admitted).await?;
    assert_eq!(
        read_position(owner.runtime.lock().await)?,
        local(KROAZUR_LANDING)
    );
    let defender = |runtime: tokio::sync::MutexGuard<'_, ChannelRuntimeV1>| -> TestResult<_> {
        let mut matches = runtime
            .positioned_melee_census()
            .map_err(debug)?
            .into_iter()
            .filter(|(_, at, session)| {
                session.is_none() && at.position() == local(KROAZUR_POSITION)
            });
        let first = matches.next().map(|(actor, _, _)| actor);
        assert!(matches.next().is_none(), "a visit has one Kroazur");
        Ok(first)
    };
    assert!(
        defender(owner.runtime.lock().await)?.is_some(),
        "the encounter publishes its defender at the source position"
    );
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(std::time::Duration::from_secs(590))
        .ok_or("before ejection")?;
    owner.drain_quest_encounter_deadlines().await;
    assert_eq!(
        read_position(owner.runtime.lock().await)?,
        local(KROAZUR_LANDING)
    );
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(std::time::Duration::from_secs(11))
        .ok_or("ejection deadline")?;
    owner.drain_quest_encounter_deadlines().await;
    assert_eq!(
        read_position(owner.runtime.lock().await)?,
        local(KROAZUR_RETURN)
    );
    assert_eq!(defender(owner.runtime.lock().await)?, None);

    h.root.advance_test_quest_clock(7199)?;
    relocate(owner, actor, session, start).await?;
    step_east(owner, admitted).await?;
    assert_eq!(
        read_position(owner.runtime.lock().await)?,
        local(start),
        "the two-hour cooldown survives the ejection"
    );
    h.root.advance_test_quest_clock(1)?;
    step_east(owner, admitted).await?;
    assert_eq!(
        read_position(owner.runtime.lock().await)?,
        local(KROAZUR_LANDING)
    );

    let abandoned = defender(owner.runtime.lock().await)?.ok_or("second Kroazur")?;
    relocate(owner, actor, session, west(KROAZUR_EXIT)).await?;
    step_east(owner, admitted).await?;
    assert_eq!(
        read_position(owner.runtime.lock().await)?,
        local(KROAZUR_RETURN)
    );

    h.root.advance_test_quest_clock(7200)?;
    relocate(owner, actor, session, start).await?;
    step_east(owner, admitted).await?;
    assert_eq!(
        read_position(owner.runtime.lock().await)?,
        local(KROAZUR_LANDING)
    );
    let replacement = defender(owner.runtime.lock().await)?.ok_or("third Kroazur")?;
    assert_ne!(replacement, abandoned, "a new visit replaces the abandoned defender");
    assert!(!owner.runtime.lock().await.contains_live_creature(abandoned));
    Ok(())
}

async fn step_east(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult {
    use oteryn_protocol_oteryn::world_spatial::{
        COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT, StepDirection, encode_step_intent,
    };
    owner.clock_origin -= std::time::Duration::from_secs(2);
    wire(
        owner,
        admitted,
        admitted.continuity.next_command_id,
        COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
        encode_step_intent(StepDirection::East),
    )
    .await?;
    Ok(())
}

const CAPTURED_FAIRIES: [Position; 5] = [
    Position {
        x: 33576,
        y: 32185,
        floor: -8,
    },
    Position {
        x: 33621,
        y: 32214,
        floor: -8,
    },
    Position {
        x: 33559,
        y: 32203,
        floor: -9,
    },
    Position {
        x: 33505,
        y: 32286,
        floor: -8,
    },
    Position {
        x: 33440,
        y: 32217,
        floor: -8,
    },
];
const MIRROR_STUMP: Position = Position {
    x: 33594,
    y: 32214,
    floor: -9,
};

#[test]
fn maelyrra_requires_five_distinct_fairy_releases_and_the_hidden_mirror() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("captured-fairies", || {
        scenario(Journey::CapturedFairies)
    })
}

async fn release_the_captured_fairies(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    h: &Harness,
    authority: &crate::durability::character_authority::ReconciledCharacterAuthority<'_, '_>,
    maelyrra: oteryn_protocol_oteryn::world_spatial_entities::EntityRef,
) -> TestResult {
    const PHASE: &str = "oteryn:quest-progress/crystalserver/quest/u11_40/threatened_dreams/mission02/nightmare_intruders";
    const FAIRIES: &str = "oteryn:quest-progress/crystalserver/quest/u11_40/threatened_dreams/mission02/fairies_counter";
    const MIRROR: &str = "oteryn:item.tibia.i25729";
    let actor = admitted.runtime_actor.ok_or("actor")?;
    let session = admitted.game_session_id;
    let first = CAPTURED_FAIRIES[0];
    relocate(owner, actor, session, west(first)).await?;
    assert_ne!(
        use_site(owner, admitted, first, 2640).await?,
        UseDisposition::Committed
    );
    relocate(owner, actor, session, west(MIRROR_STUMP)).await?;
    assert_ne!(
        use_site(owner, admitted, MIRROR_STUMP, 2641).await?,
        UseDisposition::Committed
    );
    assert_eq!(quantity(h, MIRROR).await?, 0);
    relocate(owner, actor, session, west(MOSAIC)).await?;
    super::qengine_outfit_stories_fixtures::seed_quest_prerequisites(
        h,
        owner,
        admitted,
        &[(PHASE.into(), 2)],
        0xb3,
    )
    .await?;
    owner.refresh_quest_session(admitted.game_session_id, false).await;
    talk(owner, admitted, maelyrra, 2642, "hi").await?;
    talk(owner, admitted, maelyrra, 2643, "mission").await?;
    talk(owner, admitted, maelyrra, 2644, "yes").await?;
    talk(owner, admitted, maelyrra, 2645, "yes").await?;
    assert_eq!(progress(owner, admitted, authority, PHASE).await?, 3);

    for (index, site) in CAPTURED_FAIRIES.into_iter().enumerate() {
        relocate(owner, actor, session, west(site)).await?;
        let command = 2650 + u64::try_from(index)?;
        assert_eq!(
            use_site(owner, admitted, site, command).await?,
            UseDisposition::Committed
        );
        assert_eq!(
            progress(owner, admitted, authority, FAIRIES).await?,
            i64::try_from(index)? + 1
        );
        if index == 0 {
            let free_fairy = owner
                .active_generation
                .and_then(|generation| generation.native_gameplay())
                .ok_or("native fairy generation")?
                .item_profiles()
                .find(|profile| {
                    profile.production_definition.production_key == "oteryn:item.tibia.i25797"
                })
                .ok_or("published free fairy profile")?;
            assert_eq!(free_fairy.attributes.blocks_movement, Some(true));
            assert!(!free_fairy.admission.materializable);

            let map = owner.bundle_map().ok_or("captured fairy map")?;
            let position = crate::map::overlay::TilePos {
                x: site.x,
                y: site.y,
                floor: site.floor,
            };
            let tile = map
                .overlay
                .base()
                .tile(site.x, site.y, site.floor)
                .ok_or("captured fairy tile")?;
            let object = tile
                .ids()
                .iter()
                .zip(tile.depths())
                .filter(|(_, depth)| **depth == 0)
                .nth(1)
                .map(|(&id, _)| id)
                .ok_or("captured fairy placement")?;
            let appearance = || {
                map.facts
                    .base_entry(position, 1, object)
                    .map(|entry| entry.appearance_id)
                    .ok_or("active fairy appearance")
            };
            assert_eq!(appearance()?, 25797);
            let cues: Vec<_> = map
                .facts
                .movement_effects_since(0)
                .into_iter()
                .filter_map(|(_, at, cue)| (at == position).then_some(cue))
                .collect();
            assert_eq!(cues, [170, 15]);
            let due = map.facts.next_movement_decay_time().ok_or("fairy reset")?;
            let remaining = due.saturating_sub(owner.owner_now().get());
            assert!((29_000_000..=30_000_000).contains(&remaining));
            assert_eq!(map.facts.expire_movement_items(due - 1), 0);
            assert_eq!(map.facts.expire_movement_items(due), 1);
            assert_eq!(appearance()?, 25796);
            assert_eq!(object_target(owner, site, 1)?.expected_revision, 2);
            let before = owner.bundle_map().ok_or("fairy map")?
                .facts.movement_effects_since(0).last().map_or(0, |(sequence, ..)| *sequence);
            assert_eq!(
                use_site(owner, admitted, site, 2660).await?,
                UseDisposition::Committed
            );
            let repeated: Vec<_> = owner.bundle_map().ok_or("fairy map")?
                .facts.movement_effects_since(before).into_iter()
                .filter_map(|(_, at, cue)| (at == position).then_some(cue)).collect();
            assert_eq!(repeated, [170]);
            assert_eq!(object_target(owner, site, 1)?.expected_revision, 2);
            assert_eq!(progress(owner, admitted, authority, FAIRIES).await?, 1);
        }
    }

    relocate(owner, actor, session, west(MOSAIC)).await?;
    talk(owner, admitted, maelyrra, 2661, "hi").await?;
    talk(owner, admitted, maelyrra, 2662, "mission").await?;
    talk(owner, admitted, maelyrra, 2663, "yes").await?;
    assert_eq!(progress(owner, admitted, authority, PHASE).await?, 3);

    relocate(owner, actor, session, west(MIRROR_STUMP)).await?;
    assert_eq!(
        use_site(owner, admitted, MIRROR_STUMP, 2664).await?,
        UseDisposition::Committed
    );
    assert_eq!(quantity(h, MIRROR).await?, 1);
    assert_ne!(
        use_site(owner, admitted, MIRROR_STUMP, 2665).await?,
        UseDisposition::Committed
    );
    assert_eq!(quantity(h, MIRROR).await?, 1);
    relocate(owner, actor, session, west(MOSAIC)).await?;
    talk(owner, admitted, maelyrra, 2666, "hi").await?;
    talk(owner, admitted, maelyrra, 2667, "mission").await?;
    talk(owner, admitted, maelyrra, 2668, "yes").await?;
    assert_eq!(progress(owner, admitted, authority, PHASE).await?, 4);
    talk(owner, admitted, maelyrra, 2669, "yes").await?;
    assert_eq!(progress(owner, admitted, authority, PHASE).await?, 5);
    let description = native_threatened_dreams_journal(owner, *admitted, "Nightmare Intruders", false).await?;
    let description = description.to_ascii_lowercase();
    assert!(description.contains("starlight vial"), "{description}");
    assert!(description.contains("sun catcher"), "{description}");
    Ok(())
}

const NIGHTMARE_PHASE: &str = "oteryn:quest-progress/crystalserver/quest/u11_40/threatened_dreams/mission02/nightmare_intruders";
const BARRIER_CAMP: Position = ground(32367, 32417);
const BLOSSOM_BAG: &str = "oteryn:item.tibia.i25780";

struct LightVesselRoute {
    gathering: Position,
    vessels: [&'static str; 3],
    charges: &'static str,
    minute: u64,
    cue: u16,
    protection: crate::content::ReferenceResistanceKind,
    targets: [(Position, u8); 5],
}

const LIGHT_SITES: [LightVesselRoute; 3] = [
    LightVesselRoute {
        gathering: ground(33518, 32209),
        vessels: [
            "oteryn:item.tibia.i25729",
            "oteryn:item.tibia.i25730",
            "oteryn:item.tibia.i25975",
        ],
        charges: "oteryn:quest-progress/crystalserver/quest/u11_40/threatened_dreams/mission02/charged_moon_mirror",
        minute: 0,
        cue: 73,
        protection: crate::content::ReferenceResistanceKind::Death,
        targets: [
            (ground(33386, 32215), 1),
            (
                Position {
                    x: 33511,
                    y: 32320,
                    floor: -6,
                },
                2,
            ),
            (ground(33518, 32193), 1),
            (ground(33549, 32219), 1),
            (ground(33597, 32182), 1),
        ],
    },
    LightVesselRoute {
        gathering: Position {
            x: 33526,
            y: 32298,
            floor: -4,
        },
        vessels: [
            "oteryn:item.tibia.i25731",
            "oteryn:item.tibia.i25732",
            "oteryn:item.tibia.i25976",
        ],
        charges: "oteryn:quest-progress/crystalserver/quest/u11_40/threatened_dreams/mission02/charged_starlight_vial",
        minute: 0,
        cue: 10,
        protection: crate::content::ReferenceResistanceKind::ManaDrain,
        targets: [
            (ground(33442, 32201), 1),
            (ground(33458, 32299), 1),
            (ground(33562, 32256), 1),
            (ground(33541, 32244), 1),
            (ground(33529, 32187), 1),
        ],
    },
    LightVesselRoute {
        gathering: ground(33508, 32163),
        vessels: [
            "oteryn:item.tibia.i25733",
            "oteryn:item.tibia.i25734",
            "oteryn:item.tibia.i25977",
        ],
        charges: "oteryn:quest-progress/crystalserver/quest/u11_40/threatened_dreams/mission02/charged_sun_catcher",
        minute: 1110,
        cue: 182,
        protection: crate::content::ReferenceResistanceKind::Fire,
        targets: [
            (ground(33419, 32242), 1),
            (ground(33484, 32192), 1),
            (ground(33546, 32155), 1),
            (ground(33547, 32206), 1),
            (ground(33568, 32243), 1),
        ],
    },
];

#[test]
fn maelyrra_repairs_all_fifteen_sources_and_awards_permanent_light_once() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "feyrist-barrier",
        256 << 20,
        || scenario(Journey::Barrier),
    )
}

fn native_barrier_world(
    generation: &crate::content::ActiveGeneration,
) -> TestResult<crate::map::boot::BundleWorld> {
    let native = generation
        .native_gameplay()
        .ok_or("barrier native generation")?;
    super::questpc8_native_slice::world(
        native,
        &[
            (32360, 32414, 32370, 32418, -7),
            (33385, 32214, 33387, 32216, -7),
            (33418, 32241, 33420, 32243, -7),
            (33441, 32200, 33443, 32202, -7),
            (33457, 32298, 33459, 32300, -7),
            (33483, 32154, 33598, 32257, -7),
            (33510, 32319, 33512, 32321, -6),
            (33525, 32297, 33533, 32304, -4),
        ],
        &[],
        crate::map::overlay::TilePos {
            x: BARRIER_CAMP.x,
            y: BARRIER_CAMP.y,
            floor: BARRIER_CAMP.floor,
        },
    )
}

async fn barrier_arrive(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    position: Position,
    direct: bool,
) -> TestResult {
    use crate::content::{CollisionClass, LogicalCell};
    let cells = &owner.movement_cells;
    let approach = [
        (1, 0),
        (0, 1),
        (1, 1),
        (-1, 0),
        (0, -1),
        (-1, -1),
        (1, -1),
        (-1, 1),
    ];
    // The direct-use rectangles all extend south-east of their anchor.
    let candidates = if direct {
        (0..=3).flat_map(|x| (0..=3).map(move |y| (x, y))).collect()
    } else {
        approach.to_vec()
    };
    for (dx, dy) in candidates {
        let at = Position {
            x: position.x.checked_add_signed(dx).ok_or("barrier x")?,
            y: position.y.checked_add_signed(dy).ok_or("barrier y")?,
            floor: position.floor,
        };
        let at_local = local(at);
        if cells.index().lookup(
            cells.scope(),
            LogicalCell {
                x: at_local.x,
                y: at_local.y,
                z: i32::from(at_local.floor),
            },
        ) == Ok(CollisionClass::Walkable)
        {
            return relocate(
                owner,
                admitted.runtime_actor.ok_or("actor")?,
                admitted.game_session_id,
                at,
            )
            .await;
        }
    }
    Err(format!("no walkable approach at {position:?}").into())
}

async fn apply_light(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    vessel: &str,
    target: Option<(Position, u8)>,
    minute: u64,
) -> TestResult<UseDisposition> {
    let source = owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .and_then(|native| native.item_index())
        .and_then(|index| index.definition_ref("Item", vessel, "definition-r1"))
        .ok_or("published light vessel")?;
    let map_target = target
        .map(|(position, ordinal)| object_target(owner, position, ordinal))
        .transpose()?;
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::ItemByDefinition(source),
        use_with: None,
        use_with_map_item: map_target.map(MapUseTarget::Object),
        use_with_position: None,
    })
    .map_err(debug)?;
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(std::time::Duration::from_secs(2))
        .ok_or("clock")?;
    let command = admitted.continuity.next_command_id;
    let result = crate::gameplay_transport::quest_callbacks::threatened_dreams::LIGHT_TEST_TIME
        .scope(
            minute * crate::world_clock::TIBIAN_MINUTE_MS,
            wire(owner, admitted, command, COMMAND_TYPE_USE_INTENT, payload),
        )
        .await?;
    decode_use_result(&result).map_err(debug)
}

async fn restore_feyrist_barrier(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    authority: &crate::durability::character_authority::ReconciledCharacterAuthority<'_, '_>,
    maelyrra: oteryn_protocol_oteryn::world_spatial_entities::EntityRef,
) -> TestResult {
    const COUPLE: &str = "oteryn:quest-progress/quest/u11_40/threatened_dreams/mission03_1";
    assert!(crate::gameplay_transport::npc_command::validate_quest_reward_offers());
    // Resume after the independently exercised captive fairy and Couple hand-offs.
    super::qengine_outfit_stories_fixtures::seed_quest_prerequisites(
        h,
        owner,
        admitted,
        &[(NIGHTMARE_PHASE.into(), 5), (COUPLE.into(), 4)],
        0xb4,
    )
    .await?;
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    let fence = admitted.item_fence.ok_or("item fence")?;
    for (index, route) in LIGHT_SITES.iter().enumerate() {
        let [empty, _, _] = route.vessels;
        input_item(
            owner,
            fence,
            &Offering {
                position: BARRIER_CAMP,
                item: empty.into(),
                count: 1,
            },
            2700 + u64::try_from(index)?,
            true,
        )
        .await?;
    }
    let actor = admitted.runtime_actor.ok_or("actor")?;
    let session = admitted.game_session_id;
    talk(owner, admitted, maelyrra, 2710, "hi").await?;
    talk(owner, admitted, maelyrra, 2711, "mission").await?;
    talk(owner, admitted, maelyrra, 2712, "yes").await?;
    assert_eq!(
        progress(owner, admitted, authority, NIGHTMARE_PHASE).await?,
        6
    );
    assert_ne!(
        apply_light(owner, admitted, LIGHT_SITES[0].vessels[0], None, 0).await?,
        UseDisposition::Committed
    );

    for (index, route) in LIGHT_SITES.iter().enumerate() {
        let LightVesselRoute {
            gathering: site,
            vessels: [empty, charged, permanent],
            charges: track,
            minute: correct,
            ..
        } = *route;
        barrier_arrive(owner, admitted, site, true).await?;
        let wrong = if correct == 0 { 720 } else { 0 };
        assert_ne!(
            apply_light(owner, admitted, empty, None, wrong).await?,
            UseDisposition::Committed
        );
        assert_eq!(quantity(h, empty).await?, 1);
        assert_eq!(quantity(h, charged).await?, 0);
        let cue_before = owner
            .bundle_map()
            .ok_or("light site map")?
            .facts
            .movement_effects_since(0)
            .last()
            .map_or(0, |(sequence, ..)| *sequence);
        assert_eq!(
            apply_light(owner, admitted, empty, None, correct).await?,
            UseDisposition::Committed,
            "gather light at {site:?}"
        );
        assert!(
            owner
                .bundle_map()
                .ok_or("light site map")?
                .facts
                .movement_effects_since(cue_before)
                .into_iter()
                .any(
                    |(_, at, cue)| at == crate::gameplay_transport::quest_callbacks::tile(site)
                        && cue == route.cue
                )
        );

        assert_eq!(quantity(h, empty).await?, 0);
        assert_eq!(quantity(h, charged).await?, 1);
        assert_eq!(quantity(h, permanent).await?, 0);
        assert_eq!(progress(owner, admitted, authority, track).await?, 5);
        if index == 0 {
            relocate(owner, actor, session, BARRIER_CAMP).await?;
            talk(owner, admitted, maelyrra, 2736, "hi").await?;
            let prompt = talk(owner, admitted, maelyrra, 2713, "mission").await?;
            assert!(prompt.iter().any(|line| line.contains("gather the three lights")), "{prompt:?}");
            let reply = talk_expecting(
                owner,
                admitted,
                maelyrra,
                2714,
                "yes",
                NpcIntentDisposition::Rejected,
            )
            .await?;
            assert!(
                reply.iter().any(|line| line.contains("catch the respective lights")),
                "{reply:?}"
            );
            assert_eq!(
                progress(owner, admitted, authority, NIGHTMARE_PHASE).await?,
                6
            );
        }
    }
    relocate(owner, actor, session, BARRIER_CAMP).await?;
    talk(owner, admitted, maelyrra, 2715, "hi").await?;
    talk(owner, admitted, maelyrra, 2716, "mission").await?;
    talk(owner, admitted, maelyrra, 2717, "yes").await?;
    assert_eq!(
        progress(owner, admitted, authority, NIGHTMARE_PHASE).await?,
        7
    );
    let prompt = talk(owner, admitted, maelyrra, 2718, "mission").await?;
    assert!(prompt.iter().any(|line| line.contains("repaired the magical barrier")), "{prompt:?}");
    let refusal = talk(owner, admitted, maelyrra, 2719, "yes").await?;
    assert!(
        refusal
            .iter()
            .any(|line| line.contains("all fifteen arcane sources"))
    );
    assert_eq!(progress(owner, admitted, authority, NIGHTMARE_PHASE).await?, 7);

    for route in &LIGHT_SITES {
        let LightVesselRoute {
            vessels: [empty, charged, _],
            charges: track,
            minute: correct,
            targets: sites,
            ..
        } = *route;
        let wrong = if correct == 0 { 720 } else { 0 };
        for (index, target) in sites.into_iter().enumerate() {
            barrier_arrive(owner, admitted, target.0, false).await?;
            if index == 0 {
                assert_ne!(
                    apply_light(owner, admitted, charged, Some(target), wrong).await?,
                    UseDisposition::Committed
                );
                assert_eq!(progress(owner, admitted, authority, track).await?, 5);
            }
            assert_eq!(
                apply_light(owner, admitted, charged, Some(target), correct).await?,
                UseDisposition::Committed,
                "charge source {target:?}"
            );
            let charges = 4 - i64::try_from(index)?;
            assert_eq!(progress(owner, admitted, authority, track).await?, charges);
            assert_eq!(quantity(h, empty).await?, i64::from(charges == 0));
            assert_eq!(quantity(h, charged).await?, i64::from(charges != 0));
            if index == 0 {
                assert_ne!(
                    apply_light(owner, admitted, charged, Some(target), correct).await?,
                    UseDisposition::Committed
                );
                assert_eq!(progress(owner, admitted, authority, track).await?, charges);
            }
        }
    }
    assert_eq!(quantity(h, BLOSSOM_BAG).await?, 0);
    relocate(owner, actor, session, BARRIER_CAMP).await?;
    talk(owner, admitted, maelyrra, 2720, "hi").await?;
    talk(owner, admitted, maelyrra, 2721, "mission").await?;
    talk(owner, admitted, maelyrra, 2722, "yes").await?;
    assert_eq!(
        progress(owner, admitted, authority, NIGHTMARE_PHASE).await?,
        8
    );
    assert_eq!(quantity(h, BLOSSOM_BAG).await?, 1);
    talk(owner, admitted, maelyrra, 2723, "mission").await?;
    talk_expecting(owner, admitted, maelyrra, 2724, "yes", NpcIntentDisposition::Rejected).await?;
    assert_eq!(quantity(h, BLOSSOM_BAG).await?, 1);
    for (index, route) in LIGHT_SITES.iter().enumerate() {
        let LightVesselRoute {
            gathering: site,
            vessels: [empty, charged, permanent],
            charges: track,
            minute: correct,
            protection,
            ..
        } = *route;
        barrier_arrive(owner, admitted, site, true).await?;
        assert_eq!(
            apply_light(owner, admitted, empty, None, correct).await?,
            UseDisposition::Committed
        );
        assert_eq!(quantity(h, empty).await?, 0);
        assert_eq!(quantity(h, charged).await?, 0);
        assert_eq!(quantity(h, permanent).await?, 1);
        assert_eq!(progress(owner, admitted, authority, track).await?, 0);
        equip_permanent_light(
            owner,
            admitted,
            h,
            permanent,
            protection,
            2730 + 2 * u64::try_from(index)?,
        )
        .await?;
    }
    let description = native_threatened_dreams_journal(owner, *admitted, "Nightmare Intruders", true).await?;
    assert!(description.contains("is safe again"), "{description}");
    Ok(())
}

async fn equip_permanent_light(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    h: &Harness,
    definition: &str,
    kind: crate::content::ReferenceResistanceKind,
    command_id: u64,
) -> TestResult {
    use crate::gameplay_transport::item_move::{EquipmentMove, EquipmentMoveResult};
    use crate::gameplay_transport::item_view::ItemKey;
    use oteryn_protocol_oteryn::item_view::EquipmentSlot;

    let instance: sqlx::types::Uuid = sqlx::query_scalar(
        "SELECT item_instance_id FROM game_item_instances WHERE lifecycle=1 AND definition_production_key=$1",
    )
    .bind(definition)
    .fetch_one(&h.pool)
    .await?;
    let actor = admitted.runtime_actor.ok_or("light bearer")?;
    let session = admitted.game_session_id;
    let item = ItemKey::Instance(*instance.as_bytes());
    for (offset, request) in [
        EquipmentMove::Equip {
            item,
            to: EquipmentSlot::Ammo,
        },
        EquipmentMove::Unequip {
            item,
            from: EquipmentSlot::Ammo,
        },
    ]
    .into_iter()
    .enumerate()
    {
        let fence = owner
            .current_quest_fence(session)
            .await
            .map_err(|()| "light bearer fence")?
            .ok_or("light bearer fence")?;
        assert_eq!(
            crate::gameplay_transport::equipment_move::move_equipment(
                owner,
                actor,
                UseCommand {
                    game_session_id: session,
                    command_id: command_id + u64::try_from(offset)?,
                    item_fence: Some(fence.item_fence())
                },
                request,
            )
            .await,
            EquipmentMoveResult::Committed
        );
        let runtime = owner.runtime.lock().await;
        let spells = owner.states.spell_states.lock().await;
        let state = spells
            .get(&runtime, actor, session)
            .ok_or("light protection owner")?;
        assert_eq!(
            state.equipped_element_protection(kind),
            (offset == 0).then_some(crate::content::ReferenceRationalPercent {
                numerator: 5,
                denominator: 1
            }),
            "{definition} protection must follow EXTRA-slot custody"
        );
    }
    Ok(())
}

async fn native_threatened_dreams_journal(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    mission_name: &str,
    completed: bool,
) -> TestResult<String> {
    super::quest_world_callbacks_fixtures::native_journal_description(
        owner,
        admitted,
        "Threatened Dreams Quest",
        mission_name,
        completed,
    )
    .await
}

const SWAN_FEATHERS: &str = "oteryn:item.tibia.i26181";
const SWAN_CLOAK: &str = "oteryn:item.tibia.i25779";
const SWAN_CLOAK_PHASE: &str =
    "oteryn:quest-progress/quest/u11_40/threatened_dreams/mission05/swan_feather_cloak";
const SWAN_PONDS: [(Position, u8); 8] = [
    (ground(33458, 32291), 2),
    (ground(33495, 32315), 1),
    (ground(33470, 32249), 1),
    (ground(33464, 32228), 1),
    (ground(33531, 32254), 1),
    (ground(33547, 32222), 1),
    (ground(33500, 32191), 1),
    (ground(33591, 32196), 1),
];
const VALINDARA_APPROACH: Position = ground(33506, 32223);
const SAME_SWAN_POND: (Position, u8) = (ground(33533, 32253), 1);

#[test]
fn valindara_weaves_a_cloak_from_one_hundred_feathers_on_personal_pond_cooldowns() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("swan-feather-cloak", || {
        scenario(Journey::SwanCloak)
    })
}

fn native_swan_world(
    generation: &crate::content::ActiveGeneration,
) -> TestResult<crate::map::boot::BundleWorld> {
    let native = generation
        .native_gameplay()
        .ok_or("swan native generation")?;
    super::questpc8_native_slice::world(
        native,
        &[
            (32362, 32413, 32370, 32418, -7),
            (33456, 32290, 33459, 32293, -7),
            (33463, 32227, 33471, 32250, -7),
            (33494, 32314, 33496, 32316, -7),
            (33499, 32190, 33501, 32192, -7),
            (33530, 32221, 33550, 32256, -7),
            (33505, 32221, 33509, 32225, -7),
            (33590, 32195, 33592, 32197, -7),
        ],
        &[],
        crate::map::overlay::TilePos {
            x: BARRIER_CAMP.x,
            y: BARRIER_CAMP.y,
            floor: BARRIER_CAMP.floor,
        },
    )
}

async fn pluck_swan_feathers(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    (position, ordinal): (Position, u8),
    command_id: u64,
) -> TestResult<UseDisposition> {
    barrier_arrive(owner, admitted, position, false).await?;
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(std::time::Duration::from_secs(2))
        .ok_or("clock")?;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "quest fence")?
        .ok_or("quest fence")?;
    Ok(owner
        .use_world_object(
            admitted.runtime_actor.ok_or("actor")?,
            UseCommand {
                game_session_id: admitted.game_session_id,
                command_id,
                item_fence: Some(fence.item_fence()),
            },
            object_target(owner, position, ordinal)?,
        )
        .await
        .disposition)
}

async fn earn_swan_feather_cloak(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    h: &Harness,
    authority: &crate::durability::character_authority::ReconciledCharacterAuthority<'_, '_>,
) -> TestResult {
    use oteryn_protocol_oteryn::chat::ChatLine;
    const COUPLE: &str = "oteryn:quest-progress/crystalserver/quest/u11_40/threatened_dreams/mission03/unlikely_couple";
    const COUPLE_JOURNAL: &str = "oteryn:quest-progress/quest/u11_40/threatened_dreams/mission03_1";
    let actor = admitted.runtime_actor.ok_or("actor")?;
    let session = admitted.game_session_id;
    owner
        .states
        .chat
        .admit(session, "Swan feather collector", owner.owner_now());
    let first_day = 1_700_000_000;
    h.root.set_test_quest_clock(first_day)?;
    assert_ne!(
        pluck_swan_feathers(owner, admitted, SWAN_PONDS[0], 2800).await?,
        UseDisposition::Committed
    );
    assert_eq!(quantity(h, SWAN_FEATHERS).await?, 0);
    super::qengine_outfit_stories_fixtures::seed_quest_prerequisites(
        h,
        owner,
        admitted,
        &[
            (quest::QUESTLINE.into(), 1),
            (COUPLE.into(), 4),
            (COUPLE_JOURNAL.into(), 4),
        ],
        0xb5,
    )
    .await?;
    owner.refresh_quest_session(session, false).await;

    let mut valindara = None;
    let mut command = 2801;
    for (round, ponds) in [&SWAN_PONDS[..], &SWAN_PONDS[..], &SWAN_PONDS[..4]]
        .into_iter()
        .enumerate()
    {
        if round > 0 {
            let earliest = first_day + i64::try_from(round)? * 72_000;
            assert_eq!(h.root.advance_test_quest_clock(71_999)?, earliest - 1);
            assert_ne!(
                pluck_swan_feathers(owner, admitted, SWAN_PONDS[0], command).await?,
                UseDisposition::Committed
            );
            command += 1;
            assert_eq!(h.root.advance_test_quest_clock(1)?, earliest);
        }
        for pond in ponds {
            assert_eq!(
                pluck_swan_feathers(owner, admitted, *pond, command).await?,
                UseDisposition::Committed,
                "pond {:?} opens after its own personal cooldown",
                pond.0
            );
            command += 1;
        }
        if round == 0 {
            assert_ne!(
                pluck_swan_feathers(owner, admitted, SAME_SWAN_POND, command).await?,
                UseDisposition::Committed,
                "multiple placements at the same pond share one cooldown"
            );
            command += 1;
            assert!(owner.states.chat.drain(session).iter().any(|line| {
                matches!(line, ChatLine::Private { text, .. } if text.contains("20 hours and 0 minutes"))
            }));
            assert_eq!(quantity(h, SWAN_FEATHERS).await?, 40);
            let (bytes, _) = super::qc_pinned_world::artifact()?;
            let table = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?.npcs;
            let [npc] = super::classic_quests_fixtures::install_published(
                owner,
                admitted,
                ["oteryn:npc.valindara"],
                &table,
            )
            .await?;
            valindara = Some(npc);
            relocate(owner, actor, session, VALINDARA_APPROACH).await?;
            talk(owner, admitted, npc, 2850, "hi").await?;
            talk(owner, admitted, npc, 2851, "cloak").await?;
            talk_expecting(
                owner,
                admitted,
                npc,
                2852,
                "yes",
                NpcIntentDisposition::Rejected,
            )
            .await?;
            assert_eq!(quantity(h, SWAN_FEATHERS).await?, 40);
            assert_eq!(quantity(h, SWAN_CLOAK).await?, 0);
        }
    }
    assert_eq!(quantity(h, SWAN_FEATHERS).await?, 100);
    let valindara = valindara.ok_or("published Valindara")?;
    relocate(owner, actor, session, VALINDARA_APPROACH).await?;
    talk(owner, admitted, valindara, 2853, "hi").await?;
    talk(owner, admitted, valindara, 2854, "cloak").await?;
    talk(owner, admitted, valindara, 2855, "yes").await?;
    assert_eq!(
        progress(owner, admitted, authority, SWAN_CLOAK_PHASE).await?,
        2
    );
    assert_eq!(quantity(h, SWAN_FEATHERS).await?, 0);
    assert_eq!(quantity(h, SWAN_CLOAK).await?, 1);
    let unsolicited = talk(owner, admitted, valindara, 2856, "yes").await?;
    assert!(
        !unsolicited
            .iter()
            .any(|line| line.contains("Your cloak is ready"))
    );
    assert_eq!(quantity(h, SWAN_CLOAK).await?, 1);

    // A second normal payment verifies the same NPC can start a new order
    // and the claim owner charges the new payment exactly once.
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(|()| "swan cloak quest fence")?
        .ok_or("swan cloak quest fence")?
        .item_fence();
    input_item(
        owner,
        fence,
        &Offering {
            position: VALINDARA_APPROACH,
            item: SWAN_FEATHERS.into(),
            count: 100,
        },
        2857,
        true,
    )
    .await?;
    talk(owner, admitted, valindara, 2858, "swan").await?;
    assert_eq!(
        progress(owner, admitted, authority, SWAN_CLOAK_PHASE).await?,
        2
    );
    talk(owner, admitted, valindara, 2859, "yes").await?;
    assert_eq!(quantity(h, SWAN_FEATHERS).await?, 0);
    assert_eq!(quantity(h, SWAN_CLOAK).await?, 2);
    assert_eq!(
        progress(owner, admitted, authority, SWAN_CLOAK_PHASE).await?,
        2
    );
    let description =
        native_threatened_dreams_journal(owner, *admitted, "The Swan Feather Cloak", true).await?;
    assert!(
        description.contains("received your Swan Feather Cloak"),
        "{description}"
    );
    Ok(())
}

const GHOSTLY_WOLF_APPROACH: Position = ground(33334, 32053);

#[test]
fn ghostly_wolf_accepts_the_whelp_report_at_his_published_placement() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("feyrist-ghostly-wolf", || {
        scenario(Journey::GhostlyWolf)
    })
}

async fn report_to_the_published_ghostly_wolf(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    h: &Harness,
    authority: &crate::durability::character_authority::ReconciledCharacterAuthority<'_, '_>,
) -> TestResult {
    const JOURNAL: &str = "oteryn:quest-progress/quest/u11_40/threatened_dreams/mission01_1";
    let (bytes, _) = super::qc_pinned_world::artifact()?;
    let table = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?.npcs;
    let [wolf] = super::classic_quests_fixtures::install_published(
        owner, admitted, ["oteryn:npc.ghostly_wolf"], &table,
    ).await?;
    super::qengine_outfit_stories_fixtures::seed_quest_prerequisites(
        h,
        owner,
        admitted,
        &[(quest::QUESTLINE.into(), 1), (quest::ANIMALS.into(), 9), (JOURNAL.into(), 9)],
        0xb6,
    ).await?;
    let session = admitted.game_session_id;
    owner.refresh_quest_session(session, false).await;
    relocate(
        owner, admitted.runtime_actor.ok_or("actor")?, session, GHOSTLY_WOLF_APPROACH,
    ).await?;
    talk(owner, admitted, wolf, 2870, "hi").await?;
    let reply = talk(owner, admitted, wolf, 2871, "whelp").await?;
    assert!(!reply.is_empty());
    assert_eq!(progress(owner, admitted, authority, quest::ANIMALS).await?, 10);
    assert_eq!(progress(owner, admitted, authority, JOURNAL).await?, 10);
    native_threatened_dreams_journal(owner, *admitted, "Troubled Animals", false).await?;
    Ok(())
}

fn native_ghostly_wolf_world(
    generation: &crate::content::ActiveGeneration,
) -> TestResult<crate::map::boot::BundleWorld> {
    let native = generation.native_gameplay().ok_or("wolf native generation")?;
    super::questpc8_native_slice::world(
        native,
        &[(32362, 32413, 32370, 32418, -7), (33333, 32051, 33337, 32054, -7)],
        &[],
        crate::map::overlay::TilePos {
            x: BARRIER_CAMP.x,
            y: BARRIER_CAMP.y,
            floor: BARRIER_CAMP.floor,
        },
    )
}

async fn report_the_nightmare_hunt(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    h: &Harness,
    authority: &crate::durability::character_authority::ReconciledCharacterAuthority<'_, '_>,
    maelyrra: oteryn_protocol_oteryn::world_spatial_entities::EntityRef,
) -> TestResult {
    const NPC: &str = "oteryn:npc.maelyrra";
    const PHASE: &str = "oteryn:quest-progress/crystalserver/quest/u11_40/threatened_dreams/mission02/nightmare_intruders";
    const KILLS: [&str; 3] = [
        "oteryn:quest-progress/crystalserver/quest/u11_40/threatened_dreams/mission02/enfeebled_count",
        "oteryn:quest-progress/crystalserver/quest/u11_40/threatened_dreams/mission02/frazzlemaws_count",
        "oteryn:quest-progress/crystalserver/quest/u11_40/threatened_dreams/mission02/kroazur_kill",
    ];
    use super::qengine_outfit_stories_fixtures::seed_quest_prerequisites;

    talk(owner, admitted, maelyrra, 2600, "hi").await?;
    talk(owner, admitted, maelyrra, 2601, "mission").await?;
    talk(owner, admitted, maelyrra, 2602, "yes").await?;
    assert_eq!(progress(owner, admitted, authority, PHASE).await?, 1);

    // Resume two incomplete saves and one eligible save. Creature credit is
    // exercised separately through the native death queue.
    for (index, (counts, phase, reply)) in [
        ([150, 49, 1], 1, 105),
        ([150, 50, 0], 1, 105),
        ([150, 50, 1], 2, 98),
    ]
    .into_iter()
    .enumerate()
    {
        let values = KILLS
            .into_iter()
            .zip(counts)
            .map(|(key, count)| (key.to_owned(), count))
            .collect::<Vec<_>>();
        seed_quest_prerequisites(h, owner, admitted, &values, 0xa7 + u8::try_from(index)?).await?;
        owner.refresh_quest_session(admitted.game_session_id, false).await;
        let command = 2610 + u64::try_from(index)? * 2;
        talk(owner, admitted, maelyrra, command, "mission").await?;
        let response = talk(owner, admitted, maelyrra, command + 1, "yes").await?;
        assert_eq!(progress(owner, admitted, authority, PHASE).await?, phase,
                   "Maelyrra may advance only after 200 mixed kills and Kroazur");
        assert_eq!(response, quest::reply(NPC, reply).ok_or("Maelyrra source reply")?);
    }
    talk(owner, admitted, maelyrra, 2620, "yes").await?;
    assert_eq!(progress(owner, admitted, authority, PHASE).await?, 3,
               "the successful report opens the captured-fairies assignment");
    Ok(())
}

async fn help_the_unlikely_couple(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    authority: &crate::durability::character_authority::ReconciledCharacterAuthority<'_, '_>,
    [aurita, taegen]: [oteryn_protocol_oteryn::world_spatial_entities::EntityRef; 2],
) -> TestResult {
    const COUPLE: &str = "oteryn:quest-progress/quest/u11_40/threatened_dreams/mission03_1";
    const NOTES: &str = "oteryn:item.tibia.i25782";
    const HERB: &str = "oteryn:item.tibia.i5953";
    const VIAL: &str = "oteryn:item.tibia.i25731";
    const CATCHER: &str = "oteryn:item.tibia.i25733";
    const GEMS: [&str; 4] = ["oteryn:item.tibia.i675", "oteryn:item.tibia.i676", "oteryn:item.tibia.i677", "oteryn:item.tibia.i678"];
    let actor = admitted.runtime_actor.ok_or("actor")?;
    let fence = admitted.item_fence.ok_or("item fence")?;
    let position = west(MOSAIC);
    input_item(owner, fence, &Offering { position, item: PANPIPES.into(), count: 1 }, 2500, true).await?;
    let panpipes = owner.active_generation.and_then(|generation| generation.native_gameplay())
        .and_then(|native| native.item_index())
        .and_then(|index| index.definition_ref("Item", PANPIPES, "definition-r1"))
        .ok_or("panpipes definition")?;
    let intent = encode_item_use_intent(&UseIntent {
        target: UseTarget::ItemByDefinition(panpipes),
        use_with: None,
        use_with_map_item: None,
        use_with_position: None,
    }).map_err(debug)?;
    let command = admitted.continuity.next_command_id;
    wire(owner, admitted, command, COMMAND_TYPE_USE_INTENT, intent.clone()).await?;
    assert_eq!(quantity(h, NOTES).await?, 0, "playing away from the island produces no notes");

    relocate(owner, actor, admitted.game_session_id, PANPIPE_SITE).await?;
    owner.clock_origin = owner.clock_origin.checked_sub(std::time::Duration::from_secs(2)).ok_or("clock")?;
    let command = admitted.continuity.next_command_id;
    let result = wire(owner, admitted, command, COMMAND_TYPE_USE_INTENT, intent.clone()).await?;
    assert_eq!(decode_use_result(&result).map_err(debug)?, UseDisposition::Committed);
    assert_eq!(quantity(h, NOTES).await?, 1, "the island's panpipes create the music notes after the fairy's instructions");
    assert_eq!(quantity(h, PANPIPES).await?, 1);
    assert_eq!(progress(owner, admitted, authority, COUPLE).await?, 2);
    owner.clock_origin = owner.clock_origin.checked_sub(std::time::Duration::from_secs(2)).ok_or("clock")?;
    let command = admitted.continuity.next_command_id;
    wire(owner, admitted, command, COMMAND_TYPE_USE_INTENT, intent).await?;
    assert_eq!(quantity(h, NOTES).await?, 1, "a fresh command inside the cooldown awards no second notes");

    relocate(owner, actor, admitted.game_session_id, position).await?;
    talk(owner, admitted, taegen, 2501, "hi").await?;
    talk(owner, admitted, taegen, 2502, "mission").await?;
    assert_eq!(quantity(h, NOTES).await?, 0);
    assert_eq!(progress(owner, admitted, authority, COUPLE).await?, 3);
    talk(owner, admitted, taegen, 2503, "sun catcher").await?;
    talk_expecting(owner, admitted, taegen, 2504, "yes", NpcIntentDisposition::Rejected).await?;
    assert_eq!(progress(owner, admitted, authority, COUPLE).await?, 3);

    input_item(owner, fence, &Offering { position, item: HERB.into(), count: 1 }, 2505, true).await?;
    talk(owner, admitted, taegen, 2506, "sun catcher").await?;
    talk(owner, admitted, taegen, 2507, "yes").await?;
    assert_eq!(quantity(h, HERB).await?, 0);
    assert_eq!(progress(owner, admitted, authority, COUPLE).await?, 4);
    for (index, gem) in GEMS.into_iter().enumerate() {
        input_item(owner, fence, &Offering { position, item: gem.into(), count: if index == 3 { 1 } else { 2 } }, 2510 + u64::try_from(index)?, true).await?;
    }
    talk_expecting(owner, admitted, taegen, 2514, "yes", NpcIntentDisposition::Rejected).await?;
    assert_eq!(quantity(h, GEMS[0]).await?, 2, "a short gem set consumes nothing");
    assert_eq!(quantity(h, CATCHER).await?, 0);
    input_item(owner, fence, &Offering { position, item: GEMS[3].into(), count: 1 }, 2515, true).await?;
    talk(owner, admitted, taegen, 2516, "sun catcher").await?;
    talk(owner, admitted, taegen, 2517, "yes").await?;
    for gem in GEMS {
        assert_eq!(quantity(h, gem).await?, 0);
    }
    assert_eq!(quantity(h, CATCHER).await?, 1);
    talk(owner, admitted, taegen, 2518, "sun catcher").await?;
    assert_eq!(
        talk(owner, admitted, taegen, 2519, "yes").await?,
        ["I already crafted one sun catcher for you."]
    );
    assert_eq!(quantity(h, CATCHER).await?, 1);
    talk(owner, admitted, aurita, 2520, "hi").await?;
    talk(owner, admitted, aurita, 2521, "starlight vial").await?;
    assert_eq!(quantity(h, VIAL).await?, 1);
    assert_eq!(
        talk(owner, admitted, aurita, 2522, "starlight vial").await?,
        ["I already gave you the empty starlight vial."]
    );
    assert_eq!(quantity(h, VIAL).await?, 1, "Aurita gives the vial exactly once");
    Ok(())
}

async fn earn_map_fragments(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    authority: &crate::durability::character_authority::ReconciledCharacterAuthority<'_, '_>,
    [tree, stone]: [oteryn_protocol_oteryn::world_spatial_entities::EntityRef; 2],
) -> TestResult {
    let actor = admitted.runtime_actor.ok_or("actor")?;
    let session = admitted.game_session_id;
    talk_expecting(
        owner,
        admitted,
        tree,
        2220,
        "seeds of life",
        NpcIntentDisposition::Rejected,
    )
    .await?;
    assert_eq!(quantity(h, MAP_PARTS[1]).await?, 0);
    talk(owner, admitted, tree, 2221, "map").await?;
    talk(owner, admitted, tree, 2222, "yes").await?;
    talk(owner, admitted, tree, 2223, "the seeds of life").await?;
    assert_eq!(quantity(h, MAP_PARTS[1]).await?, 1, "telling the story awards the second fragment");
    talk(owner, admitted, tree, 2224, "the seeds of life").await?;
    assert_eq!(quantity(h, MAP_PARTS[1]).await?, 1);

    talk(owner, admitted, stone, 2230, "hi").await?;
    talk(owner, admitted, stone, 2231, "mission").await?;
    talk(owner, admitted, stone, 2232, "yes").await?;
    assert_eq!(progress(owner, admitted, authority, STONE).await?, 1);
    talk(owner, admitted, stone, 2233, "mission").await?;
    assert_eq!(quantity(h, MAP_PARTS[2]).await?, 0);
    relocate(owner, actor, session, west(AGARIC)).await?;
    assert_ne!(use_site(owner, admitted, AGARIC, 2240).await?, UseDisposition::Committed);
    assert_eq!(quantity(h, MAP_PARTS[3]).await?, 0);

    let rake = owner.active_generation.and_then(|generation| generation.native_gameplay())
        .and_then(|native| native.item_index())
        .and_then(|index| index.definition_ref("Item", RAKE, "definition-r1"))
        .ok_or("rake definition")?;
    for (site, props) in STONES {
        relocate(owner, actor, session, west(site)).await?;
        owner.clock_origin = owner
            .clock_origin
            .checked_sub(std::time::Duration::from_secs(2))
            .ok_or("clock")?;
        let payload = encode_item_use_intent(&UseIntent {
            target: UseTarget::ItemByDefinition(rake),
            use_with: None,
            use_with_map_item: Some(MapUseTarget::Object(object_target(owner, site, u8::try_from(props.len())?)?)),
            use_with_position: None,
        }).map_err(debug)?;
        let command_id = admitted.continuity.next_command_id;
        let result = wire(owner, admitted, command_id, COMMAND_TYPE_USE_INTENT, payload).await?;
        assert_eq!(decode_use_result(&result).map_err(debug)?, UseDisposition::Committed, "Rake at {site:?}");
    }
    assert_eq!(quantity(h, RAKE).await?, 1);
    relocate(owner, actor, session, west(MOSAIC)).await?;
    talk(owner, admitted, stone, 2250, "hi").await?;
    talk(owner, admitted, stone, 2251, "mission").await?;
    assert_eq!(progress(owner, admitted, authority, STONE).await?, 2);
    assert_eq!(quantity(h, MAP_PARTS[2]).await?, 1);
    talk_expecting(
        owner,
        admitted,
        stone,
        2252,
        "mission",
        NpcIntentDisposition::Rejected,
    )
    .await?;
    assert_eq!(quantity(h, MAP_PARTS[2]).await?, 1);

    relocate(owner, actor, session, west(AGARIC)).await?;
    assert_eq!(use_site(owner, admitted, AGARIC, 2260).await?, UseDisposition::Committed);
    assert_eq!(progress(owner, admitted, authority, STONE).await?, 3);
    assert_eq!(quantity(h, MAP_PARTS[3]).await?, 1);
    assert_ne!(use_site(owner, admitted, AGARIC, 2261).await?, UseDisposition::Committed);
    assert_eq!(quantity(h, MAP_PARTS[3]).await?, 1);
    relocate(owner, actor, session, west(MOSAIC)).await
}

const COLLECTION_TEETH: [&str; 6] = [
    "oteryn:item.tibia.i10196",
    "oteryn:item.tibia.i22649",
    "oteryn:item.tibia.i9685",
    "oteryn:item.tibia.i5893",
    "oteryn:item.tibia.i10275",
    "oteryn:item.tibia.i22052",
];
const WHITE_PEARL: &str = "oteryn:item.tibia.i3026";
const TOOTHFAIRY_ASSISTANT: &str = "oteryn:achievement/toothfairy_assistant";

async fn trade_collected_teeth(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    h: &Harness,
    tooth_fairy: oteryn_protocol_oteryn::world_spatial_entities::EntityRef,
) -> TestResult {
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "tooth collection fence")?
        .ok_or("tooth collection fence")?;
    talk(owner, admitted, tooth_fairy, 2400, "hi").await?;
    talk(owner, admitted, tooth_fairy, 2401, "cause").await?;
    for (index, tooth) in COLLECTION_TEETH[..5].iter().enumerate() {
        input_item(
            owner,
            fence.item_fence(),
            &Offering { position: west(MOSAIC), item: (*tooth).into(), count: 1 },
            2410 + u64::try_from(index)?,
            true,
        )
        .await?;
    }
    talk_expecting(
        owner,
        admitted,
        tooth_fairy,
        2420,
        "yes",
        NpcIntentDisposition::Rejected,
    )
    .await?;
    for tooth in &COLLECTION_TEETH[..5] {
        assert_eq!(quantity(h, tooth).await?, 1, "a short collection consumes nothing");
    }
    assert_eq!(quantity(h, WHITE_PEARL).await?, 0);

    input_item(
        owner,
        fence.item_fence(),
        &Offering { position: west(MOSAIC), item: COLLECTION_TEETH[5].into(), count: 1 },
        2421,
        true,
    )
    .await?;
    talk(owner, admitted, tooth_fairy, 2422, "yes").await?;
    assert_eq!(quantity(h, WHITE_PEARL).await?, 0, "the refused hand-in closes its topic");
    talk(owner, admitted, tooth_fairy, 2423, "cause").await?;
    talk(owner, admitted, tooth_fairy, 2424, "yes").await?;
    talk(owner, admitted, tooth_fairy, 2425, "yes").await?;
    assert_eq!(quantity(h, WHITE_PEARL).await?, 6, "the complete collection earns six pearls");
    for tooth in COLLECTION_TEETH {
        assert_eq!(quantity(h, tooth).await?, 0);
    }
    let achievements: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_account_achievements WHERE achievement_key=$1",
    )
    .bind(TOOTHFAIRY_ASSISTANT)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(achievements, 1);
    let collection = "oteryn:quest-progress/quest/u11_40/threatened_dreams/mission04/teeth_collection";
    let collected: i64 = sqlx::query_scalar("SELECT value FROM game_character_quest_tracks WHERE track_key=$1")
        .bind(collection)
        .fetch_one(&h.pool)
        .await?;
    assert_eq!(collected, 2);
    Ok(())
}

async fn deliver_tooth_fairy_presents(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    authority: &crate::durability::character_authority::ReconciledCharacterAuthority<'_, '_>,
    h: &Harness,
    tooth_fairy: oteryn_protocol_oteryn::world_spatial_entities::EntityRef,
) -> TestResult {
    let actor = admitted.runtime_actor.ok_or("actor")?;
    let session = admitted.game_session_id;
    talk(owner, admitted, tooth_fairy, 2270, "hi").await?;
    talk_expecting(owner, admitted, tooth_fairy, 2271, "mission", NpcIntentDisposition::Rejected).await?;
    assert_eq!(quantity(h, FAIRY_PRESENT).await?, 0);
    super::qengine_outfit_stories_fixtures::earn_level(owner, admitted, authority, 30).await?;
    talk(owner, admitted, tooth_fairy, 2272, "mission").await?;
    talk(owner, admitted, tooth_fairy, 2273, "yes").await?;
    assert_eq!(quantity(h, FAIRY_PRESENT).await?, 3, "the fairy gives three presents");
    talk_expecting(owner, admitted, tooth_fairy, 2274, "mission", NpcIntentDisposition::Rejected).await?;
    assert_eq!(quantity(h, MAP_PARTS[0]).await?, 0);

    let present = owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .and_then(|native| native.item_index())
        .and_then(|index| index.definition_ref("Item", FAIRY_PRESENT, "definition-r1"))
        .ok_or("present definition")?;
    // Test a duplicate immediately, while the actor still has other presents.
    for (index, (site, stack)) in [BEDS[0], BEDS[0], BEDS[1], BEDS[2]].into_iter().enumerate() {
        relocate(owner, actor, session, west(site)).await?;
        owner.clock_origin = owner
            .clock_origin
            .checked_sub(std::time::Duration::from_secs(2))
            .ok_or("clock")?;
        let payload = encode_item_use_intent(&UseIntent {
            target: UseTarget::ItemByDefinition(present),
            use_with: None,
            use_with_map_item: Some(MapUseTarget::Object(object_target(owner, site, u8::try_from(stack.len())?)?)),
            use_with_position: None,
        })
        .map_err(debug)?;
        let command_id = admitted.continuity.next_command_id;
        let output = wire(owner, admitted, command_id, COMMAND_TYPE_USE_INTENT, payload).await?;
        let disposition = decode_use_result(&output).map_err(debug)?;
        if index == 1 {
            assert_eq!(disposition, UseDisposition::Rejected);
            assert_eq!(quantity(h, FAIRY_PRESENT).await?, 2);
            assert_eq!(quantity(h, MILK_TOOTH).await?, 1);
        } else {
            assert_eq!(disposition, UseDisposition::Committed);
        }
    }
    assert_eq!(quantity(h, FAIRY_PRESENT).await?, 0);
    assert_eq!(quantity(h, MILK_TOOTH).await?, 3);

    relocate(owner, actor, session, west(MOSAIC)).await?;
    talk(owner, admitted, tooth_fairy, 2280, "hi").await?;
    talk(owner, admitted, tooth_fairy, 2281, "mission").await?;
    assert_eq!(quantity(h, MILK_TOOTH).await?, 0);
    assert_eq!(quantity(h, MAP_PARTS[0]).await?, 1);
    talk_expecting(owner, admitted, tooth_fairy, 2282, "mission", NpcIntentDisposition::Rejected).await?;
    assert_eq!(quantity(h, MAP_PARTS[0]).await?, 1);
    Ok(())
}


async fn quantity(h: &Harness, item: &str) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT COALESCE(sum(quantity), 0)::bigint FROM game_item_instances WHERE lifecycle=1 AND definition_production_key=$1",
    )
    .bind(item)
    .fetch_one(&h.pool)
    .await?)
}

async fn use_site(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    site: Position,
    command_id: u64,
) -> TestResult<UseDisposition> {
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(std::time::Duration::from_secs(2))
        .ok_or("clock")?;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "fence")?
        .ok_or("fence")?;
    Ok(owner
        .use_world_object(
            admitted.runtime_actor.ok_or("actor")?,
            UseCommand {
                game_session_id: admitted.game_session_id,
                command_id,
                item_fence: Some(fence.item_fence()),
            },
            object_target(owner, site, 1)?,
        )
        .await
        .disposition)
}

fn object_target(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    site: Position,
    ordinal: u8,
) -> TestResult<WorldObjectTarget> {
    let map = owner.bundle_map().ok_or("fairy treasure map")?;
    let key = oteryn_world_bundle::bundle::placement_key(site.floor, site.x, site.y, ordinal)
        .ok_or("fairy treasure placement")?;
    let mut placement = map.overlay.base().digest().to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    Ok(WorldObjectTarget { placement, expected_revision: map.facts.object_revision(key) })
}
