use super::*;
use crate::{
    bevy_shell::owner::Phase,
    combat_input::PlayCommand,
    play::{PlayView, play_channel},
};
use oteryn_client_runtime::party::{PartyResponse, party};
use oteryn_renderer::TileCoord;
use oteryn_session::CommandStatus;
type Result = std::result::Result<(), Box<dyn std::error::Error>>;
type Fixture = (
    HostOwner,
    tokio::sync::mpsc::UnboundedReceiver<PlayCommand>,
    crate::play::Outbox,
);
fn host() -> std::result::Result<Fixture, Box<dyn std::error::Error>> {
    let mut host = HostOwner::new(None)?;
    let (link, commands, outbox) = play_channel();
    link.use_shared_frontend();
    let mut view = PlayView::new(TileCoord::new(100, 100), 7, &[])?;
    view.use_shared_frontend();
    host.play = Some(crate::bevy_shell::owner::ActivePlay { view, link });
    host.phase = crate::bevy_shell::owner::Phase::Playing;
    outbox.bevy_party_selected(true, true, "Leader");
    Ok((host, commands, outbox))
}
fn state() -> party::PartyResult {
    let entry = |handle, name: &str, leader| party::PartyEntry {
        channel: None,
        handle,
        name: name.into(),
        leader,
        expires_at: 0,
        list: vec![],
        party_spell_remaining_ms: None,
    };
    party::PartyResult {
        disposition: party::PartyDisposition::Ok,
        shared_xp_enabled: false,
        members: vec![entry(1, "Leader", true), entry(2, "Member", false)],
        invitations: vec![party::PartyEntry {
            expires_at: 4_000_000_000,
            ..entry(3, "Inviter", false)
        }],
    }
}
fn publish(
    outbox: &crate::play::Outbox,
    state: &party::PartyResult,
    disposition: party::PartyDisposition,
) -> Result {
    outbox.bevy_party_response(&PartyResponse {
        status: CommandStatus::Accepted,
        operation: party::encode_party_result(&party::PartyResult::refused(disposition))
            .map_err(|_| "operation")?,
        view: Some(party::encode_party_result(state).map_err(|_| "view")?),
    });
    Ok(())
}
#[test]
fn canonical_party_shortcut_reaches_query_and_preserves_modal_input_fence() -> Result {
    use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};
    let (mut owner, mut commands, outbox) = host()?;
    let key = NormalizedInputEvent::Key {
        code: KeyCode::new(10)?,
        state: ButtonState::Pressed,
        modifiers: Modifiers::one(Modifier::Control).with(Modifier::Shift),
        repeat: false,
    };
    owner.route_input(std::slice::from_ref(&key), true);
    assert!(commands.try_recv().is_err());
    let dialog = {
        let play = owner.play.as_ref().ok_or("play")?;
        play.link.bevy_server_modal_fixture()
    };
    owner.route_input(std::slice::from_ref(&key), false);
    assert!(commands.try_recv().is_err());
    drop(dialog);
    // The options are an ordinary window: the shortcut works beside them.
    owner.open_graphics();
    owner.route_input(&[key], false);
    let Some(command) = outbox.fixture_party_command(commands.try_recv()?) else {
        return Err("party query missing".into());
    };
    assert_eq!(command.kind, party::COMMAND_TYPE_PARTY_QUERY);
    assert!(command.payload.is_empty());
    assert!(commands.try_recv().is_err());
    Ok(())
}
#[test]
fn real_server_members_are_presented_in_nonmodal_party_dock() -> Result {
    let (owner, mut commands, outbox) = host()?;
    owner.play.as_ref().ok_or("play")?.link.open_party();
    assert!(outbox.fixture_party_command(commands.try_recv()?).is_some());
    publish(&outbox, &state(), party::PartyDisposition::Ok)?;
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        bevy::asset::AssetPlugin::default(),
        oteryn_client_ui_bevy::GlobalUiPlugin,
    ))
    .init_asset::<Image>()
    .init_asset::<Font>()
    .init_resource::<bevy::input_focus::InputFocus>()
    .insert_non_send(owner)
    .add_systems(Startup, crate::bevy_shell::ui::setup);
    super::super::modal::install(&mut app);
    install(&mut app);
    app.world_mut().spawn((PartyDock, Node::default()));
    app.update();
    assert_eq!(
        app.world_mut()
            .query::<&Name>()
            .iter(app.world())
            .filter(|name| name.as_str() == "party.member")
            .count(),
        2,
        "canonical members need actual source-shaped rows"
    );
    assert!(commands.try_recv().is_err());
    Ok(())
}
fn app() -> std::result::Result<
    (
        App,
        tokio::sync::mpsc::UnboundedReceiver<PlayCommand>,
        crate::play::Outbox,
    ),
    Box<dyn std::error::Error>,
