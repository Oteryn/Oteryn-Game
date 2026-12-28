//! Druid through the Earth altar and Monk through all four gem charges. No quest progress or boss drops are seeded.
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
    spell::Vocation,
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

#[test]
fn arkulius_to_earth_sphere() -> TestResult {
    journey("elemental_spheres_druid", "druid", Vocation::Druid)
}

#[test]
fn arkulius_monk_charges_five_of_each_gem() -> TestResult {
    journey("elemental_spheres_monk", "monk", Vocation::Monk)
}

fn journey(name: &'static str, vocation: &'static str, class: Vocation) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        name,
        256 << 20,
        move || {
            run(async move |admin| {
                let h = Harness::create_with_admission_seed(admin, name, false, false).await?;
                let result = exercise(&h, vocation, class).await;
                h.cleanup().await?;
                result
            })
        },
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED {name} duration={:?} success={}",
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

async fn exercise(h: &Harness, vocation: &str, class: Vocation) -> TestResult {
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
    let offer_key = format!("/{vocation}-offer");
    let offer = rules
        .rules
        .iter()
        .find(|r| r.key.ends_with(&offer_key))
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
    let machine = route("/enter-1-druid")?;
    let counter = machine.storage.first().ok_or("counter")?;
    let charges = if class == Vocation::Monk {
        vec![
            route("/charge-1-monk-amethyst")?,
            route("/charge-1-monk-emerald")?,
            route("/charge-1-monk-ruby")?,
            route("/charge-1-monk-sapphire")?,
        ]
    } else {
        vec![route("/charge-1-druid")?]
    };
    let charge = *charges.first().ok_or("charge")?;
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
    let cells = world
        .movement_cells(activated.qualified_room().movement_cells())
        .map_err(debug)?;
    let start = local(Position {
        x: world.start().x,
        y: world.start().y,
        floor: world.start().floor,
    });
    let frame = world.frame_binding_digest(deps.admitted.world_id);
    let qualified = activated
        .qualified_room()
        .bundle_view(
            cells.clone(),
            frame,
            world.map_revision_digest(),
            crate::content::NativeEntryStart {
                x: start.x,
                y: start.y,
                floor: start.floor,
            },
        )
        .ok_or("retained room")?;
    let pin = ChannelContentPin::from_activation(
        deps.admitted.world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        frame,
        world.map_revision_digest(),
        (start.x, start.y, start.floor),
    );
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        deps.admitted.world_id,
        deps.admitted.channel_id,
        crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        40,
        pin,
    )
    .map_err(debug)?;
    runtime.use_classic_creature_deaths().map_err(debug)?;
    let reservation = runtime
        .reserve_fresh_session(deps.admitted.game_session_id)
        .map_err(debug)?;
    deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    deps.runtime = tokio::sync::Mutex::new(runtime);
    let fresh = prepare_current_session(h).await?;
    let evidence = super::house_transfer_fixtures::RecoverySource::start(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
                .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
                .bind(id(42).as_slice()).bind(id(43).as_slice())
                .bind(generation.identity().server_artifact_digest().as_slice())
                .bind(generation.identity().client_artifact_digest().as_slice())
                .bind(frame.as_slice()).execute(&h.pool).await?;
    super::maintain_ready(&h.root).await?;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    super::quest_world_callbacks_fixtures::scenario::install_rooms(&mut owner, &qualified, true);
    owner.evidence = &evidence.evidence;
    owner.movement_cells = (&cells).into();
    owner.quest_catalogue = Some(std::sync::Arc::new(content.catalogue().clone()));
    let mut admitted = deps.admitted;
    admitted.runtime_actor = Some(deps.actor);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    let required = u32::try_from(level)?;
    Box::pin(
        super::srx3_activity_source_fixture::prepare_player_with_operation(
            h,
            &owner,
            &mut admitted,
            required,
            vocation,
            fresh.operation(),
        ),
    )
    .await?;
    let fence = admitted.item_fence.ok_or("character fence")?;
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
    let premium = super::qengine_endgame_stories_fixtures::current_premium(h).await?;
    owner.premium_coordinator = Some(&premium);
    owner.admit_premium(id(40), admitted.game_session_id);
    assert!(owner.premium_gate(id(40)).await.premium_current());
    owner.admit_quest_session(&admitted).await;
    {
        let runtime = owner.runtime.lock().await;
        let states = owner.states.spell_states.lock().await;
        let facts = states
            .get(&runtime, deps.actor, admitted.game_session_id)
            .ok_or("live character")?
            .character_facts();
        assert_eq!(facts.level, required);
        assert_eq!(facts.vocation, class);
    }
    super::fresh_session_fixtures::publish_open_world_policy(h).await?;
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
    eprintln!("Elemental Spheres: admitted {vocation} at {approach:?}");
    let [npc] = install_positions(&owner, &admitted, [&offer.npc], [npc_pos]).await?;
    // One extra gem of each type exercises the refusal at its individual cap.
    let limit = if class == Vocation::Monk {
        5
    } else {
        counter.minimum
    };
    let bought = limit + 1;
    let mut inputs = Vec::new();
    for (occurrence, charge) in (1..).zip(charges) {
        let gem = charge.item_on_target.as_ref().ok_or("gem")?;
        let gem_id = gem
            .item
            .strip_prefix("oteryn:item.tibia.i")
            .ok_or("item key")?
            .parse::<u32>()?;
        let count = charge.storage.first().ok_or("gem counter")?;
        assert_eq!(count.maximum + 1, limit);
        if class == Vocation::Druid {
            assert_eq!(count.track, counter.track);
        }
        input_item(
            &owner,
            admitted.item_fence.ok_or("fence")?,
            &Offering {
                position: approach,
                item: gem.item.clone(),
                count: u16::try_from(bought)?,
            },
            occurrence,
            true,
        )
        .await?;
        assert_eq!(carried(h, gem_id).await?, bought);
        inputs.push((gem, gem_id, count));
    }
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
        // The second mission request lacks the Overlord drop.
        assert_eq!(
            stage(h, track).await?,
            (command >= 6).then_some(1),
            "{word}"
        );
    }
    super::questpc8_mystery_geometry_fixtures::arrive(&owner, &admitted, tile(beside)).await?;
    for (gem, gem_id, count) in inputs {
        let definition = native
            .item_index()
            .and_then(|i| i.definition_ref("Item", &gem.item, "definition-r1"))
            .ok_or("enchanted gem")?;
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
            let used = n.min(limit);
            assert_eq!(stage(h, &count.track).await?, Some(used));
            assert_eq!(carried(h, gem_id).await?, bought - used);
        }
    }
    if class == Vocation::Monk {
        // No sourced Spirit Sphere landing yet. Do not substitute an Earth teleport.
        assert_eq!(stage(h, track).await?, Some(1));
        return Ok(());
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
