use super::*;
use oteryn_client_runtime::world_interaction::{Action, Target};

#[path = "activity_scope.rs"]
mod activity_scope;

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
    // While pending, the real primary-click route must consume the click too.
    view.primary_click(TileCoord::new(99, 200), &link)?;
    assert!(view.inputs.is_empty());
    assert!(commands.try_recv().is_err());
    super::super::mailbox::lock(&link.mailbox)
        .world_context
        .pending = false;
    view.primary_click(TileCoord::new(99, 200), &link)?;
    assert!(matches!(view.inputs.front(), Some(Input::TargetWalk(_))));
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
fn pending_and_self_targets_preserve_targeting_and_send_nothing() -> Result<(), BatchError> {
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
    assert!(commands.try_recv().is_err());
    assert_eq!(
        super::super::mailbox::lock(&link.mailbox)
            .world_context
            .targeting,
        Some(source)
    );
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
    assert!(!link.inventory_use_with());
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
    assert_eq!(view.inputs.front(), Some(&Input::Attack(creature.entity)));
    Ok(())
}

#[test]
fn cgap_0022_rune_use() -> Result<(), Box<dyn std::error::Error>> {
    rune_uses_position_on_item_tiles_including_own_tile_and_tools_keep_items().map_err(|error| format!("{error:?}"))?;
    crate::registration_tests::assert_handler("0022-rune-use", "supported", &[])
}

#[test]
fn cgap_0091_field_runes() -> Result<(), Box<dyn std::error::Error>> {
    rune_uses_position_on_item_tiles_including_own_tile_and_tools_keep_items().map_err(|error| format!("{error:?}"))?;
    crate::registration_tests::assert_handler("0091-field-runes", "supported", &[])
}