> {
    let (owner, mut commands, outbox) = host()?;
    owner.play.as_ref().ok_or("play")?.link.open_party();
    let _ = commands.try_recv()?;
    publish(&outbox, &state(), party::PartyDisposition::Ok)?;
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        bevy::asset::AssetPlugin::default(),
        oteryn_client_ui_bevy::GlobalUiPlugin,
        bevy::ui_widgets::ButtonPlugin,
    ))
    .init_asset::<Image>()
    .init_asset::<Font>()
    .init_resource::<bevy::input_focus::InputFocus>()
    .insert_non_send(owner)
    .add_systems(Startup, crate::bevy_shell::ui::setup);
    super::super::modal::install(&mut app);
    install(&mut app);
    app.world_mut().spawn((PartyDock, Node::default()));
    // Command tests advance the clock only when exercising live refresh.
    app.insert_resource(bevy::time::TimeUpdateStrategy::ManualDuration(
        std::time::Duration::ZERO,
    ));
    app.update();
    Ok((app, commands, outbox))
}
#[test]
fn party_dock_rename_updates_title_and_survives_membership_refresh_without_command() -> Result {
    let (mut app, mut commands, outbox) = app()?;
    let named = |app: &mut App, key| {
        app.world_mut()
            .query::<(Entity, &Name)>()
            .iter(app.world())
            .find_map(|(entity, name)| (name.as_str() == key).then_some(entity))
            .ok_or("party rename control missing")
    };
    let field = named(&mut app, "party.list-title")?;
    app.world_mut()
        .get_mut::<bevy::text::EditableText>(field)
        .ok_or("party title editor missing")?
        .editor_mut()
        .set_text("  Boss hunt  ");
    let mut fresh = state();
    fresh.members[1].name = "New member name".into();
    publish(&outbox, &fresh, party::PartyDisposition::Ok)?;
    app.update();
    let rename = named(&mut app, "party.rename")?;
    app.world_mut().trigger(Activate { entity: rename });
    app.update();

    assert!(
        app.world_mut()
            .query::<&Text>()
            .iter(app.world())
            .any(|text| text.0 == "Boss hunt")
    );
    assert_eq!(named(&mut app, "party.list-title")?, field);
    assert!(commands.try_recv().is_err());
    Ok(())
}

fn click(app: &mut App, kind: impl Fn(Kind) -> bool) -> Result {
    let entity = app
        .world_mut()
        .query::<(Entity, &Control)>()
        .iter(app.world())
        .find(|(_, control)| kind(control.kind))
        .map(|(entity, _)| entity)
        .ok_or("control")?;
    app.world_mut()
        .trigger(bevy::ui_widgets::Activate { entity });
    Ok(())
}
fn command(
    outbox: &crate::play::Outbox,
    commands: &mut tokio::sync::mpsc::UnboundedReceiver<PlayCommand>,
) -> std::result::Result<oteryn_client_runtime::party::PartyCommand, Box<dyn std::error::Error>> {
    let Some(command) = outbox.fixture_party_command(commands.try_recv()?) else {
        return Err("party command".into());
    };
    Ok(command)
}

