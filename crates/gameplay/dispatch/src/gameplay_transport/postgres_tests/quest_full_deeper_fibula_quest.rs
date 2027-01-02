//! One free-account character on committed B3 crops. Prepare a backpack, coins,
//! XP and travel between sites. Earn both keys, all loot and the expedition.
use super::{
    Dependencies, TestResult,
    annihilator_route_fixtures::{step, use_target},
    explorer_society_journey_fixtures::relocate,
    fixture::{Harness, debug, id, run},
    l6_world_pickups_fixtures::{ExpectedTeleport, NativeCrop, native_scene},
    prepare_current_session,
    quest_world_callbacks_fixtures::{callback, local},
};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::foundation::ChannelRuntimeV1;
use crate::gameplay_transport::{
    connection::FirstEntryOutcome, item_ref_admission::NativeItemWeights,
};
use crate::map::overlay::TilePos;
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::{
    world_object::{UseDisposition, WorldObjectTarget},
    world_spatial::StepDirection,
};
use std::time::Instant;

#[test]
fn deeper_fibula_quest_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "deeper_fibula",
        256 << 20,
        journey,
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED deeper_fibula_quest_journey duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

fn journey() -> TestResult {
    run(async |admin| {
        Harness::create_quest_reward(admin, "deeper_fibula_journey", true)
            .await?
            .run_clean(play)
            .await
    })
}

