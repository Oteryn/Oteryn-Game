use super::death_ml_loss_composed_fixtures::{current_fence, production_generation_with_source};
use super::fixture::{Harness, debug, id};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::foundation::{ChannelContentPin, ChannelId, GameSessionId, WorldId};
use crate::gameplay_transport::{
    SeamRooms,
    connection::{FreshAdmissionAuthority, UseCommand},
    item_craft,
};
use oteryn_protocol_oteryn::world_object::{
    MapUseTarget, UseDisposition, UseIntent, UseTarget, WorldObjectTarget,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Scenario {
    Offered,
    InvalidPin,
    TerrainFallback,
    FullLandings,
    StackedItems,
    StackedActors,
    DirectionalLanding(usize),
    ClimbLostReply,
    ObsoletePullGeneration,
    ClientClimb,
    ClientPull,
    ClientRefusal,
}

impl Scenario {
    fn pulls(self) -> bool {
        matches!(
            self,
            Self::FullLandings
                | Self::StackedItems
                | Self::StackedActors
                | Self::DirectionalLanding(_)
                | Self::ObsoletePullGeneration
                | Self::ClientPull
        )
    }

    fn client_replay(self) -> bool {
        matches!(
            self,
            Self::ClientClimb | Self::ClientPull | Self::ClientRefusal
        )
    }

    fn disposition(self) -> UseDisposition {
        match self {
            Self::Offered | Self::InvalidPin | Self::ClientRefusal => UseDisposition::Rejected,
            Self::FullLandings => UseDisposition::NotPossible,
            Self::TerrainFallback
            | Self::StackedItems
            | Self::StackedActors
            | Self::DirectionalLanding(_)
            | Self::ClimbLostReply
            | Self::ObsoletePullGeneration
            | Self::ClientClimb
            | Self::ClientPull => UseDisposition::Committed,
        }
    }
}

#[test]
fn offered_rope_is_rejected_without_climbing_or_consuming_it() -> TestResult {
    exercise("m07_offered_rope", Scenario::Offered)
}

#[test]
fn invalid_content_pin_rejects_rope_before_relocation() -> TestResult {
    exercise("m07_invalid_pin", Scenario::InvalidPin)
}

#[test]
fn agent_rope_declines_stone_pile_and_lets_the_pick_open_it() -> TestResult {
    exercise("m07_pick_fallback", Scenario::TerrainFallback)
}

#[test]
fn rope_refuses_when_all_item_landings_are_full() -> TestResult {
    exercise("m07_full_landings", Scenario::FullLandings)
}

#[test]
fn rope_pulls_top_of_ground_stack_into_preferred_south_landing() -> TestResult {
    // Crystal 201189f8 src/items/tile.cpp:353–365,1148 selects the newest
    // visible down item. See data/libs/functions/position.lua:22–49 for south-first.
    exercise("m07_top_item", Scenario::StackedItems)
}

#[test]
fn rope_pulls_top_visible_actor_and_skips_occupied_south_landing() -> TestResult {
    // Crystal 201189f8 src/items/tile.cpp:269–290,1049 selects the latest
    // visible creature ahead of ground items (see :353–365).
    exercise("m07_top_actor", Scenario::StackedActors)
}

// Crystal 201189f8 data/libs/functions/position.lua:22–49. Each fixture leaves
// the displayed suffix of the donor's fallback order walkable.
const LANDINGS: [(u16, u16); 8] = [
    (11, 11),
    (11, 9),
    (12, 10),
    (10, 10),
    (10, 11),
    (12, 11),
    (10, 9),
    (12, 9),
];

#[test]
fn rope_uses_each_donor_landing_in_directional_order() -> TestResult {
    for (index, name) in [
        "m07_landing_south",
        "m07_landing_north",
        "m07_landing_east",
        "m07_landing_west",
        "m07_landing_southwest",
        "m07_landing_southeast",
        "m07_landing_northwest",
        "m07_landing_northeast",
    ]
    .into_iter()
    .enumerate()
    {
        exercise(name, Scenario::DirectionalLanding(index))?;
    }
    Ok(())
}

#[test]
fn lost_climb_reply_replays_after_resume_without_a_second_move_or_cooldown() -> TestResult {
    exercise("m07_climb_lost_reply", Scenario::ClimbLostReply)
}

#[test]
fn obsolete_pulled_player_generation_cannot_publish_or_close_its_departed_gate() -> TestResult {
    exercise(
        "m07_obsolete_pull_generation",
        Scenario::ObsoletePullGeneration,
    )
}

#[test]
fn native_session_replays_original_rope_climb_pull_and_refusal_frames() -> TestResult {
    exercise("m07_client_climb", Scenario::ClientClimb)?;
    exercise("m07_client_pull", Scenario::ClientPull)?;
    exercise("m07_client_refusal", Scenario::ClientRefusal)
}

fn exercise(name: &'static str, scenario: Scenario) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .name(name.into())
        .stack_size(64 << 20)
        .spawn(move || {
            super::fixture::run(async |admin| {
                case(admin, name, scenario).await?;
                eprintln!("POSTGRES_CASE_COMPLETED {name}");
                Ok(())
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| format!("{name} panicked"))?
        .map_err(Into::into)
}

async fn case(admin: String, name: &str, scenario: Scenario) -> TestResult {
    let h = Harness::create_with_admission_seed(admin, name, false, false).await?;
    prepare_current_session(&h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = WorldId::decode(&id(42)).map_err(debug)?;
    let channel = ChannelId::decode(&id(43)).map_err(debug)?;
    let (controller, pin) = production_generation_with_source(
        world,
        "content-1",
        Some(include_bytes!(
            "../../../../../../tools/content-schema/native-gameplay/canary-thalom-world.json"
        )),
    )?;
    let active = controller.active().ok_or("active generation")?;
    let native = active.native_gameplay().ok_or("native gameplay")?;
    use crate::map::spell_tiles::tests::vertical_movement;
    let index = native.item_index().ok_or("qualified item index")?;
    let bundle = match scenario {
        Scenario::TerrainFallback | Scenario::DirectionalLanding(_) => {
            qualified_rope_bundle(world, channel, index, scenario)?
        }
        Scenario::ObsoletePullGeneration => {
            vertical_movement::world_with_gated_rope_hole(world, channel)
        }
        _ if scenario.pulls() => vertical_movement::world_with_rope_hole(world, channel, false),
        _ => vertical_movement::world_with_rope_spot(world, channel, 386, false, false, false),
    };
    let start = match scenario {
        Scenario::StackedActors => (11, 11, 7),
        Scenario::DirectionalLanding(_) => (11, 10, 7),
        Scenario::FullLandings
        | Scenario::StackedItems
        | Scenario::ObsoletePullGeneration
        | Scenario::ClientPull => (10, 10, 7),
        _ => (10, 10, 8),
    };
    let entry = pin.qualified_room();
    let room = entry
        .bundle_view(
            bundle
                .movement_cells(entry.movement_cells())
                .map_err(debug)?,
            bundle.frame_binding_digest(world),
            bundle.map_revision_digest(),
            crate::content::NativeEntryStart {
                x: 10,
                y: 10,
                floor: 6,
            },
        )
        .ok_or("bundle room")?;
    let channel_pin = ChannelContentPin::from_activation(
        world,
        1,
        if scenario != Scenario::InvalidPin {
            room.compiled().server_digest()
        } else {
            [0x77; 32]
        },
        room.compiled().client_digest(),
        room.frame_binding().digest(),
        room.map_revision_digest(),
        start,
    );
    let deps = Dependencies::with_content_and_capacity(
        channel_pin,
        room.clone(),
        native.spell_book().clone(),
        6,
    )?;
    let actor = deps.actor;
    let session = deps.admitted.game_session_id;
    let recovery = if scenario == Scenario::ClimbLostReply {
        Some(super::house_transfer_fixtures::RecoverySource::start(&h).await?)
    } else {
        None
    };
    let mut owner = deps.owner(&h, &authority);
    if let Some(recovery) = &recovery {
        owner.evidence = &recovery.evidence;
    }
    owner.active_generation = Some(active);
    owner.movement_cells = room.movement_cells().into();
    owner.rooms = SeamRooms::new(None, Some(&room));
    let mut admitted = deps.admitted;
    owner.admit_progression_session(&mut admitted).await;
    let (before, binding) = {
        let mut runtime = deps.runtime.lock().await;
        runtime
            .initialize_first_entry_position(actor)
            .map_err(debug)?;
        let character = crate::foundation::CharacterId::decode(&id(41)).map_err(debug)?;
        runtime
            .bind_attacker_lease(
                actor,
                session,
                crate::foundation::CharacterLease::new(character, 2).map_err(debug)?,
            )
            .map_err(debug)?;
        (
            runtime.read_actor_position(actor).map_err(debug)?,
            runtime.binding(),
        )
    };

    deps.initialize(&owner).await;

    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
        .bind(id(41).as_slice()).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice())
        .bind(pin.identity().server_artifact_digest().as_slice())
        .bind(pin.identity().client_artifact_digest().as_slice())
        .bind(room.frame_binding().digest().as_slice())
        .execute(&h.pool).await?;

    let rope = if scenario == Scenario::TerrainFallback {
        "oteryn:item.tibia.i9594"
    } else {
        "oteryn:item.tibia.i3003"
    };
    super::item_look_fixtures::seed_main_backpack(&h, &[(rope, 1)]).await?;
    let fence = current_fence(&owner, session).await?.item_fence();
    let inventory = h
        .root
        .read_character_backpack(&authority, fence.character_id)
        .await?;
    let tool = inventory
        .as_ref()
        .and_then(|bag| bag.entries.first())
        .ok_or("carried rope")?;
    assert_eq!(tool.item.definition.production_key, rope);
    if matches!(scenario, Scenario::Offered | Scenario::ClientRefusal) {
        let partner = GameSessionId::decode(&id(84)).map_err(debug)?;
        owner
            .states
            .player_trades
            .seed_offered_for_test(binding, session, partner, tool.item.item_instance_id)
            .ok_or("offered rope")?;
        assert!(owner.states.player_trades.open(session));
    }

    let definition = native
        .item_index()
        .and_then(|index| index.definition_ref("Item", rope, "definition-r1"))
        .ok_or("rope definition")?;
    let spot = if scenario.pulls() { (-7, 11) } else { (-8, 10) };
    let ordinal = u8::from(matches!(
        scenario,
        Scenario::TerrainFallback | Scenario::DirectionalLanding(_)
    ));
    let spot = oteryn_world_bundle::bundle::placement_key(spot.0, spot.1, 10, ordinal)
        .ok_or("selected placement")?;
    let actors = if scenario == Scenario::StackedActors {
        use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
        let mut runtime = deps.runtime.lock().await;
        native
            .install_companion_policies(&mut runtime)
            .map_err(debug)?;
        runtime
            .commit_quest_creature_spawn(&[("canary:creature/rat", 20, position(11, 10, 8)); 2])
            .map_err(debug)?
    } else {
        Vec::new()
    };

    if scenario.pulls() && scenario != Scenario::ObsoletePullGeneration {
        offer(&owner, fence, (11, 10, -8), "oteryn:item.tibia.i3031", 7, 1).await?;
    }
    if scenario == Scenario::StackedItems {
        offer(&owner, fence, (11, 10, -8), "oteryn:item.tibia.i3264", 1, 2).await?;
    }
    if scenario == Scenario::FullLandings {
        let limit = u64::try_from(crate::durability::ground_cell_limit::GROUND_CELL_ROOT_LIMIT)?;
        // The bundle leaves only south and west walkable. Fill both to the durable root cap.
        for (offset, tile) in [(0, (11, 11, -7)), (limit, (10, 10, -7))] {
            for n in 0..limit {
                offer(
                    &owner,
                    fence,
                    tile,
                    "oteryn:item.tibia.i3264",
                    1,
                    2 + offset + n,
                )
                .await?;
            }
        }
    }
    let ground_before = ground_items(&h).await?;
    let receipts_before = receipt_counts(&h).await?;
    let command_id = if scenario == Scenario::TerrainFallback {
        (1..=10_000)
            .find(|&command| {
                !oteryn_gameplay_items::secret_agent::jams(
                    *session.as_bytes(),
                    command,
                    tool.item.item_instance_id,
                )
            })
            .ok_or("non-jamming agent use")?
    } else {
        1
    };
    let mut placement = bundle.base().digest().to_vec();
    placement.extend_from_slice(&spot.to_be_bytes());
    let intent = UseIntent {
        target: UseTarget::ItemByDefinition(definition),
        use_with: None,
        use_with_position: None,
        use_with_map_item: Some(MapUseTarget::Object(WorldObjectTarget {
            placement,
            expected_revision: 0,
        })),
    };
    if scenario == Scenario::ClimbLostReply || scenario.client_replay() {
        let current =
            crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
                .current_session_at(session)
                .await?
                .0;
        admitted
            .controller
            .as_mut()
            .ok_or("climb controller")?
            .transport = current.current_transport().ok_or("climb transport")?;
        if scenario.client_replay() {
            replay_client(&owner, admitted, fence, &intent, actor, scenario).await?;
        } else {
            climb_reply_lost(&owner, admitted, fence, &intent, actor, before).await?;
        }
    } else if scenario == Scenario::ObsoletePullGeneration {
        obsolete_pull_generation(
            &owner,
            &bundle,
            actor,
            UseCommand {
                game_session_id: session,
                command_id,
                item_fence: Some(fence),
            },
            intent,
        )
        .await?;
    } else {
        let outcome = item_craft::dispatch(
            &owner,
            actor,
            UseCommand {
                game_session_id: session,
                command_id,
                item_fence: Some(fence),
            },
            intent,
            None,
        )
        .await
        .ok_or("rope disposition")?;
        assert_eq!(outcome.disposition, scenario.disposition());
        assert_eq!(
            deps.runtime
                .lock()
                .await
                .read_actor_position(actor)
                .map_err(debug)?,
            before
        );
    }
    assert!(!owner.states.player_trades.open(session));
    let after = h
        .root
        .read_character_backpack(&authority, fence.character_id)
        .await?;
    assert_eq!(after, inventory);
    let ground_after = ground_items(&h).await?;
    if scenario == Scenario::StackedItems {
        assert_eq!(
            ground_before,
            vec![(3031, 7, (11, 10, -8)), (3264, 1, (11, 10, -8))]
        );
        assert_eq!(
            ground_after,
            vec![(3031, 7, (11, 10, -8)), (3264, 1, (11, 11, -7))]
        );
        assert_eq!(
            receipt_counts(&h).await?,
            (receipts_before.0 + 1, receipts_before.1, receipts_before.2)
        );
    } else if let Some((x, y)) = match scenario {
        Scenario::DirectionalLanding(first) => Some(LANDINGS[first]),
        Scenario::ClientPull => Some((11, 11)),
        _ => None,
    } {
        assert_eq!(ground_before, vec![(3031, 7, (11, 10, -8))]);
        assert_eq!(
            ground_after,
            vec![(3031, 7, (i32::from(x), i32::from(y), -7))]
        );
        assert_eq!(
            receipt_counts(&h).await?,
            (receipts_before.0 + 1, receipts_before.1, receipts_before.2)
        );
    } else {
        assert_eq!(ground_after, ground_before);
        assert_eq!(receipt_counts(&h).await?, receipts_before);
    }
    if scenario == Scenario::StackedActors {
        let [bottom, top] = actors.as_slice() else {
            return Err("expected two actors under the hole".into());
        };
        let runtime = deps.runtime.lock().await;
        assert_eq!(
            runtime
                .read_actor_position(*bottom)
                .map_err(debug)?
                .position(),
            position(11, 10, 8)
        );
        assert_eq!(
            runtime.read_actor_position(*top).map_err(debug)?.position(),
            position(10, 10, 7)
        );
    }
    if scenario == Scenario::TerrainFallback {
        use crate::map::view::MapFacts;
        let target = crate::map::view::placement_of(spot).ok_or("stone pile")?;
        let tile = bundle
            .base()
            .tile(target.0.x, target.0.y, target.0.floor)
            .ok_or("stone pile tile")?;
        let base = *tile
            .ids()
            .get(usize::from(ordinal))
            .ok_or("stone pile item")?;
        let opened = bundle
            .facts()
            .pinned()
            .base_entry(target.0, target.1, base)
            .ok_or("opened pile")?;
        assert_eq!(opened.appearance_id, 594);
        let durable: (i64, i64) = sqlx::query_as(
            "SELECT state_item_id,object_revision FROM game_terrain_tool_transforms",
        )
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(durable, (594, 1));
    }
    drop(owner);
    drop(authority);
    drop(seal);
    h.cleanup().await
}

fn qualified_rope_bundle(
    world: WorldId,
    channel: ChannelId,
    index: &crate::content::item_ref::ItemDefinitionIndex,
    scenario: Scenario,
) -> TestResult<crate::map::boot::BundleWorld> {
    use crate::map::{
        boot::{BootPins, boot, tests::floor_bundle},
        facts::ItemDefinition,
        overlay::TilePos,
    };
    use oteryn_world_bundle::{
        bundle::{Family, PaletteEntry},
        sector::{Attrs, Item, Tile},
        writer::{Sector, write},
    };

    let (bytes, mut pins) = floor_bundle();
    let mut bundle = oteryn_world_bundle::bundle::read(&bytes)?;
    bundle.manifest.palette.truncate(1);
    let reference = |key| index.definition_ref("Item", key, "definition-r1");
    let keys = match scenario {
        Scenario::TerrainFallback => &["oteryn:item.tibia.i593", "oteryn:item.tibia.i594"][..],
        _ => &["oteryn:item.tibia.i385"][..],
    };
    for &key in keys {
        bundle.manifest.palette.push(PaletteEntry {
            key: key.into(),
            family: Family::Item,
            id: reference(key).ok_or("qualified bundle item")?.get() - 1,
            terrain: None,
        });
    }
    let tile = |x, y, with_tool_target| {
        let mut items = vec![Item {
            palette: 0,
            depth: 0,
            attrs: Attrs::default(),
        }];
        if with_tool_target {
            items.push(Item {
                palette: 1,
                depth: 0,
                attrs: Attrs::default(),
            });
        }
        Tile {
            x,
            y,
            flags: 0,
            house: 0,
            zones: Vec::new(),
            items,
        }
    };
    let (lower, mut upper) = match scenario {
        Scenario::DirectionalLanding(first) => (
            vec![tile(11, 10, false)],
            std::iter::once(tile(11, 10, true))
                .chain(LANDINGS[first..].iter().map(|&(x, y)| tile(x, y, false)))
                .collect::<Vec<_>>(),
        ),
        _ => (vec![tile(10, 10, true)], vec![tile(10, 11, false)]),
    };
    upper.sort_by_key(|tile| (tile.y, tile.x));
    bundle.manifest.world.floors.push(-6);
    let sectors = [
        Sector {
            floor: -8,
            sx: 0,
            sy: 0,
            tiles: lower,
        },
        Sector {
            floor: -7,
            sx: 0,
            sy: 0,
            tiles: upper,
        },
        Sector {
            floor: -6,
            sx: 0,
            sy: 0,
            tiles: vec![tile(10, 10, false)],
        },
    ];
    let bytes = write(&bundle.manifest, &sectors, &bundle.spawns)?;
    pins.digest = oteryn_world_bundle::bundle::read(&bytes)?.digest;
    let base = crate::map::load(&bytes, &pins).map_err(debug)?;
    Ok(boot(
        &bytes,
        &BootPins {
            bundle: pins,
            map_revision: crate::map::overlay::map_revision(&base),
            start: TilePos {
                x: 10,
                y: 10,
                floor: -6,
            },
        },
        world,
        channel,
        |key| {
            Some(ItemDefinition {
                reference: reference(key)?,
                solid: Some(false),
                blocks_projectile: false,
                pickupable: false,
                door: false,
            })
        },
    )
    .map_err(debug)?)
}

fn position(x: i32, y: i32, floor: i16) -> crate::foundation::MovementLocalPosition {
    crate::foundation::MovementLocalPosition { x, y, floor }
}

async fn offer(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    fence: crate::durability::item_transfer::CurrentCharacterItemFence,
    (x, y, floor): (u16, u16, i8),
    item: &str,
    count: u16,
    ordinal: u64,
) -> TestResult {
    use oteryn_gameplay_quests::quest::world_callbacks::{Offering, Position};

    super::quest_world_callbacks_fixtures::offering(
        owner,
        fence,
        &Offering {
            position: Position { x, y, floor },
            item: item.into(),
            count,
        },
        ordinal,
    )
    .await
}

type GroundItem = (u32, i64, (i32, i32, i32));

async fn ground_items(h: &Harness) -> TestResult<Vec<GroundItem>> {
    let rows: Vec<(String, i64, Vec<u8>)> = sqlx::query_as(
        "SELECT i.definition_production_key,i.quantity,g.spatial_position
         FROM game_item_ground_locations g JOIN game_item_instances i USING(item_instance_id)
         ORDER BY i.definition_production_key,g.spatial_position,g.item_instance_id",
    )
    .fetch_all(&h.pool)
    .await?;
    rows.into_iter()
        .map(|(item, quantity, bytes)| {
            let cell =
                crate::durability::spell_items_abi::decode_ground_cell(&bytes).map_err(debug)?;
            let appearance = item
                .strip_prefix("oteryn:item.tibia.i")
                .ok_or("fixture ground item")?
                .parse()?;
            Ok((appearance, quantity, (cell.x, cell.y, cell.z)))
        })
        .collect()
}

async fn receipt_counts(h: &Harness) -> TestResult<(i64, i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_item_loop_move_receipts),
                (SELECT count(*) FROM game_map_item_mint_receipts),
                (SELECT count(*) FROM game_item_instances)",
    )
    .fetch_one(&h.pool)
    .await?)
}

async fn climb_reply_lost(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: crate::gameplay_transport::connection::AdmittedSession,
    fence: crate::durability::item_transfer::CurrentCharacterItemFence,
    intent: &UseIntent,
    actor: crate::foundation::ExactActorRef,
    before: crate::foundation::MovementPositionSnapshot,
) -> TestResult {
    use crate::gameplay_transport::{
        capabilities::SelectedCapabilities,
        connection::{
            ConnectionEnd, ControlLossResult, FirstEntryOutcome, IDLE_LIVENESS, serve_admitted,
        },
        tcp_tls::{FAIL_FRAME_WRITE, read_frame, write_frame},
    };
    use oteryn_protocol_oteryn::{
        ClientCommandValue, CommandStatus, MessageType, decode_command_result,
        decode_wire_envelope, encode_client_command,
        world_object::{COMMAND_TYPE_USE_INTENT, decode_use_result, encode_item_use_intent},
    };
    use tokio::io::AsyncWriteExt;

    admitted.runtime_actor = Some(actor);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.item_fence = Some(fence);
    let capabilities = [4, 6, 11, 15, 18];
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &capabilities)
            .ok_or("rope capability selection")?;
    let session = admitted.game_session_id;
    let command_id = admitted.continuity.next_command_id;
    let payload = encode_item_use_intent(intent).map_err(debug)?;
    let command = ClientCommandValue {
        command_id,
        command_type: COMMAND_TYPE_USE_INTENT,
        payload: &payload,
    };
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let frame = encode_client_command(admitted.continuity.connection_generation, &command)
        .map_err(debug)?;
    write_frame(&mut client, &frame).await?;
    let end = crate::durability::DurabilityRoot::with_holder_owner(FAIL_FRAME_WRITE.scope(
        |bytes| {
            decode_wire_envelope(bytes)
                .is_ok_and(|frame| frame.message_type() == MessageType::CommandResult)
        },
        serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS),
    ))
    .await;
    let lost = match end {
        ConnectionEnd::AdmittedThenDisconnected(lost)
        | ConnectionEnd::AdmittedThenControlLost(lost) => lost,
        _ => return Err(format!("lost climb reply ended with {end:?}").into()),
    };
    assert_eq!(lost.continuity.next_command_id, command_id + 1);
    let (climbed, cooldown) = climb_state(owner, actor, session).await?;
    assert_eq!(climbed.position(), position(10, 11, 7));
    assert_eq!(climbed.revision(), before.revision() + 1);

    assert_eq!(
        owner
            .lose_control_for_cause(lost, std::time::Duration::ZERO, None)
            .await,
        ControlLossResult::Recorded,
    );
    let nonce = 81;
    let token = super::house_transfer_fixtures::RecoverySource::token(nonce)?;
    let resumed = super::house_transfer_fixtures::resume_same_session(
        owner,
        session,
        &token,
        nonce,
        &capabilities,
    )
    .await?;
    assert_eq!(resumed.runtime_actor, Some(actor));
    assert_eq!(
        resumed.continuity.connection_generation,
        lost.continuity.connection_generation + 1
    );
    let duplicate =
        encode_client_command(resumed.continuity.connection_generation, &command).map_err(debug)?;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let driving = async {
        write_frame(&mut client, &duplicate).await?;
        loop {
            let bytes = read_frame(&mut client).await?;
            let frame = decode_wire_envelope(&bytes).map_err(debug)?;
            if frame.message_type() == MessageType::CommandResult {
                let result = decode_command_result(frame.payload()).map_err(debug)?;
                assert_eq!(result.command_id, command_id);
                assert_eq!(result.status, CommandStatus::DuplicateReplay);
                assert_eq!(
                    decode_use_result(result.payload).map_err(debug)?,
                    UseDisposition::Committed
                );
                client.shutdown().await?;
                return Ok::<_, Box<dyn std::error::Error>>(());
            }
        }
    };
    let serving = async {
        let end = serve_admitted(&mut server, resumed, owner, IDLE_LIVENESS).await;
        drop(server);
        end
    };
    let (end, reply) = tokio::time::timeout(std::time::Duration::from_secs(30), async {
        tokio::join!(serving, driving)
    })
    .await?;
    reply?;
    assert!(matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)));
    assert_eq!(
        climb_state(owner, actor, session).await?,
        (climbed, cooldown)
    );
    Ok(())
}