#[test]
fn rune_crosshair_uses_the_clicked_party_member_entity() -> Result {
    rune_crosshair_uses_party_member_entity(false, false)
}

#[test]
fn rune_crosshair_uses_the_focused_party_member_on_enter() -> Result {
    rune_crosshair_uses_party_member_entity(true, false)
}

#[test]
fn rune_crosshair_uses_the_party_member_while_a_refresh_is_in_flight() -> Result {
    rune_crosshair_uses_party_member_entity(false, true)
}

fn rune_crosshair_uses_party_member_entity(keyboard: bool, refreshing: bool) -> Result {
    use bevy::a11y::AccessibilityNode;
    use bevy::picking::{
        backend::HitData,
        events::{Pointer, PointerClick, PointerPress, PointerRelease},
        pointer::{Location, PointerButton, PointerId},
    };
    use oteryn_client_runtime::world_interaction::{Action, Command, Target};
    use oteryn_client_ui::world_interaction::menu::Menu;
    use oteryn_session::{
        ActorPosition, CharacterInventory, EntityDetail, EntityDisplayName, EntityKind, ItemEntry,
        StepDirection, WorldSpatialEntity,
    };

    let (mut app, mut commands, outbox) = app()?;
    let mut party = state();
    let mut players = Vec::new();
    let position = ActorPosition {
        x: 101,
        y: 100,
        floor: 7,
    };
    for member in &mut party.members {
        let entity = EntityRef {
            identity: [u8::try_from(member.handle)?; 16],
            generation: member.handle,
        };
        players.push(WorldSpatialEntity {
            entity,
            kind: EntityKind::Player,
            position,
            detail: EntityDetail::Actor {
                direction: StepDirection::South,
                appearance_ref: 1,
                health_percent: 100,
            },
            display_name: Some(EntityDisplayName::new(&member.name).map_err(|_| "name")?),
            motion: None,
        });
        member.list.push(party::PartyListEntity {
            entity,
            name: member.name.clone(),
            vocation: 1,
            summon: false,
            distance: 1,
            health_percent: Some(100),
            mana_percent: Some(100),
            skull: Some(0),
            portrait: None,
            portrait_colours: [[0; 3]; 4],
        });
    }
    let target = players[1].entity;
    let rune = ItemEntry {
        // Ultimate Healing Rune, as identified by the client spell archive.
        appearance_id: 3160,
        handle: 12.try_into()?,
        item_definition_ref: 3160.try_into()?,
        count: 1.try_into()?,
        sub_type: 0,
    };
    crate::play::PlayLink::bevy_items_fixture(
        &outbox,
        Some(CharacterInventory {
            entries: vec![rune],
            ..Default::default()
        }),
        None,
        false,
        false,
    );
    {
        let mut owner = app.world_mut().non_send_mut::<HostOwner>();
        let play = owner.play.as_mut().ok_or("play")?;
        play.view =
            PlayView::new(TileCoord::new(100, 100), position.floor, &[])?.with_entities(players)?;
    }
    click(&mut app, |kind| matches!(kind, Kind::Refresh))?;
    command(&outbox, &mut commands)?;
    publish(&outbox, &party, party::PartyDisposition::Ok)?;
    app.update();
    let row = app
        .world_mut()
        .query::<(Entity, &Name, &Control, &AccessibilityNode)>()
        .iter(app.world())
        .find_map(|(entity, name, control, _)| {
            (name.as_str() == "party.combat-row" && matches!(control.kind, Kind::Member(2)))
                .then_some(entity)
        })
        .ok_or("rendered member button")?;
    let owner = app.world().non_send::<HostOwner>();
    let play = owner.play.as_ref().ok_or("play")?;
    let menu = Menu::new(Target::Item(rune.handle), true, false).with_targeting(true);
    assert!(
        play.view
            .world_context_choose(&play.link, &menu, Action::UseRune)
    );
    assert!(play.link.use_with_armed());
    assert!(commands.try_recv().is_err());

    let expected = Command {
        action: Action::UseOn(rune.handle),
        target: Target::Creature(target),
        selection: None,
    };
    let click_row = |app: &mut App, button| {
        let pointer = Pointer::new(
            PointerId::Mouse,
            Location {
                target: bevy::camera::NormalizedRenderTarget::None {
                    width: 100,
                    height: 100,
                },
                position: Vec2::ZERO,
            },
        );
        let hit = HitData::new(row, 0., None, None);
        app.world_mut().trigger(PointerPress {
            entity: row,
            pointer: pointer.clone(),
            button,
            hit: hit.clone(),
            count: 1,
        });
        app.world_mut().flush();
        app.world_mut().trigger(PointerClick {
            entity: row,
            pointer: pointer.clone(),
            button,
            hit: hit.clone(),
            duration: std::time::Duration::ZERO,
            count: 1,
        });
        app.world_mut().trigger(PointerRelease {
            entity: row,
            pointer,
            button,
            hit,
        });
        app.world_mut().flush();
    };
    click_row(&mut app, PointerButton::Secondary);
    assert!(
        commands.try_recv().is_err(),
        "secondary click must never submit a rune"
    );
    let owner = app.world().non_send::<HostOwner>();
    let link = &owner.play.as_ref().ok_or("play")?.link;
    assert!(!link.use_with_armed());
    assert_eq!(link.party_panel().selected_member, None);
    let play = owner.play.as_ref().ok_or("play")?;
    assert!(
        play.view
            .world_context_choose(&play.link, &menu, Action::UseRune)
    );
    assert!(play.link.use_with_armed());
    if refreshing {
        play.link
            .party_request(oteryn_client_ui::party::Intent::Refresh);
        command(&outbox, &mut commands)?;
        app.update();
    }
    if keyboard {
        use bevy::input::{
            ButtonState,
            keyboard::{Key, KeyboardInput},
        };
        use bevy::input_focus::{FocusCause, FocusedInput, InputFocus};

        let world = app.world_mut();
        let window = world.spawn_empty().id();
        world
            .resource_mut::<InputFocus>()
            .set(row, FocusCause::Navigated);
        let focused = world.resource::<InputFocus>().get().ok_or("focused row")?;
        world.trigger(FocusedInput::new(
            focused,
            KeyboardInput {
                key_code: KeyCode::Enter,
                logical_key: Key::Enter,
                state: ButtonState::Pressed,
                text: None,
                repeat: false,
                window,
            },
            window,
        ));
        world.flush();
    } else {
        click_row(&mut app, PointerButton::Primary);
    }
    assert!(
        matches!(commands.try_recv(), Ok(PlayCommand::WorldContext(command)) if command == expected),
        "the rendered member row must send a use-on command for its exact entity"
    );
    assert!(commands.try_recv().is_err());
    click_row(&mut app, PointerButton::Primary);
    assert!(commands.try_recv().is_err());
    let owner = app.world().non_send::<HostOwner>();
    let link = &owner.play.as_ref().ok_or("play")?.link;
    assert!(!link.use_with_armed());
    // The rune took one click; the next one selects the member as usual.
    assert_eq!(link.party_panel().selected_member, Some(2));

    Ok(())
}