async fn play(h: &Harness) -> TestResult {
    use super::qengine_rewards_fixtures::wire_grant;
    use super::quest_catalogue_chests_fixtures::{assert_charges, fibula_cases};
    use super::questpc6_fibula_route_fixtures::level;
    use crate::gameplay_transport::capabilities::SelectedCapabilities;
    use crate::gameplay_transport::connection::FreshAdmissionAuthority;
    use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;
    use oteryn_protocol_oteryn::world_object::{CAPABILITY_FIELD_RUNES_V1, CAPABILITY_RUNE_USE_V1};
    use oteryn_protocol_oteryn::world_object::{
        MapUseTarget, UseIntent, UseTarget, encode_item_use_intent,
    };
    let well = callback("deeper-fibula-well")?;
    let rewards = oteryn_gameplay_quests::quest::reward_callbacks::load()?;
    let reward = |suffix: &str| {
        rewards
            .iter()
            .find(|r| r.quest == well.quest && r.key.ends_with(suffix))
            .ok_or("Dermot callback")
    };
    let sale = reward("fibula-key-first")?;
    let report = reward("fibula-complete")?;
    let minimum = report.minimum_level.ok_or("level")?;
    let bindings: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../tools/content-schema/world-authoring/samples/quest-key-door-bindings.json"
    ))?;
    let binding = |action: u16| -> TestResult<Position> {
        let row = bindings["bindings"]
            .as_array()
            .ok_or("bindings")?
            .iter()
            .find(|r| r["value"] == action)
            .ok_or("route binding")?;
        let (x, y, z): (u16, u16, i8) = serde_json::from_value(row["position"].clone())?;
        Ok(Position { x, y, floor: -z })
    };
    let draw = binding(well.selector.action.ok_or("well action")?)?;
    let entrance = binding(3940)?;
    let gate = binding(u16::try_from(1000 + minimum)?)?;
    let cavern = binding(3980)?;
    let start = Position {
        x: draw.x - 1,
        ..draw
    };
    let mut claims = fibula_cases()?;
    claims.sort_by_key(|c| c.unique);
    let crop = |bytes, region, bounds| NativeCrop {
        bytes,
        region,
        bounds,
        start: (start.x, start.y),
        expected: vec![],
    };
    // Portal destinations and their approaches are B3 attributes, outside the quest JSON.
    let west = include_bytes!("../../../../../../content/world/placements/region-z10-x125-y126.b3");
    let east = include_bytes!("../../../../../../content/world/placements/region-z10-x126-y126.b3");
    let mut crops = vec![
        crop(
            include_bytes!("../../../../../../content/world/placements/region-z07-x125-y126.b3"),
            (7, 125, 126),
            (start.x, start.y, draw.x + 1, draw.y + 2),
        ),
        crop(
            include_bytes!("../../../../../../content/world/placements/region-z08-x125-y126.b3"),
            (8, 125, 126),
            (entrance.x, 32429, entrance.x + 1, entrance.y + 2),
        ),
        crop(
            include_bytes!("../../../../../../content/world/placements/region-z08-x125-y126.b3"),
            (8, 125, 126),
            (32172, 32439, 32173, 32440),
        ),
        crop(
            include_bytes!("../../../../../../content/world/placements/region-z09-x125-y126.b3"),
            (9, 125, 126),
            (entrance.x, 32429, entrance.x + 1, 32431),
        ),
        crop(
            include_bytes!("../../../../../../content/world/placements/region-z09-x125-y126.b3"),
            (9, 125, 126),
            (32210, 32436, 32211, 32438),
        ),
        crop(
            include_bytes!("../../../../../../content/world/placements/region-z09-x125-y126.b3"),
            (9, 125, 126),
            (32167, 32438, 32168, 32439),
        ),
        crop(west, (10, 125, 126), (32210, gate.y - 2, gate.x + 1, 32438)),
        crop(east, (10, 126, 126), (32281, 32389, 32282, 32390)),
        crop(
            east,
            (10, 126, 126),
            (cavern.x, cavern.y - 1, cavern.x + 1, cavern.y + 2),
        ),
        crop(west, (10, 125, 126), (32234, 32501, 32235, 32503)),
        // Positive and negative spawn origins used by the native death fixture.
        crop(west, (10, 125, 126), (32200, 32474, 32237, 32475)),
        crop(west, (10, 125, 126), (32242, 32487, 32243, 32488)),
    ];
    for c in &claims {
        let (x, y, _) = c.position;
        let dx = if c.key_number.is_some() { 1 } else { 0 };
        let dy = 1 - dx;
        let region = x / 256;
        if x % 256 == 0 {
            crops.push(crop(west, (10, 125, 126), (x - 1, y, x, y + 1)));
        }
        crops.push(crop(
            if region == 125 { west } else { east },
            (10, region, 126),
            (x, y, x + 1 + dx, y + 1 + dy),
        ));
    }
    let portals = [
        ExpectedTeleport {
            position: (32212, 32433, 10),
            ordinal: 1,
            destination: (32281, 32389, 10),
        },
        ExpectedTeleport {
            position: (32234, 32502, 10),
            ordinal: 1,
            destination: (32167, 32438, 9),
        },
    ];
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
    let native = generation.native_gameplay().ok_or("native")?;
    let world = native_scene(native, crops, &portals)?;
    let at = local(start);
    let frame_binding = world.frame_binding_digest(deps.admitted.world_id);
    let cells = world
        .movement_cells(activated.qualified_room().movement_cells())
        .map_err(debug)?;
    deps.combat_room = Some(
        activated
            .qualified_room()
            .bundle_view(
                cells.clone(),
                frame_binding,
                world.map_revision_digest(),
                crate::content::NativeEntryStart {
                    x: at.x,
                    y: at.y,
                    floor: at.floor,
                },
            )
            .ok_or("qualified claim-set Bundle room")?,
    );
    let pin = ChannelContentPin::from_activation(
        deps.admitted.world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        frame_binding,
        world.map_revision_digest(),
        (at.x, at.y, at.floor),
    );
    let world_id = deps.admitted.world_id;
    let channel_id = deps.admitted.channel_id;
    let game_session_id = deps.admitted.game_session_id;
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        world_id,
        channel_id,
        crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        3, // Player, Dermot and one live cavern creature.
        pin,
    )
    .map_err(debug)?;
    let reservation = runtime
        .reserve_fresh_session(game_session_id)
        .map_err(debug)?;
    let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    runtime
        .initialize_pinned_test_position(actor, at)
        .map_err(debug)?;
    deps.actor = actor;
    deps.runtime = tokio::sync::Mutex::new(runtime);
    let current =
        crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
            .current_session_at(deps.admitted.game_session_id)
            .await?
            .0;
    let fence = crate::gameplay_transport::item_fence_of(current).ok_or("fence")?;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice())
            .bind(generation.identity().server_artifact_digest().as_slice())
            .bind(generation.identity().client_artifact_digest().as_slice())
            .bind(frame_binding.as_slice()).execute(&h.pool).await?;
    let fresh = super::fresh_fixture::fresh::Source::new(0)?.request()?;
    h.root
        .initialize_admission_equipment(
            &authority,
            &h.node,
            &fence,
            generation.identity().server_artifact_digest(),
            fresh.operation(),
        )
        .await
        .map_err(debug)?;
    h.root
        .grant_starter_items(
            &authority,
            &h.node,
            &fence,
            &NativeItemWeights(native),
            &crate::durability::starter_grant::StarterTemplate {
                definition: crate::durability::item_mint::TypedDefinitionRef {
                    family: "Item".into(),
                    production_key: "oteryn:item.tibia.i2854".into(),
                    revision_ref: "definition-r1".into(),
                },
                ..crate::durability::starter_grant::StarterTemplate::main()
            },
        )
        .await
        .map_err(debug)?;
    let mut admitted = deps.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.item_fence = Some(fence);
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    owner.quest_catalogue = Some(super::quest_container_chests_fixtures::embedded_catalogue()?);
    admitted.runtime_actor = Some(actor);
    owner.admit_progression_session(&mut admitted).await;
    owner.admit_quest_session(&admitted).await;
    deps.initialize(&owner).await;
    let offered = crate::gameplay_transport::appearance_change::offer::offered(
        owner.offered_capabilities(),
        owner.appearance_available(),
    );

    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        &offered,
        &[
            3,
            4,
            6,
            11,
            15,
            16,
            18,
            25,
            CAPABILITY_RUNE_USE_V1,
            30,
            CAPABILITY_FIELD_RUNES_V1,
        ],
    )
    .ok_or("quest capabilities")?;
    let [dermot] =
        super::classic_quests_fixtures::install(&owner, &admitted, [sale.npc.as_str()]).await?;
    super::quest_world_callbacks_fixtures::input_item(
        &owner,
        fence,
        &oteryn_gameplay_quests::quest::world_callbacks::Offering {
            position: start,
            item: "oteryn:item.tibia.i3035".into(),
            count: 20,
        },
        700,
        true,
    )
    .await?;
    assert_eq!(
        wire_grant(&mut owner, &mut admitted, dermot, sale).await?.0,
        NpcIntentDisposition::Ok
    );
    eprintln!("Fibula key purchased");
    let paid: i64 =
        sqlx::query_scalar("SELECT fee_gold_units FROM game_item_fee_burns WHERE cause_kind=18")
            .fetch_one(&h.pool)
            .await?;
    assert_eq!(paid, 2000);
    // Dermot's sale and the six map claims use the same mint ledger.
    let minted = async || -> TestResult<Vec<(String, i64)>> {
        Ok(sqlx::query_as(
            "SELECT i.definition_production_key, i.quantity::bigint
             FROM game_reward_claim_mint_receipts r JOIN game_item_instances i USING(item_instance_id)
             ORDER BY r.command_id",
        ).fetch_all(&h.pool).await?)
    };
    let mut expected = vec![("oteryn:item.tibia.i2968".to_string(), 1_i64)];
    assert_eq!(minted().await?, expected);
    let target = |p: Position, ordinal| -> TestResult<_> {
        let key = oteryn_world_bundle::bundle::placement_key(p.floor, p.x, p.y, ordinal)
            .ok_or("placement")?;
        let mut placement = world.base().digest().to_vec();
        placement.extend_from_slice(&key.to_be_bytes());
        Ok(WorldObjectTarget {
            placement,
            expected_revision: 0,
        })
    };
    let position = async || -> TestResult<_> {
        Ok(deps
            .runtime
            .lock()
            .await
            .read_actor_position(actor)
            .map_err(debug)?
            .position())
    };
    assert_eq!(
        use_target(&mut owner, &mut admitted, &target(draw, 1)?).await?,
        UseDisposition::Committed
    );
    assert_eq!(
        position().await?,
        local(well.teleport.ok_or("well destination")?)
    );
    eprintln!("Fibula well entered");
    let index = native.item_index().ok_or("items")?;
    for (door, item, number) in [
        (entrance, "oteryn:item.tibia.i2968", 3940i32),
        (cavern, claims[0].root.as_str(), 3980),
    ] {
        let key:i32=sqlx::query_scalar(
             "SELECT k.key_number FROM game_item_keys k JOIN game_item_instances i USING(item_instance_id)
              WHERE i.definition_production_key=$1"
        ).bind(item).fetch_one(&h.pool).await?;
        assert_eq!(key, number);
        relocate(
            &owner,
            &admitted,
            Position {
                y: if door == entrance {
                    door.y + 1
                } else {
                    door.y - 1
                },
                ..door
            },
        )
        .await?;
        let payload = encode_item_use_intent(&UseIntent {
            target: UseTarget::Item(std::num::NonZeroU64::MIN),
            use_with: None,
            use_with_map_item: Some(MapUseTarget::Object(target(door, 1)?)),
            use_with_position: None,
        })
        .map_err(debug)?;
        let cmd = admitted.continuity.next_command_id;
        owner.clock_origin -= crate::gameplay_transport::map_door::WORLD_USE_WITH_COOLDOWN;
        let source = index
            .definition_ref("Item", item, "definition-r1")
            .ok_or("key item")?;
        let (next, result, _) =
            super::item_craft_fixtures::exchange(&owner, admitted, cmd, &payload, Some(source))
                .await?;
        admitted = next;
        assert_eq!(result, UseDisposition::Committed, "key {number}");
        assert!(world.enterable(TilePos {
            x: door.x,
            y: door.y,
            floor: door.floor
        }));
        eprintln!("Fibula opened {number}");
        if door == entrance {
            // Descend the stairs, then approach the open hole by the eastern treasure chest.
            for _ in 0..4 {
                step(&mut owner, &mut admitted, StepDirection::North).await?;
            }
            assert_eq!(
                position().await?,
                local(Position {
                    x: entrance.x,
                    y: 32430,
                    floor: -9
                })
            );
            relocate(
                &owner,
                &admitted,
                Position {
                    x: 32210,
                    y: 32436,
                    floor: -9,
                },
            )
            .await?;
            step(&mut owner, &mut admitted, StepDirection::South).await?;
            assert_eq!(
                position().await?,
                local(Position {
                    x: 32210,
                    y: 32437,
                    floor: gate.floor
                })
            );
            for direction in [
                StepDirection::East,
                StepDirection::East,
                StepDirection::North,
            ] {
                step(&mut owner, &mut admitted, direction).await?;
            }
            for (xp, expected) in [
                (minimum - 1, UseDisposition::Locked),
                (minimum, UseDisposition::Committed),
            ] {
                level(&owner, &mut admitted, xp).await?;
                assert_eq!(
                    use_target(&mut owner, &mut admitted, &target(gate, 1)?).await?,
                    expected
                );
            }
            assert_eq!(position().await?, local(gate));
            for _ in 0..2 {
                step(&mut owner, &mut admitted, StepDirection::North).await?;
            }
            let (x, y, z) = portals[0].destination;
            assert_eq!(
                position().await?,
                local(Position {
                    x,
                    y,
                    floor: -i8::try_from(z)?
                })
            );
            let (x, y, floor) = claims[0].position;
            relocate(&owner, &admitted, Position { x: x + 1, y, floor }).await?;
            assert_eq!(
                use_target(
                    &mut owner,
                    &mut admitted,
                    &target(Position { x, y, floor }, 0)?
                )
                .await?,
                UseDisposition::Committed
            );
        }
    }
    step(&mut owner, &mut admitted, StepDirection::South).await?;
    step(&mut owner, &mut admitted, StepDirection::South).await?;
    relocate(
        &owner,
        &admitted,
        Position {
            x: 32235,
            y: 32474,
            floor: cavern.floor,
        },
    )
    .await?;
    super::questpc6_native_goals_fixtures::prepare(&owner, &admitted).await?;
    super::questpc6_native_goals_fixtures::active_goals(&owner, &admitted).await?;
    eprintln!("Fibula cavern goal settled");
    for (i, c) in claims.iter().enumerate().skip(1) {
        let (x, y, floor) = c.position;
        let p = Position { x, y, floor };
        let approach = if x % 256 == 0 {
            Position { x: x - 1, ..p }
        } else {
            Position { y: y + 1, ..p }
        };
        relocate(&owner, &admitted, approach).await?;
        // The axe corpse follows the fire in the retained stack, so the fire is below it.
        let tile = world.base().tile(x, y, floor).ok_or("corpse tile")?;
        let ordinal = (0..u8::try_from(tile.depths().len())?)
            .find(|&n| tile.unique(n).is_some_and(|entry| entry.unique == c.unique))
            .ok_or("corpse UID")?;
        let corpse = target(p, ordinal)?;
        if c.unique == 6012 {
            assert_eq!(tile.appearance(1), Some(2123));
            use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::native_combat_cast::base_field::BaseField;
            let pos = TilePos { x, y, floor };
            assert!(ordinal > 1, "the corpse is above the fire");
            let map = owner.bundle_map().ok_or("Fibula map")?;
            assert!(
                BaseField::visible(map, native, pos)
                    .map_err(debug)?
                    .is_some()
            );
            assert!(
                BaseField::visible_above(map, native, pos, Some(ordinal))
                    .map_err(debug)?
                    .is_none()
            );
            super::destroy_field_fixtures::prepare_caster(&owner, &admitted, minimum).await?;
            let rune = "oteryn:item.tibia.i3148";
            super::quest_world_callbacks_fixtures::input_item(
                &owner,
                fence,
                &oteryn_gameplay_quests::quest::world_callbacks::Offering {
                    position: approach,
                    item: rune.into(),
                    count: 1,
                },
                701,
                true,
            )
            .await?;
            owner.spells = native.spell_book();
            let source = index
                .definition_ref("Item", rune, "definition-r1")
                .ok_or("Destroy Field")?;
            let payload = encode_item_use_intent(&UseIntent {
                target: UseTarget::Item(std::num::NonZeroU64::MIN),
                use_with: None,
                use_with_map_item: None,
                use_with_position: Some(oteryn_protocol_oteryn::actor_spell::SpellTargetPosition {
                    x: x.into(),
                    y: y.into(),
                    floor: -i16::from(floor),
                }),
            })
            .map_err(debug)?;
            let command = admitted.continuity.next_command_id;
            let (next, result, _) = super::item_craft_fixtures::exchange(
                &owner,
                admitted,
                command,
                &payload,
                Some(source),
            )
            .await?;
            admitted = next;
            assert_eq!(result, UseDisposition::Committed);
            let map = owner.bundle_map().ok_or("Fibula map after Destroy Field")?;
            assert!(
                BaseField::visible(map, native, pos)
                    .map_err(debug)?
                    .is_none()
            );
            assert_eq!(
                super::qengine_voucher_stories_fixtures::quantity(h, 3148).await?,
                0
            );
        }
        assert_eq!(
            use_target(&mut owner, &mut admitted, &corpse).await?,
            UseDisposition::Committed,
            "{}",
            c.claim
        );
        assert_eq!(
            use_target(&mut owner, &mut admitted, &corpse).await?,
            UseDisposition::NothingToUse
        );
        let bag = h
            .root
            .read_character_backpack(&authority, fence.character_id)
            .await
            .map_err(debug)?
            .ok_or("backpack")?;
        assert_eq!(bag.entries.len(), i + 2);
        let item = &bag.entries[0].item;
        assert_eq!(item.definition.production_key, c.root);
        assert_eq!(item.quantity, c.quantity);
        assert_charges(&h.pool, item.item_instance_id, c).await?;
    }
    let (x, y, z) = portals[1].position;
    relocate(
        &owner,
        &admitted,
        Position {
            x,
            y: y - 1,
            floor: -i8::try_from(z)?,
        },
    )
    .await?;
    step(&mut owner, &mut admitted, StepDirection::South).await?;
    let (x, y, z) = portals[1].destination;
    assert_eq!(
        position().await?,
        local(Position {
            x,
            y,
            floor: -i8::try_from(z)?
        })
    );
    expected.extend(
        claims
            .iter()
            .map(|c| (c.root.clone(), i64::from(c.quantity))),
    );
    assert_eq!(minted().await?, expected);
    let before = h
        .root
        .read_character_quest_state(&authority, fence.character_id)
        .await
        .map_err(debug)?;
    assert!(
        !before
            .states()
            .get(&well.quest)
            .is_some_and(|q| q.completed)
    );
    relocate(&owner, &admitted, start).await?;
    assert_eq!(
        wire_grant(&mut owner, &mut admitted, dermot, report)
            .await?
            .0,
        NpcIntentDisposition::Ok
    );
    let snapshot = h
        .root
        .read_character_quest_state(&authority, fence.character_id)
        .await
        .map_err(debug)?;
    assert!(snapshot.states().get(&well.quest).ok_or("quest")?.completed);
    assert_eq!(minted().await?, expected, "report grants no duplicate loot");
    Ok(())
}