#[test]
#[cfg(bevy_shell)]
#[ignore = "requires a fresh live I12 capture"]
fn pick_refining_replays_real_inventory_payload()
-> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()?
        .block_on(async {
            use oteryn_session::{Admission, CLIENT_SUPPORTED_CAPABILITIES, CharacterId};
            let root = std::path::PathBuf::from(
                std::env::var_os("E2E_ALL_CAPTURE_DIR")
                    .ok_or("missing live I12 capture directory")?,
            );
            use sha2::{Digest, Sha256};
            let server = std::fs::read(root.join("i12-server.bin"))?;
            let commands = std::fs::read(root.join("i12-command.bin"))?;
            let limits = std::fs::read_to_string(root.join("i12-boundaries.txt"))?;
            let identity = std::fs::read_to_string(root.join("i12-identity.txt"))?;
            let actual = [
                server.as_slice(),
                commands.as_slice(),
                limits.as_bytes(),
                identity.as_bytes(),
            ]
            .map(|bytes| {
                Sha256::digest(bytes)
                    .iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect::<String>()
            })
            .join(" ");
            assert_eq!(actual, std::env::var("OTERYN_I12_CAPTURE_DIGESTS")?);

            let fields = identity.split_ascii_whitespace().collect::<Vec<_>>();
            let [
                character,
                session,
                pick,
                stone,
                reward,
                initial_free,
                final_free,
            ] = fields.as_slice()
            else {
                return Err("invalid live I12 identity".into());
            };
            assert_eq!(*session, std::env::var("OTERYN_I12_SESSION")?);
            let character_id = CharacterId::decode(
                &crate::native_entry::test_support::channel_node::uuid(character)
                    .ok_or("invalid character UUID")?,
            )?;
            let expected_session = crate::native_entry::test_support::channel_node::uuid(session)
                .ok_or("invalid session UUID")?;
            let pick = pick.parse::<std::num::NonZeroU64>()?;
            let stone = stone.parse::<std::num::NonZeroU64>()?;
            let reward = reward.parse::<std::num::NonZeroU32>()?;
            let initial_free = initial_free.parse::<u32>()?;
            let final_free = final_free.parse::<u32>()?;
            let boundaries = limits
                .lines()
                .map(|line| {
                    let (server, client) = line
                        .split_once(' ')
                        .ok_or("invalid captured wire boundary")?;
                    Ok::<_, Box<dyn std::error::Error + Send + Sync>>((
                        server.parse()?,
                        client.parse()?,
                    ))
                })
                .collect::<Result<Vec<_>, _>>()?;
            oteryn_session::replay_production_path(
                &server,
                &commands,
                &boundaries,
                Admission {
                    appearance_items: None,
                    schema_revision: 1,
                    character_id,
                    // Session writes a local bootstrap before consuming the live ServerAccepted.
                    // The wire comparison excludes bootstrap so the signed grant never leaves the node runner.
                    admission_material: b"I12 replay",
                    client_build_id: "oteryn-dev-client/world-qualification",
                    supported_capabilities: CLIENT_SUPPORTED_CAPABILITIES,
                    deadline: std::time::Duration::from_secs(5),
                },
                async |session| {
                    assert_eq!(
                        session.join_snapshot().game_session_id.as_bytes(),
                        &expected_session
                    );
                    let (link, mut commands, outbox) = play_channel();
                    crate::play::session_initialize::initialize(session, &outbox)?;
                    let before = session
                        .inventory()
                        .ok_or("missing replay inventory")?
                        .clone();
                    let original = *before
                        .entries
                        .iter()
                        .find(|entry| entry.handle == pick)
                        .ok_or("captured pick is absent from admitted inventory")?;
                    let reward_before = before
                        .entries
                        .iter()
                        .filter(|entry| entry.item_definition_ref == reward)
                        .map(|entry| u64::from(entry.count.get()))
                        .sum::<u64>();
                    let events = session
                        .wait_for_events(std::time::Duration::from_secs(5))
                        .await?;
                    outbox.push(events);
                    assert_eq!(
                        link.inventory_panel()
                            .capacity
                            .map(|capacity| capacity.free),
                        Some(initial_free)
                    );
                    assert!(link.inventory_input(&[
                        oteryn_input_actions::NormalizedInputEvent::Key {
                            code: oteryn_input_actions::KeyCode::new(12)?,
                            state: oteryn_input_actions::ButtonState::Pressed,
                            modifiers: oteryn_input_actions::Modifiers::one(
                                oteryn_input_actions::Modifier::Control
                            ),
                            repeat: false,
                        }
                    ]));
                    let mut backpack =
                        crate::bevy_shell::click_refining_backpack(&link, original, stone)
                            .map_err(|error| error.to_string())?;
                    let crate::combat_input::PlayCommand::WorldContext(command) =
                        commands.try_recv()?
                    else {
                        return Err("inventory action did not send native Use With".into());
                    };
                    assert!(commands.try_recv().is_err());
                    outbox.world_context_run(session, &command).await?;
                    assert_eq!(
                        link.world_context_feedback().as_deref(),
                        Some("Use with: completed")
                    );
                    let mut inventory_seen = false;
                    while !inventory_seen
                        || link
                            .inventory_panel()
                            .capacity
                            .map(|capacity| capacity.free)
                            != Some(final_free)
                    {
                        let events = session
                            .wait_for_events(std::time::Duration::from_secs(5))
                            .await?;
                        inventory_seen |= events.iter().any(|event| {
                            matches!(event, oteryn_session::SessionEvent::Inventory(_))
                        });
                        outbox.push(events);
                    }
                    let panel = link.inventory_panel();
                    assert!(panel.open);
                    let rows = panel.rows();
                    assert!(rows.contains(&original));
                    assert!(!rows.iter().any(|entry| entry.handle == stone));
                    assert_eq!(
                        rows.iter()
                            .filter(|entry| entry.item_definition_ref == reward)
                            .map(|entry| u64::from(entry.count.get()))
                            .sum::<u64>(),
                        reward_before + 1
                    );
                    let reward_row = rows
                        .iter()
                        .find(|entry| {
                            entry.item_definition_ref == reward && !before.entries.contains(entry)
                        })
                        .ok_or("reward missing from native inventory panel")?;
                    assert!(link.inventory_select(reward_row.handle));
                    assert_eq!(
                        link.inventory_panel().text(),
                        format!(
                            "Selected: {} ×{} (handle {}, subtype {})",
                            reward, reward_row.count, reward_row.handle, reward_row.sub_type
                        )
                    );
                    crate::bevy_shell::assert_refining_backpack(
                        &mut backpack,
                        original,
                        stone,
                        *reward_row,
                        final_free,
                    )
                    .map_err(|error| error.to_string())?;
                    let logout = session.logout().await?;
                    session.drain_through_logout(logout).await?;
                    Ok(())
                },
            )
            .await?;
            Ok(())
        })
}