#[test]
fn actual_member_and_invitation_controls_send_exact_handles_without_optimistic_membership() -> Result
{
    for action in [
        Kind::Pass,
        Kind::Kick,
        Kind::Join,
        Kind::Leave,
        Kind::Shared,
    ] {
        let (mut app, mut commands, outbox) = app()?;
        let roles: Vec<_> = app
            .world_mut()
            .query::<&crate::bevy_shell::game_ui::dialog::RememberScroll>()
            .iter(app.world())
            .map(|key| (key.0, key.1))
            .collect();
        assert_eq!(
            roles
                .iter()
                .collect::<std::collections::BTreeSet<_>>()
                .len(),
            roles.len()
        );
        let before = app
            .world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .party_panel()
            .state;
        if matches!(action, Kind::Pass | Kind::Kick) {
            click(&mut app, |kind| matches!(kind, Kind::Member(2)))?;
            app.update();
        }
        if matches!(action, Kind::Join) {
            click(&mut app, |kind| matches!(kind, Kind::Invitation(3)))?;
            app.update();
        }
        click(&mut app, |kind| {
            matches!(
                (kind, action),
                (Kind::Pass, Kind::Pass)
                    | (Kind::Kick, Kind::Kick)
                    | (Kind::Join, Kind::Join)
                    | (Kind::Leave, Kind::Leave)
                    | (Kind::Shared, Kind::Shared)
            )
        })?;
        let sent = command(&outbox, &mut commands)?;
        if matches!(action, Kind::Shared) {
            assert_eq!(sent.shared_setting(), Some(true));
        } else {
            assert_eq!(
                party::decode_party_intent(&sent.payload).map_err(|_| "intent")?,
                match action {
                    Kind::Pass => party::PartyIntent::PassLeadership(2),
                    Kind::Kick => party::PartyIntent::Kick(2),
                    Kind::Join => party::PartyIntent::Accept(3),
                    _ => party::PartyIntent::Leave,
                }
            );
        }
        assert_eq!(
            app.world()
                .non_send::<HostOwner>()
                .play
                .as_ref()
                .ok_or("play")?
                .link
                .party_panel()
                .state,
            before
        );
        assert!(commands.try_recv().is_err());
        publish(&outbox, &state(), party::PartyDisposition::NotLeader)?;
        app.update();
        let panel = app
            .world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .party_panel();
        assert_eq!(panel.state, before);
        assert!(panel.pending.is_none());
        assert!(
            panel
                .feedback
                .is_some_and(|message| message.contains("leader"))
        );
    }
    Ok(())
}
#[test]
fn closing_pending_party_preserves_data_and_late_response_stays_closed() -> Result {
    let (mut app, mut commands, outbox) = app()?;
    click(&mut app, |kind| matches!(kind, Kind::Refresh))?;
    assert_eq!(
        command(&outbox, &mut commands)?.kind,
        party::COMMAND_TYPE_PARTY_QUERY
    );
    click(&mut app, |kind| matches!(kind, Kind::Close))?;
    app.update();
    let panel = app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .party_panel();
    assert!(!panel.open);
    assert!(panel.pending.is_some());
    assert_eq!(panel.state, Some(state()));
    publish(&outbox, &state(), party::PartyDisposition::Ok)?;
    app.update();
    assert_eq!(
        app.world_mut()
            .query::<&Name>()
            .iter(app.world())
            .filter(|name| name.as_str() == "party.sidebar")
            .count(),
        0
    );
    assert!(commands.try_recv().is_err());
    Ok(())
}
#[test]
fn stale_revision_selection_pending_capability_and_top_modal_never_dispatch() -> Result {
    let (mut app, mut commands, outbox) = app()?;
    click(&mut app, |kind| matches!(kind, Kind::Member(2)))?;
    app.update();
    let mut changed = state();
    changed.members[1].name = "Changed member".into();
    app.world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .party_request(oteryn_client_ui::party::Intent::Refresh);
    let _ = command(&outbox, &mut commands)?;
    publish(&outbox, &changed, party::PartyDisposition::Ok)?;
    click(&mut app, |kind| matches!(kind, Kind::Kick))?;
    assert!(commands.try_recv().is_err());
    app.update();
    let modal = app
        .world_mut()
        .spawn((super::super::GameModal, GlobalZIndex(180), Node::default()))
        .id();
    click(&mut app, |kind| matches!(kind, Kind::Leave))?;
    assert!(commands.try_recv().is_err());
    app.world_mut().entity_mut(modal).despawn();
    app.update();
    outbox.bevy_party_selected(false, true, "Leader");
    click(&mut app, |kind| matches!(kind, Kind::Leave))?;
    assert!(commands.try_recv().is_err());
    outbox.bevy_party_selected(true, true, "Leader");
    app.world_mut().non_send_mut::<HostOwner>().close();
    click(&mut app, |kind| matches!(kind, Kind::Leave))?;
    assert!(commands.try_recv().is_err());
    Ok(())
}
mod batch31_notices;
mod context;
mod enter_key;
mod refresh;

