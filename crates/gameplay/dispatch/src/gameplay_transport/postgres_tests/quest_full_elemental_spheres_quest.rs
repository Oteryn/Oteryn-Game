//! Druid route through the Earth altar. No quest progress or boss drops are seeded.
use super::{
    Dependencies, TestResult,
    classic_quests_fixtures::{install_positions, talk},
    fixture::{Harness, debug, id, run},
    m39_bone_journey_fixtures::{carried, stage},
    prepare_current_session,
    quest_world_callbacks_fixtures::{input_item, local, wire},
    questpc8_authored_programmes_fixtures::{object_target, use_target},
};
use crate::{
    content::channel_content_pin::ChannelContentPin,
    foundation::ChannelRuntimeV1,
    gameplay_transport::{
        capabilities::SelectedCapabilities,
        connection::{FirstEntryOutcome, FreshAdmissionAuthority},
    },
    map::overlay::TilePos,
};
use oteryn_gameplay_quests::quest::{
    elemental_spheres,
    npc_rules::{NpcRuleCatalog, NpcRuleGuard},
    world_callbacks::{Offering, Position},
};
use oteryn_protocol_oteryn::{
    item_view::CAPABILITY_ITEM_VIEW_MOVE_V1,
    world_map::CAPABILITY_WORLD_MAP_VIEW_V1,
    world_object::{
        CAPABILITY_ITEM_USE_V1, CAPABILITY_WORLD_INTERACTION_V1, COMMAND_TYPE_USE_INTENT,
        MapUseTarget, UseDisposition, UseIntent, UseTarget, decode_use_result,
        encode_item_use_intent,
    },
    world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES,
};
use std::time::{Duration, Instant};

const NAME: &str = "elemental_spheres_druid";