async fn climb_state(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    actor: crate::foundation::ExactActorRef,
    session: GameSessionId,
) -> TestResult<(
    crate::foundation::MovementPositionSnapshot,
    oteryn_simulation_determinism::SemanticTimeMicros,
)> {
    use oteryn_gameplay_spell_rules::cast::STAIRHOP_COOLDOWN_KEY;

    let runtime = owner.runtime.lock().await;
    let states = owner.states.spell_states.lock().await;
    let until = states
        .get(&runtime, actor, session)
        .ok_or("climber state")?
        .cooldowns
        .groups
        .get(STAIRHOP_COOLDOWN_KEY)
        .copied()
        .ok_or("climb cooldown")?;
    Ok((runtime.read_actor_position(actor).map_err(debug)?, until))
}

async fn obsolete_pull_generation(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    bundle: &crate::map::boot::BundleWorld,
    actor: crate::foundation::ExactActorRef,
    command: UseCommand,
    intent: UseIntent,
) -> TestResult {
    use crate::gameplay_transport::paced_movement::special_movement::DIRECT_DOOR_GROUND_BARRIER;
    use std::sync::Arc;
    use tokio::sync::Notify;

    let gate =
        oteryn_world_bundle::bundle::placement_key(-8, 11, 10, 1).ok_or("pulled player's gate")?;
    let doors = bundle.facts().doors();
    assert!(matches!(
        doors.toggle(gate, 0, false, 20, true),
        Some(crate::map::door::DoorUse::Toggled { open: true, .. })
    ));
    let session = GameSessionId::decode(&id(73)).map_err(debug)?;
    let peer = {
        let mut runtime = owner.runtime.lock().await;
        let reserved = runtime.reserve_fresh_session(session).map_err(debug)?;
        let peer = runtime.commit_fresh_session(reserved).map_err(debug)?;
        runtime
            .initialize_pinned_test_position(peer, position(11, 10, 8))
            .map_err(debug)?;
        owner
            .states
            .spell_states
            .lock()
            .await
            .initialize(
                &runtime,
                peer,
                session,
                crate::gameplay_transport::actor_spell::tests::FACTS,
                (0, 0),
                owner.owner_now(),
            )
            .ok_or("pulled player state")?;
        peer
    };

    let barrier = Arc::new((Notify::new(), Notify::new()));
    let effects = std::cell::RefCell::new(Vec::new());
    let committed = std::cell::Cell::new(None);
    let operation = DIRECT_DOOR_GROUND_BARRIER.scope(
        Arc::clone(&barrier),
        item_craft::dispatch(owner, actor, command, intent, None),
    );
    let outcome = tokio::time::timeout(
        std::time::Duration::from_secs(30),
        super::vertical_move_fixtures::queue_behind_busy_holder_then(
            owner,
            &barrier,
            operation,
            1,
            async || {
                assert!(owner.states.step_publications.contains(peer, session));
                assert_eq!(doors.revision(gate), 1);
                let at = owner
                    .runtime
                    .lock()
                    .await
                    .read_actor_position(peer)
                    .map_err(debug)?;
                assert_eq!(at.position(), position(11, 11, 7));
                committed.set(Some(at));
                effects.replace(bundle.facts().movement_effects_since(0));
                let mut states = owner.states.spell_states.lock().await;
                let generation = states.cooldown_transport_generation(peer, session);
                states.replace_cooldown_transport(peer, session, generation + 1);
                Ok(())
            },
        ),
    )
    .await??
    .ok_or("rope pull reply")?;
    assert_eq!(outcome.disposition, UseDisposition::Committed);
    let after = owner
        .runtime
        .lock()
        .await
        .read_actor_position(peer)
        .map_err(debug)?;
    assert_eq!(Some(after), committed.get());
    assert_eq!(
        bundle.facts().movement_effects_since(0),
        effects.into_inner()
    );
    assert_eq!(
        doors.revision(gate),
        1,
        "the obsolete publication must leave the gate open"
    );
    assert!(!owner.states.step_publications.contains(peer, session));
    Ok(())
}