#[test]
fn party_combat_rows_show_wire_vitals_summons_and_reachable_filters() -> Result {
    use crate::character_selection::ChannelChoice;
    use oteryn_platform_contracts::DirectoryPvpType;

    let (mut app, mut commands, outbox) = app()?;
    let mut result = state();
    let current = "01900000-0000-7000-8000-000000000001";
    let other = "01900000-0000-7000-8000-000000000002";
    let choice = |id: &str, name: &str| ChannelChoice {
        ping: Default::default(),
        id: id.into(),
        name: name.into(),
        pvp_type: DirectoryPvpType::OptionalPvp,
        region: "EU".into(),
    };
    app.world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .world_channels(
            "character",
            current,
            &[choice(current, "A"), choice(other, "B")],
        );
    result.members[0].channel = oteryn_platform_client::native_login::parse_uuid_v7(current);
    result.members[1].channel = oteryn_platform_client::native_login::parse_uuid_v7(other);
    let row = |id, name: &str, summon, distance| party::PartyListEntity {
        entity: EntityRef {
            identity: [id; 16],
            generation: 1,
        },
        name: name.into(),
        vocation: 1,
        summon,
        distance,
        health_percent: (distance <= 30).then_some(42),
        mana_percent: (distance <= 30).then_some(65),
        skull: (distance <= 30).then_some(3),
        portrait: None,
        portrait_colours: [[0; 3]; 4],
    };
    result.members[0].list = vec![row(1, "Zed", false, 30), row(3, "Summon", true, 30)];
    result.members[1].list = vec![row(2, "Amy", false, 31)];
    click(&mut app, |kind| matches!(kind, Kind::Refresh))?;
    let _ = command(&outbox, &mut commands)?;
    publish(&outbox, &result, party::PartyDisposition::Ok)?;
    app.update();
    let count = |app: &mut App, tag: &str| {
        app.world_mut()
            .query::<&Name>()
            .iter(app.world())
            .filter(|name| name.as_str() == tag)
            .count()
    };
    assert_eq!(count(&mut app, "party.combat-row"), 3);
    assert_eq!(count(&mut app, "party.health"), 2);
    assert_eq!(count(&mut app, "party.mana"), 2);
    assert_eq!(count(&mut app, "party.skull"), 2);
    let mut text = app.world_mut().query::<(&Text, &TextColor)>();
    for (name, color) in [
        ("Zed — A", Color::srgb_u8(248, 219, 56)),
        ("Amy — B", Color::srgb_u8(128, 128, 128)),
        ("↳ Summon", Color::srgb_u8(248, 219, 56)),
    ] {
        assert!(
            text.iter(app.world())
                .any(|(text, tint)| text.0 == name && tint.0 == color),
            "{name}"
        );
    }
    let fills: Vec<_> = app
        .world_mut()
        .query::<(&Name, &Node)>()
        .iter(app.world())
        .filter(|(name, _)| name.as_str() == "party.health.fill")
        .map(|(_, node)| node.width)
        .collect();
    assert_eq!(fills, vec![percent(42.); 2]);
    // Drive the actual button observer, rather than changing the retained model directly.
    let button = app
        .world_mut()
        .query::<(&Text, &ChildOf)>()
        .iter(app.world())
        .find(|(text, _)| text.0 == "Summons")
        .map(|(_, parent)| parent.parent())
        .ok_or("summon filter")?;
    app.world_mut().trigger(Activate { entity: button });
    app.update();
    assert_eq!(count(&mut app, "party.combat-row"), 2);
    assert_eq!(count(&mut app, "party.health"), 1);
    click(&mut app, |kind| {
        matches!(kind, Kind::Sort(oteryn_client_ui::party::ListSort::Name))
    })?;
    app.update();
    let parent = app
        .world_mut()
        .query::<(&Name, &ChildOf)>()
        .iter(app.world())
        .find(|(name, _)| name.as_str() == "party.combat-row")
        .map(|(_, parent)| parent.parent())
        .ok_or("combat list")?;
    let order: Vec<_> = app
        .world()
        .get::<Children>(parent)
        .ok_or("rows")?
        .iter()
        .filter_map(|entity| app.world().get::<Control>(entity))
        .filter_map(|control| {
            if let Kind::Member(handle) = control.kind {
                Some(handle)
            } else {
                None
            }
        })
        .collect();
    assert_eq!(
        order,
        [2, 1],
        "Name sorting must reorder the actual rendered rows"
    );
    click(&mut app, |kind| matches!(kind, Kind::Filter(1)))?;
    app.update();
    assert_eq!(count(&mut app, "party.combat-row"), 0);

    assert!(
        commands.try_recv().is_err(),
        "local filtering must not send membership commands"
    );
    Ok(())
}

