use super::*;
use crate::{
    combat_input::PlayCommand,
    play::{PlayView, play_channel},
};
use oteryn_session::{
    ActorPosition, EntityDetail, EntityDisplayName, EntityKind, EntityRef, StepDirection,
    WorldSpatialEntity,
    browse_field::{BrowseFieldIntent, decode_browse_field_intent},
    item_view::WorldTilePosition,
};
type Result = std::result::Result<(), Box<dyn std::error::Error>>;
type Fixture = (
    App,
    tokio::sync::mpsc::UnboundedReceiver<PlayCommand>,
    crate::play::Outbox,
);
fn player() -> WorldSpatialEntity {
    WorldSpatialEntity {
        motion: None,
        display_name: EntityDisplayName::new("Visible player").ok(),
        entity: EntityRef {
            identity: [4; 16],
            generation: 8,
        },
        kind: EntityKind::Player,
        position: ActorPosition {
            x: 101,
            y: 100,
            floor: 7,
        },
        detail: EntityDetail::Actor {
            direction: StepDirection::South,
            appearance_ref: 1,
            health_percent: 100,
        },
    }
}
fn app() -> std::result::Result<Fixture, Box<dyn std::error::Error>> {
    let mut host = HostOwner::new(None)?;
    let (link, commands, events) = play_channel();
    link.use_shared_frontend();
    events.bevy_party_selected(true, true, "Leader");
    host.play = Some(super::super::owner::ActivePlay {
        view: PlayView::new(TileCoord::new(100, 100), 7, &[])?.with_entities(vec![player()])?,
        link,
    });
    host.phase = Phase::Playing;
    let mut app = App::new();
    app.insert_non_send(host)
        .insert_resource(Skin {
            buttons: source::ButtonImages {
                up: Handle::default(),
                down: Handle::default(),
            },
            frame: Handle::default(),
            font: Handle::default(),
            checked: Handle::default(),
            unchecked: Handle::default(),
        })
        .init_resource::<InputFocus>()
        .add_systems(Update, project);
    app.world_mut().spawn((
        Overlay,
        super::super::game_ui::GameModal,
        GlobalZIndex(160),
        Node {
            display: Display::None,
            ..default()
        },
    ));
    Ok((app, commands, events))
}
fn choose(app: &mut App, caption: &str) -> Result {
    let entity = app
        .world_mut()
        .query::<(Entity, &Reply, &Children)>()
        .iter(app.world())
        .find(|(_, _, children)| {
            children.iter().any(|child| {
                app.world()
                    .get::<Text>(child)
                    .is_some_and(|text| text.0 == caption)
            })
        })
        .map(|(entity, _, _)| entity)
        .ok_or_else(|| format!("missing choice: {caption}"))?;
    app.world_mut().trigger(Activate { entity });
    Ok(())
}
#[test]
fn world_tile_marker_opens_local_editor_at_clicked_tile_and_rejects_rebinding() -> Result {
    let (mut app, mut commands, events) = app()?;
    let tile = TileCoord::new(102, 99);
    for rebind in [false, true] {
        app.world_mut()
            .non_send_mut::<HostOwner>()
            .request_world_context(tile);
        app.update();
        if rebind {
            app.world_mut()
                .non_send_mut::<HostOwner>()
                .play
                .as_mut()
                .ok_or("play")?
                .view
                .bind_minimap_world("beef");
        }
        choose(&mut app, "Add marker on this tile")?;
        let owner = app.world().non_send::<HostOwner>();
        assert!(!owner.dialogs.active());
        let view = &owner.play.as_ref().ok_or("play")?.view;
        assert_eq!(
            view.take_minimap_marker_edit(),
            (!rebind).then_some((102, 99, 7))
        );
        assert!(commands.try_recv().is_err());
        app.update();
    }
    let player = player();
    events.battle_publish(None, Some(player.position.floor), &[player]);
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .request_creature_context(player.entity);
    app.update();
    assert!(app.world().non_send::<HostOwner>().dialogs.active());
    assert!(choose(&mut app, "Add marker on this tile").is_err());
    Ok(())
}