async fn replay_client(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: crate::gameplay_transport::connection::AdmittedSession,
    fence: crate::durability::item_transfer::CurrentCharacterItemFence,
    intent: &UseIntent,
    actor: crate::foundation::ExactActorRef,
    scenario: Scenario,
) -> TestResult {
    use crate::gameplay_transport::{
        capabilities::SelectedCapabilities,
        connection::{FirstEntryOutcome, IDLE_LIVENESS, serve_admitted},
        tcp_tls::{read_frame, write_frame},
    };
    use oteryn_dev_client::native_session as native;
    use oteryn_protocol_oteryn::{
        ClientCommandValue, CommandStatus, MessageType, ServerAcceptedValue, decode_state_delta,
        decode_wire_envelope, encode_client_command, encode_server_accepted,
        world_map::STATE_DOMAIN_WORLD_MAP_VIEW,
        world_object::{COMMAND_TYPE_USE_INTENT, encode_item_use_intent},
        world_spatial::{ActorPosition, STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY},
    };
    use std::time::Duration;
    use tokio::io::AsyncWriteExt;

    admitted.runtime_actor = Some(actor);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.item_fence = Some(fence);
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 11, 15, 18])
            .ok_or("native rope capabilities")?;
    let accepted = encode_server_accepted(&ServerAcceptedValue {
        game_session_id: admitted.game_session_id,
        world_id: admitted.world_id,
        channel_id: admitted.channel_id,
        connection_generation: admitted.continuity.connection_generation,
        current_server_sequence: admitted.continuity.server_sequence,
        next_command_id: admitted.continuity.next_command_id,
        schema_revision: 1,
        selected_capabilities: admitted.continuity.selected_capabilities.as_slice(),
    })
    .map_err(debug)?;
    let payload = encode_item_use_intent(intent).map_err(debug)?;
    let use_command = encode_client_command(
        admitted.continuity.connection_generation,
        &ClientCommandValue {
            command_id: admitted.continuity.next_command_id,
            command_type: COMMAND_TYPE_USE_INTENT,
            payload: &payload,
        },
    )
    .map_err(debug)?;

    let (mut server, mut recorder) = tokio::io::duplex(1 << 20);
    let serving = async {
        let end = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await;
        drop(server);
        end
    };
    let recording = async {
        let mut join = vec![accepted];
        loop {
            let bytes = read_frame(&mut recorder).await?;
            let kind = decode_wire_envelope(&bytes).map_err(debug)?.message_type();
            join.push(bytes);
            if kind == MessageType::SnapshotCommit {
                break;
            }
        }
        write_frame(&mut recorder, &use_command).await?;
        let mut frames = Vec::new();
        let (mut reply, mut spatial, mut map) = (false, false, false);
        let mut map_snapshot = false;
        let mut final_sequence = 0;
        loop {
            let bytes = read_frame(&mut recorder).await?;
            let frame = decode_wire_envelope(&bytes).map_err(debug)?;
            final_sequence = final_sequence.max(frame.server_sequence());
            match frame.message_type() {
                MessageType::CommandResult => reply = true,
                MessageType::SnapshotBegin => {
                    final_sequence = final_sequence.max(
                        oteryn_protocol_oteryn::decode_snapshot_begin(frame.payload())?
                            .target_server_sequence,
                    );
                }
                MessageType::SnapshotChunk => {
                    let (_, domains) =
                        oteryn_protocol_oteryn::decode_snapshot_chunk(frame.payload())?;
                    map_snapshot |= domains
                        .iter()
                        .any(|domain| domain.domain_id == STATE_DOMAIN_WORLD_MAP_VIEW);
                }
                MessageType::SnapshotCommit if map_snapshot => map = true,
                MessageType::StateDelta => match decode_state_delta(frame.payload())
                    .map_err(debug)?
                    .domain_id
                {
                    STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY => spatial = true,
                    STATE_DOMAIN_WORLD_MAP_VIEW => map = true,
                    _ => {}
                },
                _ => {}
            }
            frames.push(bytes);
            if reply
                && match scenario {
                    Scenario::ClientClimb => spatial && map,
                    Scenario::ClientPull => map,
                    _ => true,
                }
            {
                recorder.shutdown().await?;
                return Ok::<_, Box<dyn std::error::Error>>((join, frames, final_sequence));
            }
        }
    };
    let (_, recording) = tokio::time::timeout(Duration::from_secs(30), async {
        tokio::join!(serving, recording)
    })
    .await?;
    let (join, frames, final_sequence) = recording?;

    let (mut replay, socket) = tokio::io::duplex(1 << 20);
    let peer = async {
        assert_eq!(
            decode_wire_envelope(&read_frame(&mut replay).await?)
                .map_err(debug)?
                .message_type(),
            MessageType::ClientBootstrap
        );
        for frame in join {
            write_frame(&mut replay, &frame).await?;
        }
        assert_eq!(read_frame(&mut replay).await?, use_command);
        for frame in frames {
            write_frame(&mut replay, &frame).await?;
        }
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let client = async {
        let mut session = native::Session::admit(
            socket,
            native::Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: oteryn_protocol_oteryn::CharacterId::decode(&id(41))
                    .map_err(debug)?,
                admission_material: b"retained fixture admission",
                client_build_id: "m07-rope-replay",
                supported_capabilities: native::CLIENT_SUPPORTED_CAPABILITIES,
                deadline: Duration::from_secs(10),
            },
        )
        .await?;
        let before = session.world_spatial().actor_position;
        let initial_map = session.world_map_snapshot().ok_or("native initial map")?;
        let result = session.world_context_use(&payload).await?;
        let expected_status = if scenario == Scenario::ClientRefusal {
            CommandStatus::Rejected
        } else {
            CommandStatus::Accepted
        };
        assert_eq!(result.status, expected_status);
        assert_eq!(
            session.decode_use_receipt(&result.payload)?.disposition,
            scenario.disposition()
        );
        let mut events = session.take_events();
        while session.last_server_sequence() < final_sequence {
            events.extend(session.wait_for_events(Duration::from_secs(2)).await?);
        }
        assert_eq!(session.last_server_sequence(), final_sequence);
        let map = session
            .world_map_snapshot()
            .ok_or("native map after rope")?;
        let map_updates = events
            .iter()
            .filter(|event| {
                matches!(
                    event,
                    native::SessionEvent::WorldMap(_) | native::SessionEvent::WorldMapSnapshot(_)
                )
            })
            .count();
        match scenario {
            Scenario::ClientClimb => {
                let upstairs = ActorPosition {
                    x: 10,
                    y: 11,
                    floor: 7,
                };
                assert_eq!(
                    before,
                    ActorPosition {
                        x: 10,
                        y: 10,
                        floor: 8
                    }
                );
                assert_eq!(session.world_spatial().actor_position, upstairs);
                assert_eq!(map.header.origin, upstairs);
                assert_eq!(events.iter().filter(|event| matches!(event, native::SessionEvent::WorldSpatialEntities(delta)
                    if delta.value.actor_position == upstairs)).count(), 1);
                assert_eq!(map_updates, 1);
            }
            Scenario::ClientPull => {
                assert_eq!(session.world_spatial().actor_position, before);
                assert_eq!(map_updates, 1);
                let landing = map
                    .tiles
                    .iter()
                    .find(|tile| {
                        tile.position
                            == ActorPosition {
                                x: 11,
                                y: 11,
                                floor: 7,
                            }
                    })
                    .ok_or("pull landing in native map")?;
                let coins = landing
                    .items
                    .iter()
                    .filter(|item| item.appearance_id == 3031)
                    .collect::<Vec<_>>();
                assert_eq!(coins.len(), 1);
                assert_eq!(coins[0].count, 7);
            }
            _ => {
                assert_eq!(session.world_spatial().actor_position, before);
                assert_eq!(map, initial_map);
                assert_eq!(map_updates, 0);
            }
        }
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    tokio::time::timeout(Duration::from_secs(15), async {
        tokio::try_join!(peer, client)
    })
    .await??;
    Ok(())
}