include!("party_dock_cases.rs");

mod revoke;

#[test]
fn shared_xp_reentry_uses_one_authoritative_snapshot_after_member_leaves_range() -> Result {
    // audit row L12-228
    let (owner, mut commands, outbox) = host()?;
    owner.play.as_ref().ok_or("play")?.link.open_party();
    let _ = commands.try_recv()?;
    let mut initial = state();
    initial.shared_xp_enabled = false;
    publish(&outbox, &initial, party::PartyDisposition::Ok)?;
    owner
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .party_request(oteryn_client_ui::party::Intent::ToggleSharedExperience);
    assert!(outbox.fixture_party_command(commands.try_recv()?).is_some());
    let mut reentered = state();
    reentered.shared_xp_enabled = true;
    reentered.members.pop();
    publish(&outbox, &reentered, party::PartyDisposition::Ok)?;
    let panel = owner.play.as_ref().ok_or("play")?.link.party_panel();
    let state = panel.state.ok_or("party state")?;
    assert!(state.shared_xp_enabled);
    assert_eq!(state.members.len(), 1);
    assert_eq!(state.members[0].name, "Leader");
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[test]
fn lane03_party_dock_shows_train_and_protect_countdowns() -> Result {
    let (mut app, mut commands, outbox) = app()?;
    app.world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .party_request(Intent::Refresh);
    assert!(outbox.fixture_party_command(commands.try_recv()?).is_some());
    let mut roster = state();
    roster.members[0].party_spell_remaining_ms = Some([30_000, 20_000, 0, 0, 0]);
    publish(&outbox, &roster, party::PartyDisposition::Ok)?;
    app.update();
    let labels: Vec<_> = app
        .world_mut()
        .query::<&Text>()
        .iter(app.world())
        .map(|text| text.0.as_str())
        .collect();
    assert!(
        labels
            .iter()
            .any(|label| label.contains("Train Party: 30s"))
    );
    assert!(
        labels
            .iter()
            .any(|label| label.contains("Protect Party: 20s"))
    );
    assert!(!labels.iter().any(|label| label.contains("Heal Party:")));
    Ok(())
}

#[test]
fn lane03_party_dock_names_all_active_spell_effects() -> Result {
    let (mut app, mut commands, outbox) = app()?;
    app.world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .party_request(Intent::Refresh);
    assert!(outbox.fixture_party_command(commands.try_recv()?).is_some());
    let mut roster = state();
    roster.members[1].party_spell_remaining_ms = Some([0, 0, 10_000, 15_000, 25_000]);
    publish(&outbox, &roster, party::PartyDisposition::Ok)?;
    app.update();
    let labels: Vec<_> = app
        .world_mut()
        .query::<&Text>()
        .iter(app.world())
        .map(|text| text.0.as_str())
        .collect();
    for expected in [
        "Enchant Party: 10s",
        "Heal Party: 15s",
        "Enlighten Party: 25s",
    ] {
        assert!(
            labels.iter().any(|label| label.contains(expected)),
            "{expected}"
        );
    }
    Ok(())
}

fn control_entity(
    app: &mut App,
    kind: impl Fn(Kind) -> bool,
) -> std::result::Result<Entity, Box<dyn std::error::Error>> {
    Ok(app
        .world_mut()
        .query::<(Entity, &Control)>()
        .iter(app.world())
        .find(|(_, control)| kind(control.kind))
        .map(|(entity, _)| entity)
        .ok_or("control")?)
}

#[test]
fn a_changed_party_view_keeps_the_pressed_controls_and_their_members() -> Result {
    let (mut app, mut commands, outbox) = app()?;
    let leave = control_entity(&mut app, |kind| matches!(kind, Kind::Leave))?;
    let member = control_entity(&mut app, |kind| matches!(kind, Kind::Member(2)))?;
    let mut changed = state();
    changed.members[1].name = "Renamed".into();
    changed.members.reverse();
    click(&mut app, |kind| matches!(kind, Kind::Refresh))?;
    command(&outbox, &mut commands)?;
    publish(&outbox, &changed, party::PartyDisposition::Ok)?;
    app.update();
    assert_eq!(
        control_entity(&mut app, |kind| matches!(kind, Kind::Leave))?,
        leave
    );
    assert_eq!(
        control_entity(&mut app, |kind| matches!(kind, Kind::Member(2)))?,
        member
    );
    // The pick leaf inside a control is the control itself, so a rebuild cannot steal a click.
    let mut inside = app
        .world()
        .get::<Children>(member)
        .ok_or("member content")?
        .to_vec();
    while let Some(entity) = inside.pop() {
        assert_eq!(
            app.world().get::<bevy::picking::Pickable>(entity),
            Some(&bevy::picking::Pickable::IGNORE)
        );
        if let Some(children) = app.world().get::<Children>(entity) {
            inside.extend(children.to_vec());
        }
    }
    app.world_mut().trigger(Activate { entity: member });
    app.world_mut().trigger(Activate { entity: leave });
    assert_eq!(
        party::decode_party_intent(&command(&outbox, &mut commands)?.payload)
            .map_err(|_| "intent")?,
        party::PartyIntent::Leave
    );
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[test]
fn a_party_refusal_stays_through_the_periodic_refresh() -> Result {
    let (mut app, mut commands, outbox) = app()?;
    click(&mut app, |kind| matches!(kind, Kind::Leave))?;
    command(&outbox, &mut commands)?;
    publish(&outbox, &state(), party::PartyDisposition::NotLeader)?;
    let panel = |app: &App| -> std::result::Result<PartyPanel, &'static str> {
        let play = app.world().non_send::<HostOwner>().play.as_ref();
        Ok(play.ok_or("play")?.link.party_panel())
    };
    let refusal = panel(&app)?.feedback;
    assert_eq!(
        refusal,
        Some("The server refused: only the party leader can do that")
    );
    app.insert_resource(bevy::time::TimeUpdateStrategy::ManualDuration(
        std::time::Duration::from_secs(1),
    ));
    app.world_mut()
        .resource_mut::<Time<Virtual>>()
        .set_max_delta(std::time::Duration::from_secs(2));
    app.update();
    app.update();
    assert_eq!(
        command(&outbox, &mut commands)?.kind,
        party::COMMAND_TYPE_PARTY_QUERY
    );
    assert_eq!(panel(&app)?.feedback, refusal);
    // Stop the clock, so the answered poll is not followed by the next one at once.
    app.insert_resource(bevy::time::TimeUpdateStrategy::ManualDuration(
        std::time::Duration::ZERO,
    ));
    publish(&outbox, &state(), party::PartyDisposition::Ok)?;
    app.update();
    assert_eq!(panel(&app)?.feedback, refusal);
    assert!(panel(&app)?.pending.is_none());
    Ok(())
}