fn click_viewport(
    app: &mut App,
    tile: TileCoord,
    button: oteryn_input_actions::MouseButton,
    modifiers: oteryn_input_actions::Modifiers,
) -> Result {
    use oteryn_input_actions::{
        ButtonState, NormalizedInputEvent, PointerCoordinate, PointerDelta, PointerMotion,
        PointerPosition,
    };
    let mut owner = app.world_mut().non_send_mut::<HostOwner>();
    let view = owner.play.as_ref().ok_or("play")?.view.scene().view();
    let [x, y] = view
        .tile_to_screen(tile)
        .map(|p| p + view.tile_px() as f32 / 2.);
    owner.route_input(
        &[
            NormalizedInputEvent::PointerMoved {
                position: PointerPosition::new(
                    PointerCoordinate::new(x as i32)?,
                    PointerCoordinate::new(y as i32)?,
                ),
                motion: PointerMotion::new(PointerDelta::new(0)?, PointerDelta::new(0)?),
            },
            NormalizedInputEvent::MouseButton {
                button,
                state: ButtonState::Pressed,
                modifiers,
            },
        ],
        false,
    );
    owner.route_input(
        &[NormalizedInputEvent::MouseButton {
            button,
            state: ButtonState::Released,
            modifiers,
        }],
        false,
    );
    Ok(())
}

#[test]
fn viewport_marker_uses_visible_floor_projection() -> Result {
    use oteryn_input_actions::{Modifiers, MouseButton};
    use oteryn_session::world_map::{MapTile, MapViewHeader, WorldMapViewSnapshot};

    let (mut app, _, events) = app()?;
    events.bevy_browse_field_supported();
    let own = ActorPosition {
        x: 100,
        y: 200,
        floor: 6,
    };
    let projected = TileCoord::new(101, 201);
    let lower = ActorPosition { floor: 7, ..own };
    let hidden = ActorPosition {
        x: 102,
        y: 202,
        floor: 5,
    };
    let foreground = ActorPosition {
        x: projected.x,
        y: projected.y,
        floor: own.floor,
    };
    let map_tile = |position| MapTile {
        position,
        items: vec![],
        more: false,
        ground_speed: 0,
    };
    for (tiles, expected) in [
        (vec![map_tile(lower), map_tile(hidden)], lower),
        (vec![map_tile(lower), map_tile(foreground)], foreground),
    ] {
        app.world_mut()
            .non_send_mut::<HostOwner>()
            .play
            .as_mut()
            .ok_or("play")?
            .view
            .set_live_map(&WorldMapViewSnapshot {
                header: MapViewHeader {
                    content_generation: [1; 32],
                    bundle_digest: [2; 32],
                    reset_epoch: 1,
                    origin: own,
                    first_visible_floor: own.floor,
                },
                tiles,
            })?;
        click_viewport(&mut app, projected, MouseButton::SECONDARY, Modifiers::NONE)?;
        app.update();
        // The server opens a field of the own floor only.
        let browse = app
            .world_mut()
            .query::<&Reply>()
            .iter(app.world())
            .any(|reply| matches!(reply.choice, Choice::Browse));
        assert_eq!(browse, expected.floor == own.floor);
        choose(&mut app, "Add marker on this tile")?;
        let owner = app.world().non_send::<HostOwner>();
        assert_eq!(
            owner
                .play
                .as_ref()
                .ok_or("play")?
                .view
                .take_minimap_marker_edit(),
            Some((expected.x, expected.y, expected.floor))
        );
        app.update();
    }
    Ok(())
}

#[test]
fn viewport_marker_stays_reachable_with_classic_attack() -> Result {
    use crate::combat_input::CombatCommand;
    use oteryn_input_actions::{Modifier, Modifiers, MouseButton};
    let (mut app, mut commands, events) = app()?;
    let creature = WorldSpatialEntity {
        kind: EntityKind::Creature,
        ..player()
    };
    let tile = TileCoord::new(creature.position.x, creature.position.y);
    events.battle_publish(None, Some(creature.position.floor), &[creature]);
    {
        let mut owner = app.world_mut().non_send_mut::<HostOwner>();
        owner.settings.preferences.controls.scheme = crate::play::MouseScheme::Classic;
        owner.play.as_mut().ok_or("play")?.view =
            PlayView::new(TileCoord::new(100, 100), 7, &[])?.with_entities(vec![creature])?;
    }
    click_viewport(&mut app, tile, MouseButton::SECONDARY, Modifiers::NONE)?;
    assert!(
        matches!(commands.try_recv()?, PlayCommand::Combat(CombatCommand::Attack(target)) if target == creature.entity)
    );
    for button in [MouseButton::PRIMARY, MouseButton::SECONDARY] {
        click_viewport(&mut app, tile, button, Modifiers::one(Modifier::Control))?;
        app.update();
        choose(&mut app, "Add marker on this tile")?;
        assert!(commands.try_recv().is_err());
        app.update();
    }
    Ok(())
}