#[test]
fn arkulius_to_earth_sphere() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result =
        super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(NAME, 256 << 20, || {
            run(async |admin| {
                let h = Harness::create_with_admission_seed(admin, NAME, false, false).await?;
                let result = exercise(&h).await;
                h.cleanup().await?;
                result
            })
        });
    eprintln!(
        "POSTGRES_CASE_COMPLETED {NAME} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}
fn tile(p: Position) -> TilePos {
    TilePos {
        x: p.x,
        y: p.y,
        floor: p.floor,
    }
}

async fn exercise(h: &Harness) -> TestResult {
    let fresh = prepare_current_session(h).await?;
    let evidence = super::house_transfer_fixtures::RecoverySource::start(h).await?;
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
    let native = generation.native_gameplay().ok_or("native")?;
    let content = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
        .map_err(debug)?;
    let callbacks = oteryn_gameplay_quests::quest::world_callbacks::load_for(content.catalogue())?;

    let rules = &NpcRuleCatalog::runtime()
        .map_err(debug)?
        .program(elemental_spheres::QUEST)
        .ok_or("quest")?
        .document;
    let offer = rules
        .rules
        .iter()
        .find(|r| r.key.ends_with("/druid-offer"))
        .ok_or("offer")?;
    let level = offer
        .guards
        .iter()
        .find_map(|g| match g {
            NpcRuleGuard::Level { value, .. } => Some(*value),
            _ => None,
        })
        .ok_or("level")?;
    let track = &rules.tracks.first().ok_or("quest line")?.key;
    let placement = super::npc_placement_fixtures::published(&offer.npc)?.ok_or("Arkulius")?;
    let mut npc_pos: Position = serde_json::from_value(placement["cell"].clone())?;
    npc_pos.floor = -npc_pos.floor;
    let route = |suffix: &str| {
        callbacks
            .iter()
            .find(|c| c.quest == elemental_spheres::QUEST && c.key.ends_with(suffix))
            .ok_or("machine callback")
    };
    let charge = route("/charge-1-druid")?;
    let machine = route("/enter-1-druid")?;
    let counter = machine.storage.first().ok_or("counter")?;
    let gem = charge.item_on_target.as_ref().ok_or("gem")?;
    let gem_id = gem
        .item
        .strip_prefix("oteryn:item.tibia.i")
        .ok_or("item key")?
        .parse::<u32>()?;
    let binding = charge.selector.native.as_ref().ok_or("machine")?;
    let pos = binding.position;
    let beside = Position {
        y: pos.y + 1,
        ..pos
    };
    let destination = machine.teleport.ok_or("sphere")?;
    let altar = oteryn_gameplay_quests::quest::elemental_arrival::recipes()
        .iter()
        .find(|r| r.creature == "oteryn:creature.earth_overlord")
        .ok_or("Earth altar")?;
    let mut places = vec![npc_pos, pos, beside, destination, altar.summon];
    places.extend(altar.positions);
    places.push(
        machine
            .effects
            .paired_transform
            .ok_or("companion")?
            .position,
    );
    // The tower contains furniture. Use the first adjacent tile admitted by
    // the compiled source map, and propagate unrelated boot failures.
    let mut landing = None;
    for (dx, dy) in [
        (0, 1),
        (-1, 0),
        (1, 0),
        (0, -1),
        (-1, 1),
        (1, 1),
        (-1, -1),
        (1, -1),
    ] {
        let approach = Position {
            x: npc_pos.x.checked_add_signed(dx).ok_or("tower x")?,
            y: npc_pos.y.checked_add_signed(dy).ok_or("tower y")?,
            ..npc_pos
        };
        let mut minimum = tile(approach);
        let mut maximum = minimum;
        for p in &places {
            minimum.x = minimum.x.min(p.x);
            minimum.y = minimum.y.min(p.y);
            minimum.floor = minimum.floor.min(p.floor);
            maximum.x = maximum.x.max(p.x);
            maximum.y = maximum.y.max(p.y);
            maximum.floor = maximum.floor.max(p.floor);
        }
        // As in q115_elemental_spheres, include the source column placing
        // both spent halves so their appearances are in the compiled palette.
        maximum.x = maximum.x.max(33614);
        match super::source_world_crop::compile_regions(
            minimum,
            maximum,
            tile(approach),
            native,
            |diagnostic| {
                places
                    .iter()
                    .chain(std::iter::once(&approach))
                    .any(|p| (p.x, p.y, p.floor) == (diagnostic.x, diagnostic.y, diagnostic.floor))
            },
        ) {
            Ok(world) => {
                landing = Some((world, approach));
                break;
            }
            Err(error) if error.to_string() == "StartNotEnterable" => continue,
            Err(error) => return Err(error),
        }
    }
    let (world, approach) = landing.ok_or("no enterable tile beside Arkulius")?;
    let start = tile(approach);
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
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        deps.admitted.world_id,
        deps.admitted.channel_id,
        crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        8,
        pin,
    )
    .map_err(debug)?;
    let reservation = runtime
        .reserve_fresh_session(deps.admitted.game_session_id)
        .map_err(debug)?;
    deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    runtime
        .initialize_first_entry_position(deps.actor)
        .map_err(debug)?;
    deps.runtime = tokio::sync::Mutex::new(runtime);
    super::tutorial_vitals_fixture::publish_native_activation(h, &activated).await?;
    super::maintain_ready(&h.root).await?;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.evidence = &evidence.evidence;
    owner.movement_cells = (&cells).into();
    owner.quest_catalogue = Some(std::sync::Arc::new(content.catalogue().clone()));
    let mut admitted = deps.admitted;
    admitted.runtime_actor = Some(deps.actor);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    let fence = owner
        .current_quest_fence_durable(admitted.game_session_id)
        .await
        .map_err(debug)?
        .ok_or("initial fence")?
        .item_fence();
    deps.bind_lease(fence).await?;
    h.root
        .initialize_admission_equipment(
            &authority,
            &h.node,
            &fence,
            generation.identity().server_artifact_digest(),
            fresh.operation(),
        )
        .await
        .map_err(|e| format!("initialize_admission_equipment: {e:?}"))?;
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
            &fence,
            &crate::gameplay_transport::item_ref_admission::NativeItemWeights(native),
            &template,
        )
        .await
        .map_err(|e| format!("grant_starter_items: {e:?}"))?;
    owner.admit_progression_session(&mut admitted).await;

    super::memory_cast_fixtures::store_druid(h, 0).await?;
    super::ADMIT_DURABLE_CAST_FACTS.set(true);
    let premium = super::qengine_endgame_stories_fixtures::current_premium(h).await?;
    owner.premium_coordinator = Some(&premium);
    owner.admit_premium(id(40), admitted.game_session_id);
    owner
        .refresh_quest_session(admitted.game_session_id, true)
        .await;
    // store_druid starts at 25. Prepare the required character level and
    // matching experience from the admitted policy before initializing play.
    let required = u32::try_from(level)?;
    let experience = owner
        .progression_binding(admitted.game_session_id)
        .ok_or("progression")?
        .policy
        .thresholds
        .iter()
        .find(|t| t.level == required)
        .ok_or("level threshold")?
        .minimum_experience
        .get();
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let updated = sqlx::query("UPDATE game_character_progression_state SET level=$1,total_experience=$2 WHERE character_id=encode($3,'hex')::uuid")
        .bind(i64::from(required)).bind(experience).bind(id(41).as_slice()).execute(&mut *tx).await?;
    assert_eq!(updated.rows_affected(), 1);
    tx.commit().await?;
    deps.initialize(&owner).await;
    owner
        .refresh_quest_session(admitted.game_session_id, true)
        .await;
    admitted.item_fence = Some(
        owner
            .current_quest_fence(admitted.game_session_id)
            .await
            .map_err(debug)?
            .ok_or("fence")?
            .item_fence(),
    );
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        owner.offered_capabilities(),
        &[
            CAPABILITY_ITEM_VIEW_MOVE_V1,
            CAPABILITY_WORLD_SPATIAL_ENTITIES,
            CAPABILITY_WORLD_INTERACTION_V1,
            CAPABILITY_ITEM_USE_V1,
            CAPABILITY_WORLD_MAP_VIEW_V1,
        ],
    )
    .ok_or("item capabilities")?;
    eprintln!("Elemental Spheres: admitted Druid at {approach:?}");
    let [npc] = install_positions(&owner, &admitted, [&offer.npc], [npc_pos]).await?;
    // Purchased enchanted emeralds plus one to exercise the overcharge refusal.
    let bought = counter.minimum + 1;
    input_item(
        &owner,
        admitted.item_fence.ok_or("fence")?,
        &Offering {
            position: approach,
            item: gem.item.clone(),
            count: u16::try_from(bought)?,
        },
        1,
        true,
    )
    .await?;
    assert_eq!(carried(h, gem_id).await?, bought);
    for (command, word) in (1..).zip([
        "hi", "alverus", "shrines", "sphere", "mission", "yes", "mission",
    ]) {
        eprintln!("Arkulius: {word}");
        let lines = talk(&mut owner, &admitted, npc, 200 + command, word).await?;
        if word != "hi" {
            assert!(!lines.is_empty(), "no reply to {word}");
        }
        if command == 5 {
            assert_eq!(lines, offer.reply);
        }
        // The second mission request lacks Mother Soil.
        assert_eq!(
            stage(h, track).await?,
            (command >= 6).then_some(1),
            "{word}"
        );
    }
    super::questpc8_mystery_geometry_fixtures::arrive(&owner, &admitted, tile(beside)).await?;
    let definition = native
        .item_index()
        .and_then(|i| i.definition_ref("Item", &gem.item, "definition-r1"))
        .ok_or("enchanted emerald")?;
    for n in 1..=bought {
        let target = object_target(&owner, tile(pos), binding.ordinal)?;
        let payload = encode_item_use_intent(&UseIntent {
            target: UseTarget::ItemByDefinition(definition),
            use_with: None,
            use_with_position: None,
            use_with_map_item: Some(MapUseTarget::Object(target)),
        })
        .map_err(debug)?;
        owner.clock_origin -= Duration::from_secs(2);
        let command = admitted.continuity.next_command_id;
        let response = wire(
            &owner,
            &mut admitted,
            command,
            COMMAND_TYPE_USE_INTENT,
            payload,
        )
        .await?;
        let outcome = decode_use_result(&response).map_err(debug)?;
        if n == bought {
            assert!(matches!(
                outcome,
                UseDisposition::Rejected | UseDisposition::NotPossible
            ));
        } else {
            assert_eq!(outcome, UseDisposition::Committed, "gem {n}");
        }
        let used = n.min(counter.minimum);
        assert_eq!(stage(h, &counter.track).await?, Some(used));
        assert_eq!(carried(h, gem_id).await?, bought - used);
    }
    let target = object_target(&owner, tile(pos), binding.ordinal)?;
    let command = admitted.continuity.next_command_id;
    assert_eq!(
        use_target(&mut owner, &mut admitted, command, &target).await?,
        UseDisposition::Committed
    );
    assert_eq!(stage(h, &counter.track).await?, Some(0));
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(deps.actor)
            .map_err(debug)?
            .position(),
        local(destination)
    );
    assert_eq!(stage(h, track).await?, Some(1));
    eprintln!("Earth sphere reached at {destination:?}");
    let &(soil, inactive, _) = oteryn_gameplay_items::elemental_soil::CHARGES
        .iter()
        .find(|(_, _, charged)| *charged == altar.charged)
        .ok_or("Earth soil")?;
    let soil_key = format!("oteryn:item.tibia.i{soil}");
    let needed = u16::try_from(altar.positions.len())?;
    // The hunt helper selects native rolls with this drop, runs the lethal swing
    // and transfers the item from each settled corpse into the backpack.
    super::l6_tomb_native_fixtures::hunt_loot(
        &owner,
        &admitted,
        h,
        "jagged_earth_elemental",
        &soil_key,
        needed,
        20_000,
    )
    .await?;
    assert_eq!(carried(h, u32::from(soil)).await?, i64::from(needed));
    assert_eq!(stage(h, track).await?, Some(1));
    // The first charge starts the source countdown. Target the published
    // inactive mushroom and check the terrain change as well as consumption.
    use crate::map::view::{MapEntryKey, compose_tile, placement_key};
    let at = *altar.positions.first().ok_or("first mushroom")?;
    let approach = Position { y: at.y + 1, ..at };
    super::questpc8_mystery_geometry_fixtures::arrive(&owner, &admitted, tile(approach)).await?;
    let appearance = || -> TestResult<u16> {
        let map = owner.bundle_map().ok_or("map")?;
        let t = compose_tile(&map.overlay, &map.facts, tile(at))
            .map_err(debug)?
            .ok_or("altar tile")?;
        let key = placement_key(tile(at), 1).ok_or("altar placement")?;
        t.entries
            .iter()
            .find(|e| e.source.key() == MapEntryKey::Base(key))
            .map(|e| e.facts.appearance_id)
            .ok_or_else(|| "mushroom".into())
    };
    assert_eq!(appearance()?, inactive);
    let source:Vec<u8>=sqlx::query_scalar("SELECT uuid_send(i.item_instance_id) FROM game_quest_callback_carried(encode($1,'hex')::uuid,encode($2,'hex')::uuid) c JOIN game_item_instances i ON i.item_instance_id=c.item WHERE i.lifecycle=1 AND i.definition_production_key=$3 ORDER BY i.item_instance_id LIMIT 1")
        .bind(id(41).as_slice()).bind(id(42).as_slice()).bind(&soil_key).fetch_one(&h.pool).await?;
    let reference = native
        .item_index()
        .and_then(|i| i.definition_ref("Item", &soil_key, "definition-r1"))
        .ok_or("soil")?;
    let result = owner
        .use_cooking_conversion(
            deps.actor,
            crate::gameplay_transport::connection::UseCommand {
                game_session_id: admitted.game_session_id,
                command_id: 20_001 + u64::from(needed),
                item_fence: Some(
                    owner
                        .current_quest_fence(admitted.game_session_id)
                        .await
                        .map_err(debug)?
                        .ok_or("hunter fence")?
                        .item_fence(),
                ),
            },
            UseIntent {
                target: UseTarget::ItemByDefinition(reference),
                use_with: None,
                use_with_position: None,
                use_with_map_item: Some(MapUseTarget::Object(object_target(&owner, tile(at), 1)?)),
            },
            Some(crate::gameplay_transport::item_view::ItemKey::Instance(
                source.try_into().map_err(|_| "soil instance")?,
            )),
            None,
        )
        .await
        .ok_or("soil route")?;
    assert_eq!(result.disposition, UseDisposition::Committed);
    assert_eq!(appearance()?, altar.charged);
    assert_eq!(carried(h, u32::from(soil)).await?, i64::from(needed) - 1);
    Ok(())
}
