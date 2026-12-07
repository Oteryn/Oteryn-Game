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
        .chain([(AGARIC, 25385), (KROAZUR_ENTRY, 10840), (KROAZUR_EXIT, 10840)])
        .collect();
    let cells: Vec<_> = STONES
        .into_iter()
        .chain(BEDS)
        .map(|(site, _)| west(site))
        .chain([
            west(AGARIC), PANPIPE_SITE, west(KROAZUR_ENTRY), west(KROAZUR_EXIT),
            KROAZUR_LANDING, KROAZUR_POSITION, KROAZUR_RETURN,
        ])
        .collect();
    let world = world_cells(&callback, trigger, 25380, 1, &objects, &[], None, &cells)?;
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
                i32::from(trigger.x) - 1,
                i32::from(trigger.y),
                -i16::from(trigger.floor),
            ),
        );
        let room = activated
            .qualified_room()
            .bundle_view(
                cells.clone(),
                activated.frame_binding().digest(),
                world.map_revision_digest(),
                crate::content::NativeEntryStart {
                    x: i32::from(trigger.x) - 1,
                    y: i32::from(trigger.y),
                    floor: -i16::from(trigger.floor),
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
        let origin = local(Position {
            x: trigger.x - 1,
            ..trigger
        });
        runtime
            .initialize_pinned_test_position(deps.actor, origin)
            .map_err(debug)?;
        deps.runtime = tokio::sync::Mutex::new(runtime);
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = Some(generation);
        owner.movement_cells = (&cells).into();
        owner.rooms = crate::gameplay_transport::SeamRooms::new(None, Some(&room));
        owner.quest_catalogue = Some(std::sync::Arc::new(
            oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
                .map_err(debug)?
                .catalogue()
                .clone(),
        ));
        let mut admitted = deps.admitted;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.continuity.selected_capabilities =
            crate::gameplay_transport::capabilities::SelectedCapabilities::select(
                owner.offered_capabilities(),
                &[
                    oteryn_protocol_oteryn::item_view::CAPABILITY_ITEM_VIEW_MOVE_V1,
                    oteryn_protocol_oteryn::world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES,
                    oteryn_protocol_oteryn::world_interaction::CAPABILITY_WORLD_INTERACTION_V1,
                    CAPABILITY_ITEM_USE_V1,
                    oteryn_protocol_oteryn::world_map::CAPABILITY_WORLD_MAP_VIEW_V1,
                ],
            )
            .ok_or("fairy treasure item-use capabilities")?;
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