#[test]
fn viewport_marker_stays_reachable_with_right_click_corpse_loot() -> Result {
    marker_with_secondary_loot(false)
}

#[test]
fn viewport_marker_stays_reachable_with_secondary_click_loots_nearby() -> Result {
    marker_with_secondary_loot(true)
}

fn marker_with_secondary_loot(nearby: bool) -> Result {
    use oteryn_input_actions::{Modifier, Modifiers, MouseButton};
    let (mut app, mut commands, events) = app()?;
    let corpse = WorldSpatialEntity {
        kind: EntityKind::Corpse,
        detail: EntityDetail::Object {
            item_definition_ref: 42,
            quantity: 1,
            item_handle: None,
        },
        ..player()
    };
    let tile = TileCoord::new(corpse.position.x, corpse.position.y);
    events.bevy_quick_loot_selected(true);
    {
        let mut owner = app.world_mut().non_send_mut::<HostOwner>();
        let preferences = &mut owner.settings.preferences;
        preferences.gameplay.loot_click = u8::from(!nearby);
        if !nearby {
            preferences.controls.scheme = crate::play::MouseScheme::Classic;
        }
        preferences.gameplay.secondary_click_loots_nearby = nearby;
        let preferences = preferences.clone();
        let play = owner.play.as_mut().ok_or("play")?;
        play.view = PlayView::new(TileCoord::new(100, 100), 7, &[])?.with_entities(vec![corpse])?;
        play.view.set_preferences(preferences)?;
    }
    click_viewport(&mut app, tile, MouseButton::SECONDARY, Modifiers::NONE)?;
    let PlayCommand::ServerMechanic(command) = commands.try_recv()? else {
        return Err("expected quick loot".into());
    };
    assert_eq!(command.capability, 98);
    assert_eq!(
        oteryn_client_ui::quick_loot::decode_quick_loot_request(&command.payload)
            .map_err(|error| format!("{error:?}"))?
            .corpse,
        (!nearby).then_some(corpse.entity.identity)
    );

    click_viewport(
        &mut app,
        tile,
        MouseButton::SECONDARY,
        Modifiers::one(Modifier::Control),
    )?;
    app.update();
    choose(&mut app, "Add marker on this tile")?;
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[test]
fn viewport_marker_is_absent_on_a_quest_marked_tile() -> Result {
    use oteryn_input_actions::{Modifiers, MouseButton};
    use oteryn_session::quest_log::QuestMapMark;

    let content: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../content/quests/npc-callbacks/m16-targuna-marker.json"
    ))?;
    let mark = &content["callbacks"][0]["map_mark"];
    let position = &mark["position"];
    let x = u16::try_from(position["x"].as_u64().ok_or("marker x")?)?;
    let y = u16::try_from(position["y"].as_u64().ok_or("marker y")?)?;
    let floor = i8::try_from(
        position["floor"]
            .as_i64()
            .ok_or("marker floor")?
            .unsigned_abs(),
    )?;
    let tile = TileCoord::new(x.into(), y.into());
    let (mut app, _, events) = app()?;
    events.bevy_browse_field_supported();
    let mut state = oteryn_client_runtime::quest_log::QuestState::default();
    state.log.map_marks = vec![QuestMapMark {
        x,
        y,
        floor,
        text: mark["text"].as_str().ok_or("marker text")?.into(),
    }];
    events.bevy_journal_quest_state(state);
    {
        let mut owner = app.world_mut().non_send_mut::<HostOwner>();
        let play = owner.play.as_mut().ok_or("play")?;
        play.view = PlayView::new(tile, floor.into(), &[])?;
        play.view
            .tick(&play.link)
            .map_err(|error| format!("{error:?}"))?;
        assert!(
            play.view
                .edit_minimap_marker((tile.x, tile.y, floor.into()), "Local".into(), 0)
                .is_err()
        );
    }
    click_viewport(&mut app, tile, MouseButton::SECONDARY, Modifiers::NONE)?;
    app.update();
    assert!(app.world().non_send::<HostOwner>().dialogs.active());
    assert!(choose(&mut app, "Add marker on this tile").is_err());
    choose(&mut app, "Browse Field")?;
    Ok(())
}

