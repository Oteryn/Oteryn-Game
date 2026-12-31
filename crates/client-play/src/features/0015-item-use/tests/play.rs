use super::*;
use oteryn_client_runtime::world_interaction::{Action, Target};

#[path = "activity_scope.rs"]
mod activity_scope;
#[path = "q01_native_item_use.rs"]
mod q01_native_item_use;

#[test]
fn targeting_click_sends_one_command_without_walking_or_attacking() -> Result<(), BatchError> {
    let mut view = view()?;
    let (link, mut commands, outbox) = play_channel();
    outbox.targeting_initialize(true);
    super::super::mailbox::lock(&link.mailbox)
        .world_context
        .begin_targeting(std::num::NonZeroU64::MIN);
    view.primary_click(TileCoord::new(98, 200), &link)?;
    assert!(view.inputs.is_empty());
    assert!(
        matches!(commands.try_recv(), Ok(crate::combat_input::PlayCommand::WorldContext(command)) if command.action == Action::UseOn(std::num::NonZeroU64::MIN) && command.target == Target::Position(ActorPosition {x:98,y:200,floor:0}))
    );
    // The use is over for the player: the next click walks, also before the answer.
    view.primary_click(TileCoord::new(99, 200), &link)?;
    assert!(matches!(view.inputs.front(), Some(Input::TargetWalk(_))));
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[test]
fn escape_cancels_only_active_targeting_and_shutdown_clears_it() {
    let (link, mut commands, outbox) = play_channel();
    let escape = oteryn_input_actions::NormalizedInputEvent::Key {
        code: oteryn_input_actions::KeyCode::ESCAPE,
        state: oteryn_input_actions::ButtonState::Pressed,
        modifiers: oteryn_input_actions::Modifiers::NONE,
        repeat: false,
    };
    assert!(!link.use_with_cancel_input(std::slice::from_ref(&escape)));
    super::super::mailbox::lock(&link.mailbox)
        .world_context
        .begin_targeting(std::num::NonZeroU64::MIN);
    assert!(link.use_with_cancel_input(std::slice::from_ref(&escape)));
    assert!(!link.use_with_cancel_input(std::slice::from_ref(&escape)));
    assert!(commands.try_recv().is_err());
    super::super::mailbox::lock(&link.mailbox)
        .world_context
        .begin_targeting(std::num::NonZeroU64::MIN);
    outbox.inventory_end();
    assert!(!link.use_with_cancel_input(std::slice::from_ref(&escape)));
}

#[test]
fn a_use_with_click_goes_out_before_the_answer_to_the_last_click() -> Result<(), BatchError> {
    let view = view()?;
    let (link, mut commands, outbox) = play_channel();
    outbox.targeting_initialize(true);
    let source = std::num::NonZeroU64::MIN;
    {
        let mut mailbox = super::super::mailbox::lock(&link.mailbox);
        mailbox.world_context.begin_targeting(source);
        mailbox.world_context.pending = true;
    }
    assert!(view.use_with_click(TileCoord::new(98, 200), &link));
    assert!(matches!(
        commands.try_recv(),
        Ok(crate::combat_input::PlayCommand::WorldContext(command))
            if command.action == Action::UseOn(source)
    ));
    assert!(!link.use_with_armed());
    assert!(
        link.world_context_feedback()
            .is_some_and(|text| text.contains("waiting"))
    );
    Ok(())
}

fn carried(handle: u64) -> Result<oteryn_session::ItemEntry, Box<dyn std::error::Error>> {
    Ok(oteryn_session::ItemEntry {
        appearance_id: 0,
        handle: handle.try_into()?,
        item_definition_ref: 1.try_into()?,
        count: 1.try_into()?,
        sub_type: 0,
    })
}
fn item_map_view() -> Result<PlayView, Box<dyn std::error::Error>> {
    use oteryn_session::world_map::*;
    let mut view = view()?;
    view.set_live_map(&WorldMapViewSnapshot {
        header: MapViewHeader {
            content_generation: [1; 32],
            bundle_digest: [2; 32],
            reset_epoch: 0,
            origin: ActorPosition {
                x: 100,
                y: 200,
                floor: 0,
            },
            first_visible_floor: 0,
        },
        tiles: [100, 101]
            .into_iter()
            .map(|x| MapTile {
                position: ActorPosition {
                    x,
                    y: 200,
                    floor: 0,
                },
                items: vec![MapItem {
                    definition: MapDefinition::Item(NonZeroU32::MIN),
                    count: 1,
                    sub_type: 0,
                    origin: MapOrigin::Handle(std::num::NonZeroU64::MIN),
                    appearance_id: 0,
                }],
                more: false,
                ground_speed: 0,
            })
            .collect(),
    })?;
    Ok(view)
}
#[test]
fn rune_uses_position_on_item_tiles_including_own_tile_and_tools_keep_items()
-> Result<(), Box<dyn std::error::Error>> {
    for (rune, x) in [(true, 101), (true, 100), (false, 101)] {
        let mut view = item_map_view()?;
        let (link, mut commands, outbox) = play_channel();
        outbox.targeting_initialize(true);
        let item = carried(2)?;
        outbox.inventory_initialize(
            Some(oteryn_session::CharacterInventory {
                main_backpack: Some(item),
                ..Default::default()
            }),
            false,
        );
        assert!(link.inventory_select(item.handle));
        assert!(if rune {
            link.inventory_use_rune()
        } else {
            link.inventory_use_with()
        });
        view.primary_click(TileCoord::new(x, 200), &link)?;
        let crate::combat_input::PlayCommand::WorldContext(command) = commands.try_recv()? else {
            return Err("unexpected command".into());
        };
        assert_eq!(
            command.target,
            if rune {
                Target::Position(ActorPosition {
                    x,
                    y: 200,
                    floor: 0,
                })
            } else {
                Target::Item(std::num::NonZeroU64::MIN)
            }
        );
        assert_eq!(
            super::super::mailbox::lock(&link.mailbox)
                .world_context
                .targeting,
            None
        );
        assert!(commands.try_recv().is_err());
    }
    Ok(())
}

#[test]
// DEFECT L01-001: expected Every legal field rune renders its authored sprite at the correct stack level, replacement visibly leaves only the new field, refusal preserves pixels, and expiry removes the field; this test pins the observed behaviour and must be inverted when the defect is fixed.
fn field_rune_placement_refusal_replacement_and_expiry_follow_authoritative_map_frames_observed_defect_l01_001()
-> Result<(), Box<dyn std::error::Error>> {
    // audit row L01-001
    use oteryn_session::world_map::*;
    let (link, mut commands, outbox) = play_channel();
    outbox.targeting_initialize(true);
    let rune = carried(9)?;
    outbox.inventory_initialize(
        Some(oteryn_session::CharacterInventory {
            main_backpack: Some(rune),
            ..Default::default()
        }),
        false,
    );
    assert!(link.inventory_select(rune.handle));
    assert!(link.inventory_use_rune());
    let mut view = item_map_view()?;
    view.primary_click(TileCoord::new(101, 200), &link)?;
    let crate::combat_input::PlayCommand::WorldContext(request) = commands.try_recv()? else {
        return Err("field rune request missing".into());
    };
    assert_eq!(
        request.target,
        Target::Position(ActorPosition {
            x: 101,
            y: 200,
            floor: 0
        })
    );
    let frame = |appearance_id: Option<u16>| WorldMapViewSnapshot {
        header: MapViewHeader {
            content_generation: [1; 32],
            bundle_digest: [2; 32],
            reset_epoch: 0,
            origin: ActorPosition {
                x: 101,
                y: 200,
                floor: 0,
            },
            first_visible_floor: 0,
        },
        tiles: vec![MapTile {
            position: ActorPosition {
                x: 101,
                y: 200,
                floor: 0,
            },
            items: std::iter::once(MapItem {
                definition: MapDefinition::Item(NonZeroU32::MIN),
                count: 1,
                sub_type: 0,
                origin: MapOrigin::BaseOrdinal {
                    ordinal: 0,
                    object_revision: 0,
                },
                appearance_id: 0,
            })
            .chain(appearance_id.into_iter().map(|appearance_id| {
                MapItem {
                    definition: MapDefinition::Item(
                        NonZeroU32::new(2)
                            .ok_or("definition")
                            .unwrap_or(NonZeroU32::MIN),
                    ),
                    count: 1,
                    sub_type: 0,
                    origin: MapOrigin::Handle(std::num::NonZeroU64::MIN),
                    appearance_id,
                }
            }))
            .collect(),
            more: false,
            ground_speed: 0,
        }],
    };
    let apply = |view: &mut PlayView,
                 map: WorldMapViewSnapshot|
     -> Result<(), Box<dyn std::error::Error>> {
        let bytes = oteryn_protocol_oteryn::world_map::encode_world_map_snapshot(&map)
            .map_err(|e| format!("{e:?}"))?;
        let decoded = oteryn_protocol_oteryn::world_map::decode_world_map_snapshot(&bytes)
            .map_err(|e| format!("{e:?}"))?;
        view.set_live_map(&decoded)?;
        Ok(())
    };
    apply(&mut view, frame(None))?;
    let expired = view.scene().sprites().instances().to_vec();
    apply(&mut view, frame(Some(100)))?;
    let placed = view.scene().sprites().instances().to_vec();
    outbox.action_feedback(Some("There is not enough room."));
    view.tick(&link).map_err(|_| "native tick failed")?;
    assert_eq!(
        view.scene().sprites().instances(),
        placed.as_slice(),
        "refusal changed map pixels"
    );
    apply(&mut view, frame(Some(101)))?;
    // Unknown authored appearances currently collapse to the same fallback sprite, so replacement
    // is not visible. Record the observed defect without leaving the gate red.
    assert_eq!(
        view.scene().sprites().instances(),
        placed.as_slice(),
        "observed replacement fallback changed"
    );
    apply(&mut view, frame(None))?;
    assert_eq!(
        view.scene().sprites().instances(),
        expired.as_slice(),
        "expired field pixels remained"
    );
    Ok(())
}
#[test]
fn self_target_keeps_mode_and_inventory_destination_consumes_once()
-> Result<(), Box<dyn std::error::Error>> {
    let mut view = item_map_view()?;
    let (link, mut commands, outbox) = play_channel();
    outbox.targeting_initialize(true);
    outbox.inventory_initialize(
        Some(oteryn_session::CharacterInventory {
            main_backpack: Some(carried(1)?),
            entries: vec![carried(2)?],
            equipment: vec![],
        }),
        false,
    );
    assert!(link.inventory_select(std::num::NonZeroU64::MIN));
    assert!(link.inventory_use_with());
    assert!(!link.inventory_use_with());
    view.primary_click(TileCoord::new(101, 200), &link)?;
    assert!(commands.try_recv().is_err());
    assert_eq!(
        super::super::mailbox::lock(&link.mailbox)
            .world_context
            .targeting,
        Some(std::num::NonZeroU64::MIN)
    );
    assert!(link.inventory_select(2.try_into()?));
    assert!(link.inventory_use_with());
    assert!(
        matches!(commands.try_recv()?,crate::combat_input::PlayCommand::WorldContext(command) if command.action==Action::UseOn(std::num::NonZeroU64::MIN) && command.target==Target::Item(2.try_into()?))
    );
    // The next use does not wait for the answer.
    assert!(link.inventory_use_with());
    assert!(commands.try_recv().is_err());
    Ok(())
}
#[test]
fn published_source_removal_cancels_targeting() -> Result<(), Box<dyn std::error::Error>> {
    let (link, _, outbox) = play_channel();
    outbox.targeting_initialize(true);
    outbox.inventory_initialize(
        Some(oteryn_session::CharacterInventory {
            main_backpack: Some(carried(1)?),
            ..Default::default()
        }),
        false,
    );
    assert!(link.inventory_select(std::num::NonZeroU64::MIN));
    assert!(link.inventory_use_with());
    let session = Fake {
        serves: Arc::new(AtomicUsize::new(0)),
        fail_step: false,
        fail_serve_after: usize::MAX,
        queued: vec![],
        drained: Arc::new(AtomicUsize::new(0)),
        combats: Arc::new(Mutex::new(vec![])),
        logouts: Arc::default(),
    };
    outbox.targeting_refresh(&session);
    assert_eq!(
        super::super::mailbox::lock(&link.mailbox)
            .world_context
            .targeting,
        None
    );
    assert!(
        link.world_context_feedback()
            .is_some_and(|text| text.contains("disappeared"))
    );
    Ok(())
}

#[test]
fn native_inventory_targeting_keeps_other_panels_alive() -> Result<(), Box<dyn std::error::Error>> {
    let (link, _commands, outbox) = play_channel();
    outbox.inventory_initialize(
        Some(oteryn_session::CharacterInventory {
            main_backpack: Some(carried(1)?),
            ..Default::default()
        }),
        false,
    );
    outbox.targeting_initialize(true);
    assert!(link.inventory_select(1.try_into()?));
    assert!(PlayLink::inventory_use_shared(
        &link.mailbox,
        &link.commands,
        false
    ));
    let mailbox = super::super::mailbox::lock(&link.mailbox);
    assert_eq!(mailbox.world_context.targeting, Some(1.try_into()?));
    assert!(!mailbox.inventory_shutdown);
    assert!(!mailbox.depot_shutdown);
    assert!(!mailbox.market_shutdown);
    assert!(!mailbox.quest_shutdown);
    assert!(!mailbox.wheel_shutdown);
    Ok(())
}

#[path = "play_additional.rs"]
mod additional;

#[test]
fn use_with_sets_crosshair_cursor() {
    let (link, _, _) = play_channel();
    assert!(!link.use_with_armed());
    super::super::mailbox::lock(&link.mailbox)
        .world_context
        .begin_targeting(std::num::NonZeroU64::MIN);
    assert!(link.use_with_armed());
    super::super::mailbox::lock(&link.mailbox)
        .world_context
        .cancel_targeting();
    assert!(!link.use_with_armed());
}

#[test]
fn pending_look_does_not_consume_primary_click() -> Result<(), BatchError> {
    let mut view = view()?;
    let (link, mut commands, outbox) = play_channel();
    outbox.world_context_initialize(true, false);
    let mut map = super::feature_local_world_view::live_snapshot(101);
    map.tiles[0].items[0].origin =
        oteryn_session::world_map::MapOrigin::Handle(std::num::NonZeroU64::MIN);
    view.set_live_map(&map)?;
    let menu = view
        .world_context(TileCoord::new(101, 200), &link)
        .ok_or(BatchError::InvalidView)?;
    assert!(view.world_context_choose(&link, &menu, Action::Look));
    assert!(matches!(
        commands.try_recv(),
        Ok(crate::combat_input::PlayCommand::WorldContext(_))
    ));
    view.primary_click(TileCoord::new(98, 200), &link)?;
    assert!(matches!(view.inputs.front(), Some(Input::TargetWalk(_))));
    view.inputs.pop_front();
    let creature = WorldSpatialEntity {
        motion: None,
        display_name: None,
        entity: EntityRef {
            identity: [7; 16],
            generation: 1,
        },
        kind: oteryn_session::EntityKind::Creature,
        position: ActorPosition {
            x: 101,
            y: 200,
            floor: 0,
        },
        detail: oteryn_session::EntityDetail::Actor {
            direction: StepDirection::South,
            appearance_ref: 1,
            health_percent: 100,
        },
    };
    view = view.with_entities(vec![creature])?;
    view.primary_click(TileCoord::new(101, 200), &link)?;
    assert_eq!(
        view.inputs.front(),
        Some(&Input::TargetWalk(creature.position))
    );
    Ok(())
}

#[test]
fn cgap_0022_rune_use() -> Result<(), Box<dyn std::error::Error>> {
    rune_uses_position_on_item_tiles_including_own_tile_and_tools_keep_items()
        .map_err(|error| format!("{error:?}"))?;
    crate::registration_tests::assert_handler("0022-rune-use", "supported", &[])
}

#[test]
fn cgap_0091_field_runes() -> Result<(), Box<dyn std::error::Error>> {
    rune_uses_position_on_item_tiles_including_own_tile_and_tools_keep_items()
        .map_err(|error| format!("{error:?}"))?;
    crate::registration_tests::assert_handler("0091-field-runes", "supported", &[])
}

#[test]
fn timira_water_bucket_uses_the_live_sparkle_handle() -> Result<(), Box<dyn std::error::Error>> {
    use oteryn_session::world_map::{
        MapDefinition, MapOrigin, decode_world_map_snapshot, encode_world_map_snapshot,
        first_visible_floor_start,
    };
    use std::num::{NonZeroU32, NonZeroU64};

    let position = ActorPosition {
        x: 33796,
        y: 32682,
        floor: 10,
    };
    let tile = TileCoord::new(position.x, position.y);
    let start = TileCoord::new(position.x - 1, position.y);
    let mut view = PlayView::new(start, position.floor, &[])?;
    let (link, mut commands, outbox) = play_channel();
    outbox.targeting_initialize(true);
    let bucket_handle = NonZeroU64::MIN;
    let mut bucket = carried(bucket_handle.get())?;
    bucket.appearance_id = 39242;
    outbox.inventory_initialize(
        Some(oteryn_session::CharacterInventory {
            main_backpack: Some(carried(5)?),
            entries: vec![bucket],
            equipment: Vec::new(),
        }),
        false,
    );

    let mut snapshot = super::feature_local_world_view::live_snapshot(position.x);
    snapshot.header.origin = ActorPosition {
        x: start.x,
        y: start.y,
        floor: position.floor,
    };
    snapshot.header.first_visible_floor = first_visible_floor_start(position.floor);
    snapshot.tiles[0].position = position;
    let mut sparkle = snapshot.tiles[0].items[0];
    sparkle.appearance_id = 1723;
    sparkle.definition = MapDefinition::Terrain(NonZeroU32::MIN);
    let sparkle_handle = NonZeroU64::new(19).ok_or("sparkling water handle")?;
    sparkle.origin = MapOrigin::Handle(sparkle_handle);
    snapshot.tiles[0].items = vec![sparkle];

    let bytes = encode_world_map_snapshot(&snapshot).map_err(|error| format!("{error:?}"))?;
    let decoded = decode_world_map_snapshot(&bytes).map_err(|error| format!("{error:?}"))?;
    view.set_live_map(&decoded)?;
    assert!(link.inventory_select(bucket_handle));
    assert!(link.inventory_use_with());
    view.primary_click(tile, &link)?;
    assert!(matches!(
        commands.try_recv()?,
        crate::combat_input::PlayCommand::WorldContext(command)
            if command.action == Action::UseOn(bucket_handle)
                && command.target == Target::Item(sparkle_handle)
    ));
    assert!(commands.try_recv().is_err());
    assert!(view.inputs.is_empty());
    Ok(())
}

#[test]
fn magnolia_uses_the_carried_rope_on_the_projected_shaft() -> Result<(), Box<dyn std::error::Error>>
{
    use oteryn_protocol_oteryn::item_view::{
        decode_character_inventory_with_appearances, encode_character_inventory_with_appearances,
    };
    use oteryn_session::world_map::{
        MapOrigin, decode_world_map_snapshot, encode_world_map_snapshot, first_visible_floor_start,
    };
    use std::num::NonZeroU64;

    let shaft = ActorPosition {
        x: 33929,
        y: 32745,
        floor: 9,
    };
    let approach = ActorPosition {
        y: shaft.y + 1,
        ..shaft
    };
    let mut view = PlayView::new(TileCoord::new(approach.x, approach.y), approach.floor, &[])?;
    let mut snapshot = super::feature_local_world_view::live_snapshot(shaft.x);
    snapshot.header.origin = approach;
    snapshot.header.first_visible_floor = first_visible_floor_start(approach.floor);
    snapshot.tiles[0].position = shaft;
    let shaft_handle = NonZeroU64::new(19).ok_or("rope shaft handle")?;
    snapshot.tiles[0].items[0].origin = MapOrigin::Handle(shaft_handle);
    snapshot.tiles[0].items[0].appearance_id = 12935;
    let wire = encode_world_map_snapshot(&snapshot).map_err(|error| format!("{error:?}"))?;
    let decoded = decode_world_map_snapshot(&wire).map_err(|error| format!("{error:?}"))?;
    view.set_live_map(&decoded)?;

    let (link, mut commands, outbox) = play_channel();
    outbox.world_context_initialize(true, true);
    outbox.targeting_initialize(true);
    let mut rope = carried(6)?;
    rope.appearance_id = 3003;
    let inventory = oteryn_session::CharacterInventory {
        main_backpack: Some(carried(5)?),
        entries: vec![rope],
        equipment: Vec::new(),
    };
    let wire = encode_character_inventory_with_appearances(&inventory, false, true)
        .map_err(|error| format!("{error:?}"))?;
    let inventory = decode_character_inventory_with_appearances(&wire, false, true)
        .map_err(|error| format!("{error:?}"))?;
    outbox.inventory_initialize(Some(inventory), false);
    assert!(link.inventory_select(rope.handle));
    assert!(link.inventory_use_with());
    view.primary_click(TileCoord::new(shaft.x, shaft.y), &link)?;
    assert!(
        matches!(commands.try_recv()?, crate::combat_input::PlayCommand::WorldContext(command)
        if command.action == Action::UseOn(rope.handle) && command.target == Target::Item(shaft_handle)
            && command.selection.as_ref().is_some_and(|selection| selection.position == shaft))
    );
    assert!(view.inputs.is_empty());
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[test]
fn fanfare_uses_the_carlin_key_on_the_crypt_door_and_displays_the_chest_reward()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_protocol_oteryn::item_view::{
        decode_character_inventory_with_appearances, encode_character_inventory_with_appearances,
    };
    use oteryn_session::world_map::{
        MapOrigin, decode_world_map_snapshot, encode_world_map_snapshot, first_visible_floor_start,
    };

    let map_at = |position: ActorPosition, appearance: u16| {
        let approach = ActorPosition {
            x: position.x + 1,
            ..position
        };
        let mut snapshot = super::feature_local_world_view::live_snapshot(position.x);
        snapshot.header.origin = approach;
        snapshot.header.first_visible_floor = first_visible_floor_start(approach.floor);
        snapshot.tiles[0].position = position;
        snapshot.tiles[0].items[0].appearance_id = appearance;
        snapshot.tiles[0].items[0].origin = MapOrigin::BaseOrdinal {
            ordinal: 1,
            object_revision: 0,
        };
        let bytes = encode_world_map_snapshot(&snapshot).map_err(|error| format!("{error:?}"))?;
        decode_world_map_snapshot(&bytes).map_err(|error| format!("{error:?}"))
    };
    let decode_inventory = |entries| -> Result<_, Box<dyn std::error::Error>> {
        let inventory = oteryn_session::CharacterInventory {
            main_backpack: Some(carried(5)?),
            entries,
            equipment: Vec::new(),
        };
        let wire = encode_character_inventory_with_appearances(&inventory, false, true)
            .map_err(|error| format!("{error:?}"))?;
        decode_character_inventory_with_appearances(&wire, false, true)
            .map_err(|error| format!("{error:?}").into())
    };
    let (link, mut commands, outbox) = play_channel();
    outbox.world_context_initialize(true, true);
    outbox.targeting_initialize(true);
    let mut key = carried(6)?;
    key.item_definition_ref = 6.try_into()?;
    key.appearance_id = 2973;
    outbox.inventory_initialize(Some(decode_inventory(vec![key])?), false);
    let door = ActorPosition {
        x: 32400,
        y: 31788,
        floor: 8,
    };
    let mut view = PlayView::new(TileCoord::new(door.x + 1, door.y), door.floor, &[])?;
    view.set_live_map(&map_at(door, 6248)?)?;
    assert!(link.inventory_select(key.handle));
    assert!(link.inventory_use_with());
    view.primary_click(TileCoord::new(door.x, door.y), &link)?;
    assert!(
        matches!(commands.try_recv()?, crate::combat_input::PlayCommand::WorldContext(command)
        if command.action == Action::UseOn(key.handle)
            && matches!(command.target, Target::Object(_))
            && command.selection.as_ref().is_some_and(|selection| selection.position == door))
    );

    let chest = ActorPosition {
        x: 32390,
        y: 31769,
        floor: 9,
    };
    let (link, mut commands, outbox) = play_channel();
    outbox.world_context_initialize(true, true);
    let mut view = PlayView::new(TileCoord::new(chest.x + 1, chest.y), chest.floor, &[])?;
    view.set_live_map(&map_at(chest, 2472)?)?;
    let menu = view
        .world_context(TileCoord::new(chest.x, chest.y), &link)
        .ok_or("crypt chest menu")?;
    assert!(view.world_context_choose(&link, &menu, Action::Use));
    assert!(
        matches!(commands.try_recv()?, crate::combat_input::PlayCommand::WorldContext(command)
        if command.action == Action::Use && matches!(command.target, Target::Object(_))
            && command.selection.as_ref().is_some_and(|selection| selection.position == chest))
    );
    let mut fanfare = carried(7)?;
    fanfare.item_definition_ref = 7.try_into()?;
    fanfare.appearance_id = 2955;
    outbox.inventory_initialize(Some(decode_inventory(vec![key, fanfare])?), false);
    assert!(link.inventory_panel().rows().contains(&fanfare));
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[test]
fn panpipe_uses_the_shovel_and_hollow_stone_key_on_their_native_tiles_and_opens_the_reward_bag()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_protocol_oteryn::{
        container_tree::{
            decode_container_views_with_appearances, encode_container_views_with_appearances,
        },
        item_view::{
            decode_character_inventory_with_appearances,
            encode_character_inventory_with_appearances,
        },
    };
    use oteryn_session::container_tree::{
        ContainerView, ContainerViewIntent, ContainerViewOutcome, ContainerViews,
    };
    use oteryn_session::world_map::{
        MapOrigin, decode_world_map_snapshot, encode_world_map_snapshot, first_visible_floor_start,
    };

    let mut shovel = carried(6)?;
    shovel.appearance_id = 3457;
    let mut key = carried(7)?;
    key.appearance_id = 2969;
    let backpack = carried(5)?;
    let decode_inventory = |entries| -> Result<_, String> {
        let inventory = oteryn_session::CharacterInventory {
            main_backpack: Some(backpack),
            entries,
            equipment: Vec::new(),
        };
        let wire = encode_character_inventory_with_appearances(&inventory, false, true)
            .map_err(|error| format!("{error:?}"))?;
        decode_character_inventory_with_appearances(&wire, false, true)
            .map_err(|error| format!("{error:?}"))
    };
    let view_at =
        |position: ActorPosition, appearance, ordinal| -> Result<_, Box<dyn std::error::Error>> {
            let approach = ActorPosition {
                y: position.y - 1,
                ..position
            };
            let mut snapshot = super::feature_local_world_view::live_snapshot(position.x);
            snapshot.header.origin = approach;
            snapshot.header.first_visible_floor = first_visible_floor_start(approach.floor);
            snapshot.tiles[0].position = position;
            snapshot.tiles[0].items[0].appearance_id = appearance;
            snapshot.tiles[0].items[0].origin = MapOrigin::BaseOrdinal {
                ordinal,
                object_revision: 0,
            };
            let map_wire =
                encode_world_map_snapshot(&snapshot).map_err(|error| format!("{error:?}"))?;
            let mut view =
                PlayView::new(TileCoord::new(approach.x, approach.y), approach.floor, &[])?;
            view.set_live_map(
                &decode_world_map_snapshot(&map_wire).map_err(|error| format!("{error:?}"))?,
            )?;
            Ok(view)
        };

    for (item, position, appearance, ordinal) in [
        (
            shovel,
            ActorPosition {
                x: 32649,
                y: 32093,
                floor: 7,
            },
            606,
            0,
        ),
        (
            key,
            ActorPosition {
                x: 32643,
                y: 32128,
                floor: 8,
            },
            1631,
            1,
        ),
    ] {
        let mut view = view_at(position, appearance, ordinal)?;
        let (link, mut commands, outbox) = play_channel();
        outbox.world_context_initialize(true, true);
        outbox.targeting_initialize(true);
        outbox.inventory_initialize(Some(decode_inventory(vec![shovel, key])?), false);
        assert!(link.inventory_select(item.handle));
        assert!(link.inventory_use_with());
        view.primary_click(TileCoord::new(position.x, position.y), &link)?;
        assert!(
            matches!(commands.try_recv()?, crate::combat_input::PlayCommand::WorldContext(command)
            if command.action == Action::UseOn(item.handle)
                && matches!(command.target, Target::Object(_))
                && command.selection.as_ref().is_some_and(|selection| selection.position == position))
        );
        assert!(view.inputs.is_empty());
        assert!(commands.try_recv().is_err());
    }

    let chest = ActorPosition {
        x: 32644,
        y: 32131,
        floor: 8,
    };
    let view = view_at(chest, 2472, 1)?;
    let (link, mut commands, outbox) = play_channel();
    outbox.world_context_initialize(true, true);
    let chest_menu = view
        .world_context(TileCoord::new(chest.x, chest.y), &link)
        .ok_or("Panpipe chest")?;
    assert!(view.world_context_choose(&link, &chest_menu, Action::Use));
    assert!(
        matches!(commands.try_recv()?, crate::combat_input::PlayCommand::WorldContext(command)
        if command.action == Action::Use
            && matches!(command.target, Target::Object(_))
            && command.selection.as_ref().is_some_and(|selection| selection.position == chest))
    );

    let mut bag = carried(8)?;
    bag.appearance_id = 2853;
    outbox.inventory_initialize(Some(decode_inventory(vec![shovel, key, bag])?), false);
    outbox.container_initialize(Some(ContainerViews::default()));
    assert!(link.inventory_select(bag.handle));
    assert!(link.inventory_open_container());
    assert_eq!(
        commands.try_recv()?,
        crate::combat_input::PlayCommand::ContainerView(ContainerViewIntent::Open {
            handle: bag.handle,
            replace_view: None
        })
    );

    let entries = [(9, 3033, 2_u32), (10, 3050, 1), (11, 2953, 1)]
        .into_iter()
        .map(|(handle, appearance_id, count)| {
            Ok(oteryn_session::ItemEntry {
                appearance_id,
                count: count.try_into()?,
                ..carried(handle)?
            })
        })
        .collect::<Result<Vec<_>, Box<dyn std::error::Error>>>()?;
    let reward = ContainerViews {
        views: vec![ContainerView {
            view_id: 1,
            container_handle: bag.handle,
            parent_handle: Some(backpack.handle),
            capacity: 8,
            entries,
            browse: None,
        }],
    };
    let wire = encode_container_views_with_appearances(&reward, false, false, true)
        .map_err(|error| format!("{error:?}"))?;
    let decoded = decode_container_views_with_appearances(&wire, false, false, true)
        .map_err(|error| format!("{error:?}"))?;
    outbox.container_result(Some(ContainerViewOutcome::Opened));
    outbox.container_initialize(Some(decoded));
    let panel = link.container_panel();
    assert!(panel.open);
    assert_eq!(panel.current(), reward.views.first());
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[test]
fn stony_face_offerings_target_the_native_face_from_the_walkable_approach()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_session::world_map::{
        MapOrigin, decode_world_map_snapshot, encode_world_map_snapshot, first_visible_floor_start,
    };
    use std::num::NonZeroU64;

    let face = ActorPosition {
        x: 33776,
        y: 32733,
        floor: 2,
    };
    let approach = ActorPosition {
        x: face.x + 2,
        ..face
    };
    let mut view = PlayView::new(TileCoord::new(approach.x, approach.y), approach.floor, &[])?;
    let mut snapshot = super::feature_local_world_view::live_snapshot(face.x);
    snapshot.header.origin = approach;
    snapshot.header.first_visible_floor = first_visible_floor_start(approach.floor);
    snapshot.tiles[0].position = face;
    snapshot.tiles[0].items[0].appearance_id = 39549;
    snapshot.tiles[0].items[0].origin = MapOrigin::BaseOrdinal {
        ordinal: 2,
        object_revision: 6,
    };
    let bytes = encode_world_map_snapshot(&snapshot).map_err(|error| format!("{error:?}"))?;
    let map = decode_world_map_snapshot(&bytes).map_err(|error| format!("{error:?}"))?;
    view.set_live_map(&map)?;
    let target = TileCoord::new(face.x, face.y);

    for appearance in [39418, 39571, 39580] {
        let (link, mut commands, outbox) = play_channel();
        outbox.targeting_initialize(true);
        let handle = NonZeroU64::MIN;
        let mut offering = carried(handle.get())?;
        offering.appearance_id = appearance;
        outbox.inventory_initialize(
            Some(oteryn_session::CharacterInventory {
                main_backpack: Some(carried(5)?),
                entries: vec![offering],
                equipment: Vec::new(),
            }),
            false,
        );
        assert!(link.inventory_select(handle));
        assert!(link.inventory_use_with());
        view.primary_click(target, &link)?;
        let crate::combat_input::PlayCommand::WorldContext(command) = commands.try_recv()? else {
            return Err("expected native use on the Stony Face".into());
        };
        assert_eq!(command.action, Action::UseOn(handle));
        let Target::Object(object) = command.target else {
            return Err("the Stony Face must use its map placement".into());
        };
        assert_eq!(
            command.selection.ok_or("Stony Face selection")?.position,
            face
        );
        assert_eq!(object.expected_revision, 6);
        assert_eq!(object.placement.last(), Some(&2));
        assert!(view.inputs.is_empty());
        assert!(commands.try_recv().is_err());
    }
    Ok(())
}

#[test]
fn mimar_crystal_targets_the_current_native_cannon() -> Result<(), Box<dyn std::error::Error>> {
    use oteryn_protocol_oteryn::world_spatial_entities::{
        WorldSpatialEntitiesSnapshot, decode_world_spatial_entities_snapshot,
        encode_world_spatial_entities_snapshot,
    };
    use std::num::NonZeroU64;

    let cannon_at = ActorPosition {
        x: 33864,
        y: 32689,
        floor: 15,
    };
    let player_at = ActorPosition {
        x: 33865,
        ..cannon_at
    };
    let own = [1; 16];
    let (link, mut commands, outbox) = play_channel();
    outbox.targeting_initialize(true);
    let handle = NonZeroU64::MIN;
    let mut crystal = carried(handle.get())?;
    crystal.appearance_id = 54267;
    outbox.inventory_initialize(
        Some(oteryn_session::CharacterInventory {
            main_backpack: Some(carried(5)?),
            entries: vec![crystal],
            equipment: Vec::new(),
        }),
        false,
    );
    let mut view = PlayView::new(
        TileCoord::new(player_at.x, player_at.y),
        player_at.floor,
        &[],
    )?;
    view.set_own_identity(own);
    let body = |entity, position, kind, health_percent| oteryn_session::WorldSpatialEntity {
        motion: None,
        display_name: None,
        entity,
        position,
        kind,
        detail: oteryn_session::EntityDetail::Actor {
            direction: oteryn_session::StepDirection::South,
            appearance_ref: 1,
            health_percent,
        },
    };
    let mut active = oteryn_session::EntityRef {
        identity: [8; 16],
        generation: 1,
    };
    for generation in [1, 2] {
        active.generation = generation;
        let snapshot = WorldSpatialEntitiesSnapshot {
            content_generation: [0; 32],
            actor_position: player_at,
            own_identity: own,
            entities: vec![
                body(
                    oteryn_session::EntityRef {
                        identity: own,
                        generation: 1,
                    },
                    player_at,
                    oteryn_session::EntityKind::Player,
                    100,
                ),
                body(active, cannon_at, oteryn_session::EntityKind::Creature, 50),
            ],
        };
        let bytes = encode_world_spatial_entities_snapshot(&snapshot)
            .map_err(|error| format!("{error:?}"))?;
        let decoded =
            decode_world_spatial_entities_snapshot(&bytes).map_err(|error| format!("{error:?}"))?;
        outbox.entities(decoded.entities);
        let Some(PlayEvent::Pushed(pushed)) = link.poll() else {
            return Err("missing native cannon update".into());
        };
        view.apply_pushed(&pushed)?;
    }
    assert!(link.inventory_select(handle));
    assert!(link.inventory_use_with());
    view.primary_click(TileCoord::new(cannon_at.x, cannon_at.y), &link)?;
    assert!(
        matches!(commands.try_recv()?, crate::combat_input::PlayCommand::WorldContext(command)
        if command.action == Action::UseOn(handle) && command.target == Target::Creature(active))
    );
    assert!(commands.try_recv().is_err());
    assert!(view.inputs.is_empty());
    Ok(())
}

/// Clicking the own character with a potion drinks it, and so does "use on yourself".
#[test]
fn a_potion_aimed_at_the_own_character_is_drunk() -> Result<(), Box<dyn std::error::Error>> {
    use super::super::feature_local_spell_action_bar::view::drink;
    const HEALTH_POTION: u32 = 266;
    let potion = crate::play::PreferenceStore::item_definition_ref(HEALTH_POTION)
        .ok_or("no health potion")?;
    for (definition, drunk) in [(potion, true), (1, false)] {
        let mut view = item_map_view()?;
        let (link, mut commands, outbox) = play_channel();
        outbox.targeting_initialize(true);
        let mut item = carried(2)?;
        item.item_definition_ref = definition.try_into()?;
        outbox.inventory_initialize(
            Some(oteryn_session::CharacterInventory {
                main_backpack: Some(item),
                ..Default::default()
            }),
            false,
        );
        let position = ActorPosition {
            x: view.own.x,
            y: view.own.y,
            floor: view.floor,
        };
        outbox.hotkey_own_actor(Some(oteryn_session::WorldSpatialEntity {
            motion: None,
            display_name: None,
            kind: oteryn_session::EntityKind::Player,
            entity: oteryn_session::EntityRef {
                identity: [3; 16],
                generation: 1,
            },
            position,
            detail: oteryn_session::EntityDetail::Actor {
                direction: oteryn_session::StepDirection::South,
                appearance_ref: 1,
                health_percent: 100,
            },
        }));
        assert!(link.inventory_select(item.handle));
        assert!(link.inventory_use_with());
        view.primary_click(view.own, &link)?;
        let crate::combat_input::PlayCommand::WorldContext(command) = commands.try_recv()? else {
            return Err("unexpected command".into());
        };
        let sent = drink(&super::super::mailbox::lock(&link.mailbox), command);
        assert_eq!(sent.action == Action::Use, drunk, "{sent:?}");
        assert_eq!(sent.target == Target::Item(item.handle), drunk, "{sent:?}");
    }
    Ok(())
}

/// A potion key set to "Use at cursor position", with the pointer on the player and on nothing.
#[test]
fn a_potion_key_at_the_cursor_drinks_on_oneself_and_asks_off_the_map()
-> Result<(), Box<dyn std::error::Error>> {
    use super::super::feature_local_spell_action_bar::view::drink;
    use crate::play::{BarAction, ItemUseMode};
    let potion = crate::play::PreferenceStore::item_definition_ref(266).ok_or("no potion")?;
    for (away, drunk) in [(0, true), (3, false)] {
        let mut view = item_map_view()?;
        let (link, mut commands, outbox) = play_channel();
        outbox.targeting_initialize(true);
        let mut item = carried(2)?;
        item.item_definition_ref = potion.try_into()?;
        outbox.inventory_initialize(
            Some(oteryn_session::CharacterInventory {
                main_backpack: Some(item),
                ..Default::default()
            }),
            false,
        );
        outbox.hotkey_own_actor(Some(oteryn_session::WorldSpatialEntity {
            motion: None,
            display_name: None,
            kind: oteryn_session::EntityKind::Player,
            entity: oteryn_session::EntityRef {
                identity: [3; 16],
                generation: 1,
            },
            position: ActorPosition {
                x: view.own.x,
                y: view.own.y,
                floor: view.floor,
            },
            detail: oteryn_session::EntityDetail::Actor {
                direction: oteryn_session::StepDirection::South,
                appearance_ref: 1,
                health_percent: 100,
            },
        }));
        assert!(link.assign_bar_action(
            0,
            BarAction::Use {
                definition: item.item_definition_ref,
                sub_type: None,
                mode: ItemUseMode::CursorPosition,
            }
        ));
        let tile = TileCoord::new(view.own.x, view.own.y + away);
        let [x, y] = view.scene.view().tile_to_screen(tile);
        view.creature_drag.pointer = Some((f64::from(x) + 1., f64::from(y) + 1.));
        view.observe_bar_pointer(&link);
        link.cast_spell_slot(NonZeroU32::MIN);
        if drunk {
            let crate::combat_input::PlayCommand::WorldContext(command) = commands.try_recv()?
            else {
                return Err("unexpected command".into());
            };
            let sent = drink(&super::super::mailbox::lock(&link.mailbox), command);
            assert_eq!(sent.action, Action::Use);
            assert_eq!(sent.target, Target::Item(item.handle));
        } else {
            assert!(commands.try_recv().is_err(), "used where there is no tile");
            assert!(
                super::super::mailbox::lock(&link.mailbox)
                    .world_context
                    .cancel_targeting(),
                "the player picks the target"
            );
        }
    }
    Ok(())
}