#[test]
fn inspect_player_context_requests_equipment_and_opens_window() -> Result {
    let (mut app, mut commands, _) = app()?;
    app.world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .bevy_item_details_selected(true);
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .request_world_context(TileCoord::new(101, 100));
    app.update();
    choose(&mut app, "Inspect")?;
    let PlayCommand::ServerMechanic(command) = commands.try_recv()? else {
        return Err("inspection command".into());
    };
    assert_eq!(command.capability, 132);
    assert_eq!(
        command.payload,
        oteryn_client_ui::inspection::encode_request(
            oteryn_client_ui::inspection::Request::Player(player().entity)
        )
        .map_err(|error| format!("request: {error:?}"))?
    );
    assert!(
        app.world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .inspection_panel()
            .open
    );
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[test]
fn inspect_player_context_rejects_changed_generation() -> Result {
    let (mut app, mut commands, _) = app()?;
    app.world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .bevy_item_details_selected(true);
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .request_world_context(TileCoord::new(101, 100));
    app.update();
    let mut changed = player();
    changed.entity.generation += 1;
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .play
        .as_mut()
        .ok_or("play")?
        .view = PlayView::new(TileCoord::new(100, 100), 7, &[])?.with_entities(vec![changed])?;
    choose(&mut app, "Inspect")?;
    assert!(commands.try_recv().is_err());
    assert!(
        !app.world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .inspection_panel()
            .open
    );
    Ok(())
}

#[test]
fn party_context_without_look_opens_query_from_actual_choice() -> Result {
    let (mut app, mut commands, events) = app()?;
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .request_world_context(TileCoord::new(101, 100));
    app.update();
    choose(&mut app, "Party")?;
    let Some(command) = events.fixture_party_command(commands.try_recv()?) else {
        return Err("query".into());
    };
    assert_eq!(
        command.kind,
        oteryn_client_runtime::party::party::COMMAND_TYPE_PARTY_QUERY
    );
    assert!(!app.world().non_send::<HostOwner>().dialogs.active());
    assert!(
        app.world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .party_is_open()
    );
    assert!(commands.try_recv().is_err());
    Ok(())
}
fn load_empty_party(
    app: &mut App,
    commands: &mut tokio::sync::mpsc::UnboundedReceiver<PlayCommand>,
    events: &crate::play::Outbox,
) -> Result {
    use oteryn_client_runtime::party::{PartyResponse, party};
    app.world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .open_party();
    let _ = commands.try_recv()?;
    let view = party::PartyResult {
        disposition: party::PartyDisposition::Ok,
        shared_xp_enabled: false,
        members: vec![],
        invitations: vec![],
    };
    let bytes = party::encode_party_result(&view).map_err(|_| "party view")?;
    events.bevy_party_response(&PartyResponse {
        status: oteryn_session::CommandStatus::Accepted,
        operation: bytes.clone(),
        view: Some(bytes),
    });
    Ok(())
}
#[test]
fn combined_party_choice_closes_own_modal_before_exact_invite_and_rejects_stale_recipient() -> Result
{
    use oteryn_client_runtime::party::party;
    let (mut app, mut commands, events) = app()?;
    load_empty_party(&mut app, &mut commands, &events)?;
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .request_world_context(TileCoord::new(101, 100));
    app.update();
    let mut changed = player();
    changed.entity.generation += 1;
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .play
        .as_mut()
        .ok_or("play")?
        .view = PlayView::new(TileCoord::new(100, 100), 7, &[])?.with_entities(vec![changed])?;
    choose(&mut app, "Invite to Party")?;
    assert!(commands.try_recv().is_err());
    assert!(!app.world().non_send::<HostOwner>().dialogs.active());
    app.update();
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .request_world_context(TileCoord::new(101, 100));
    app.update();
    choose(&mut app, "Invite to Party")?;
    let Some(command) = events.fixture_party_command(commands.try_recv()?) else {
        return Err("invite".into());
    };
    assert_eq!(
        party::decode_party_intent(&command.payload).map_err(|_| "intent")?,
        party::PartyIntent::Invite(changed.entity)
    );
    assert!(!app.world().non_send::<HostOwner>().dialogs.active());
    assert!(commands.try_recv().is_err());
    Ok(())
}
#[test]
fn combined_menu_preserves_base_look_and_real_name_and_old_choices_cannot_replace_new_dialog()
-> Result {
    let (mut app, mut commands, _) = app()?;
    let tile = TileCoord::new(101, 100);
    {
        let mut owner = app.world_mut().non_send_mut::<HostOwner>();
        let clicked = owner
            .play
            .as_ref()
            .and_then(|play| play.view.party_context_target(tile));
        let target = party_target::context(&owner, clicked).ok_or("party context")?;
        let mut menu = Menu::new(
            oteryn_client_runtime::world_interaction::Target::Creature(player().entity),
            true,
            false,
        );
        menu.tile = Some(tile);
        let generation = owner.generation();
        owner.dialogs.open(
            generation,
            Content::Context {
                menu: Some(Box::new(menu)),
                party: Some(Box::new(target)),
                inspection: None,
                report: None,
                trade: None,
                browse: None,
                marker: None,
                npc: None,
                player: Some("Visible player".into()),
                attack: None,
                follow: None,
            },
        );
    }
    app.update();
    // Tibia Global names no header row: the real name rides on the player entries.
    assert!(
        app.world_mut()
            .query::<&Text>()
            .iter(app.world())
            .any(|text| text.0 == "Message to Visible player")
    );
    assert!(
        app.world_mut()
            .query::<&Text>()
            .iter(app.world())
            .any(|text| text.0 == "Invite to Party")
    );
    assert!(
        app.world_mut()
            .query::<&Text>()
            .iter(app.world())
            .any(|text| text.0 == "Look")
    );
    let invite = app
        .world_mut()
        .query::<(Entity, &Reply)>()
        .iter(app.world())
        .find(|(_, reply)| matches!(reply.choice, Choice::Invite))
        .map(|(entity, _)| entity)
        .ok_or("invite")?;
    assert!(
        app.world()
            .get::<bevy::ui::InteractionDisabled>(invite)
            .is_some(),
        "unknown party state must not enable Invite"
    );
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .request_logout_confirmation();
    choose(&mut app, "Party")?;
    assert!(
        app.world().non_send::<HostOwner>().dialogs.active(),
        "stale context reply must preserve logout confirmation"
    );
    assert!(commands.try_recv().is_err());
    app.update();
    choose(&mut app, "Cancel")?;
    assert!(!app.world().non_send::<HostOwner>().dialogs.active());
    Ok(())
}

#[test]
fn rule_violation_context_report_opens_for_captured_player() -> Result {
    let (mut app, mut commands, events) = app()?;
    events.bevy_report_selected(true);
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .request_world_context(TileCoord::new(101, 100));
    app.update();
    choose(&mut app, "Report")?;
    let owner = app.world().non_send::<HostOwner>();
    let panel = owner
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .player_report_panel();
    assert!(panel.open);
    assert_eq!(panel.fields[2], "Visible player");
    assert!(panel.fields[0].is_empty());
    assert!(panel.fields[1].is_empty());
    assert!(commands.try_recv().is_err());
    assert!(!owner.dialogs.active());
    Ok(())
}

#[test]
fn rule_violation_shortcut_respects_text_focus() -> Result {
    use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};
    let (mut app, _, events) = app()?;
    events.bevy_report_selected(true);
    let key = NormalizedInputEvent::Key {
        code: KeyCode::new(21)?,
        state: ButtonState::Pressed,
        modifiers: Modifiers::one(Modifier::Control).with(Modifier::Alt),
        repeat: false,
    };
    let mut owner = app.world_mut().non_send_mut::<HostOwner>();
    owner.route_input(std::slice::from_ref(&key), true);
    assert!(
        !owner
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .player_report_panel()
            .open
    );
    owner.route_input(&[key], false);
    assert!(
        owner
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .player_report_panel()
            .open
    );
    Ok(())
}

#[test]
fn player_context_starts_fresh_trade_picker() -> Result {
    let (mut app, mut commands, events) = app()?;
    events.bevy_trade_initialize(None);
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .request_world_context(TileCoord::new(101, 100));
    app.update();
    choose(&mut app, "Trade with Visible player")?;
    let owner = app.world().non_send::<HostOwner>();
    let panel = owner.play.as_ref().ok_or("play")?.link.player_trade_panel();
    assert!(panel.open);
    assert_eq!(panel.partner, Some(player().entity));
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[test]
fn world_browse_field_choice_asks_for_the_native_tile_at_once() -> Result {
    let (mut app, mut commands, events) = app()?;
    events.bevy_browse_field_supported();
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .play
        .as_mut()
        .ok_or("play")?
        .view = PlayView::new(TileCoord::new(100, 100), 0, &[])?;
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .request_world_context(TileCoord::new(101, 100));
    app.update();
    choose(&mut app, "Browse Field")?;
    let PlayCommand::ServerMechanic(command) = commands.try_recv()? else {
        return Err("browse field command".into());
    };
    assert_eq!((command.capability, command.command_type), (230, 440));
    assert_eq!(
        decode_browse_field_intent(&command.payload).map_err(|error| format!("{error:?}"))?,
        BrowseFieldIntent::Open {
            position: WorldTilePosition {
                x: 101,
                y: 100,
                floor: 0,
            },
        }
    );
    assert!(
        app.world_mut()
            .non_send_mut::<HostOwner>()
            .take_container_tool_request()
            .is_none(),
        "no window comes between the menu and the request"
    );
    Ok(())
}

#[test]
fn browse_field_works_beside_the_options_and_waits_for_the_last_answer() -> Result {
    let (mut app, mut commands, events) = app()?;
    events.bevy_browse_field_supported();
    let tile = TileCoord::new(101, 100);
    {
        let mut owner = app.world_mut().non_send_mut::<HostOwner>();
        owner.play.as_mut().ok_or("play")?.view = PlayView::new(TileCoord::new(100, 100), 0, &[])?;
        owner.open_graphics();
        assert!(owner.preferences_draft().is_some());
        owner.request_world_context(tile);
    }
    app.update();
    choose(&mut app, "Browse Field")?;
    assert!(matches!(
        commands.try_recv()?,
        PlayCommand::ServerMechanic(_)
    ));
    // The answer is still on its way: a second request would be refused without a word.
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .request_world_context(tile);
    app.update();
    assert!(choose(&mut app, "Browse Field").is_err());
    Ok(())
}

#[test]
fn npc_context_talk_and_trade_greet_the_npc_on_that_tile() -> Result {
    let mut npc = WorldSpatialEntity {
        kind: EntityKind::Npc,
        display_name: None,
        entity: EntityRef {
            identity: [9; 16],
            generation: 2,
        },
        ..player()
    };
    for (name, caption, said) in [
        ("Visible NPC", "Talk", "hi"),
        ("King Tibianus", "Talk", "Hail King!"),
        ("Visible NPC", "Trade", "trade"),
    ] {
        npc.display_name =
            Some(EntityDisplayName::new(name).map_err(|error| format!("{error:?}"))?);
        let (mut app, mut commands, events) = app()?;
        app.world_mut()
            .non_send_mut::<HostOwner>()
            .play
            .as_mut()
            .ok_or("play")?
            .view = PlayView::new(TileCoord::new(100, 100), 7, &[])?.with_entities(vec![npc])?;
        app.world_mut()
            .non_send_mut::<HostOwner>()
            .request_world_context(TileCoord::new(101, 100));
        app.update();
        assert!(
            choose(&mut app, caption).is_err(),
            "no NPC entries before the session admits NPC dialogue"
        );
        app.world_mut().non_send_mut::<HostOwner>().dialogs.clear();
        app.update();
        events.bevy_npc_dialogue_supported();
        app.world_mut()
            .non_send_mut::<HostOwner>()
            .request_world_context(TileCoord::new(101, 100));
        app.update();
        choose(&mut app, caption)?;
        let PlayCommand::NpcTalk(intent) = commands.try_recv()? else {
            return Err("NPC greeting".into());
        };
        assert_eq!(intent.npc_actor, npc.entity);
        assert_eq!(intent.text, said);
        assert!(!app.world().non_send::<HostOwner>().dialogs.active());
        assert!(commands.try_recv().is_err());
    }
    Ok(())
}
