use super::*;
use crate::{
    combat_input::PlayCommand,
    play::{PlayView, play_channel},
};
use oteryn_client_runtime::party::{PartyResponse, party};
use oteryn_session::{
    ActorPosition, EntityDetail, EntityDisplayName, EntityKind, EntityRef, StepDirection,
    WorldSpatialEntity, actor_motion::ActorMotion,
};
type Result = std::result::Result<(), Box<dyn std::error::Error>>;
type Fixture = (
    App,
    tokio::sync::mpsc::UnboundedReceiver<PlayCommand>,
    crate::play::Outbox,
);

const OWN: TileCoord = TileCoord { x: 100, y: 100 };
const OTHER: TileCoord = TileCoord { x: 101, y: 100 };
const NEW: [&str; 12] = [
    "Join Friend's party",
    "Revoke Friend's party invitation",
    "Pass leadership to Friend",
    "Invite to private chat",
    "Exclude from private chat",
    "Customise Character",
    "Mount",
    "Dismount",
    "Leave Party",
    "Enable Shared Experience",
    "Disable Shared Experience",
    "Stop Follow",
];

fn actor(identity: u8, x: i32, mount_look_type: u32) -> WorldSpatialEntity {
    WorldSpatialEntity {
        motion: Some(ActorMotion {
            mount_look_type,
            ..ActorMotion::default()
        }),
        display_name: EntityDisplayName::new(if identity == 1 { "Self" } else { "Friend" }).ok(),
        entity: EntityRef {
            identity: [identity; 16],
            generation: 3,
        },
        kind: EntityKind::Player,
        position: ActorPosition {
            x,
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
    events.bevy_party_selected(true, true, "Self");
    let mut view = PlayView::new(OWN, 7, &[])?
        .with_entities(vec![actor(1, OWN.x, 0), actor(2, OTHER.x, 0)])?;
    view.set_own_identity([1; 16]);
    host.play = Some(super::super::owner::ActivePlay { view, link });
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

fn link(app: &App) -> std::result::Result<&crate::play::PlayLink, Box<dyn std::error::Error>> {
    Ok(&app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link)
}

fn entry(handle: u64, name: &str, leader: bool, expires_at: u64) -> party::PartyEntry {
    party::PartyEntry {
        channel: None,
        list: Vec::new(),
        handle,
        name: name.into(),
        leader,
        expires_at,
        party_spell_remaining_ms: None,
    }
}

fn load_party(
    app: &App,
    commands: &mut tokio::sync::mpsc::UnboundedReceiver<PlayCommand>,
    events: &crate::play::Outbox,
    members: Vec<party::PartyEntry>,
    invitations: Vec<party::PartyEntry>,
) -> Result {
    link(app)?.open_party();
    let _ = commands.try_recv()?;
    let view = party::PartyResult {
        disposition: party::PartyDisposition::Ok,
        shared_xp_enabled: false,
        members,
        invitations,
    };
    let bytes = party::encode_party_result(&view).map_err(|_| "party view")?;
    events.bevy_party_response(&PartyResponse {
        status: oteryn_session::CommandStatus::Accepted,
        operation: bytes.clone(),
        view: Some(bytes),
    });
    link(app)?.party_close();
    while commands.try_recv().is_ok() {}
    Ok(())
}

fn open(app: &mut App, tile: TileCoord) {
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .request_world_context(tile);
    app.update();
}

fn shown(app: &mut App) -> Vec<&'static str> {
    let texts: Vec<String> = app
        .world_mut()
        .query::<&Text>()
        .iter(app.world())
        .map(|text| text.0.clone())
        .collect();
    NEW.into_iter()
        .filter(|caption| texts.iter().any(|text| text == caption))
        .collect()
}

fn has_row(app: &mut App, caption: &str) -> bool {
    app.world_mut()
        .query::<&Text>()
        .iter(app.world())
        .any(|text| text.0 == caption)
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

fn party_intent(
    commands: &mut tokio::sync::mpsc::UnboundedReceiver<PlayCommand>,
    events: &crate::play::Outbox,
) -> std::result::Result<party::PartyIntent, Box<dyn std::error::Error>> {
    let command = events
        .fixture_party_command(commands.try_recv()?)
        .ok_or("party command")?;
    Ok(party::decode_party_intent(&command.payload).map_err(|_| "intent")?)
}

#[test]
fn player_and_own_menus_offer_nothing_new_without_the_admitting_state() -> Result {
    for tile in [OWN, OTHER] {
        let (mut app, _commands, _events) = app()?;
        open(&mut app, tile);
        assert!(shown(&mut app).is_empty());
    }
    Ok(())
}

#[test]
fn invited_player_menu_joins_their_party() -> Result {
    let (mut app, mut commands, events) = app()?;
    load_party(
        &app,
        &mut commands,
        &events,
        vec![],
        vec![entry(5, "Friend", false, 9)],
    )?;
    open(&mut app, OTHER);
    assert_eq!(shown(&mut app), ["Join Friend's party"]);
    choose(&mut app, "Join Friend's party")?;
    assert_eq!(
        party_intent(&mut commands, &events)?,
        party::PartyIntent::Accept(5)
    );
    Ok(())
}

#[test]
fn leader_menus_revoke_pass_leave_and_share() -> Result {
    let members = || vec![entry(1, "Self", true, 0), entry(2, "Friend", false, 0)];
    let alone = || vec![entry(1, "Self", true, 0)];
    for (tile, party, caption, expected) in [
        (
            OTHER,
            members(),
            "Pass leadership to Friend",
            party::PartyIntent::PassLeadership(2),
        ),
        (
            OTHER,
            alone(),
            "Revoke Friend's party invitation",
            party::PartyIntent::Revoke(actor(2, OTHER.x, 0).entity),
        ),
        (OWN, members(), "Leave Party", party::PartyIntent::Leave),
    ] {
        let (mut app, mut commands, events) = app()?;
        load_party(&app, &mut commands, &events, party, vec![])?;
        events.bevy_party_outgoing(vec![actor(2, OTHER.x, 0).entity]);
        open(&mut app, tile);
        let offered: &[&str] = if tile == OWN {
            &["Leave Party", "Enable Shared Experience"]
        } else {
            // One party row at a time, as the reference chooses it by the shields.
            &[caption]
        };
        assert_eq!(shown(&mut app), offered);
        assert!(!has_row(&mut app, "Invite to Party"));
        assert!(!has_row(&mut app, "Party"));
        choose(&mut app, caption)?;
        assert_eq!(party_intent(&mut commands, &events)?, expected);
    }
    let (mut app, mut commands, events) = app()?;
    load_party(&app, &mut commands, &events, members(), vec![])?;
    open(&mut app, OWN);
    choose(&mut app, "Enable Shared Experience")?;
    let command = events
        .fixture_party_command(commands.try_recv()?)
        .ok_or("shared experience command")?;
    assert_eq!(command.shared_setting(), Some(true));
    Ok(())
}

#[test]
fn party_row_survives_other_changes_and_a_stale_one_shows_the_party() -> Result {
    let members = |others: &[(u64, &str)]| {
        let mut members = vec![entry(1, "Self", true, 0)];
        members.extend(others.iter().map(|(id, name)| entry(*id, name, false, 0)));
        members
    };
    let friend = (2, "Friend");
    for (now, holds) in [
        (vec![friend, (3, "Third")], true),
        (vec![(3, "Third")], false),
        (vec![(2, "Other")], false),
    ] {
        let (mut app, mut commands, events) = app()?;
        load_party(&app, &mut commands, &events, members(&[friend]), vec![])?;
        open(&mut app, OTHER);
        load_party(&app, &mut commands, &events, members(&now), vec![])?;
        choose(&mut app, "Pass leadership to Friend")?;
        if holds {
            assert_eq!(
                party_intent(&mut commands, &events)?,
                party::PartyIntent::PassLeadership(2)
            );
        } else {
            assert!(commands.try_recv().is_err());
        }
        assert!(link(&app)?.party_panel().open, "the Party List shows why");
    }
    Ok(())
}

#[test]
fn player_menu_offers_private_chat_only_to_an_own_channel() -> Result {
    use oteryn_client_runtime::chat_private_channel::PrivateChannelIntent;
    let (mut app, _commands, _events) = app()?;
    // No own channel: nothing to invite to.
    open(&mut app, OTHER);
    assert!(shown(&mut app).is_empty());
    for (caption, expected) in [
        (
            "Invite to private chat",
            PrivateChannelIntent::Invite {
                name: "Friend".into(),
            },
        ),
        (
            "Exclude from private chat",
            PrivateChannelIntent::Exclude {
                name: "Friend".into(),
            },
        ),
    ] {
        let (mut app, mut commands, _events) = app_with_private_channel()?;
        open(&mut app, OTHER);
        assert_eq!(
            shown(&mut app),
            ["Invite to private chat", "Exclude from private chat"]
        );
        choose(&mut app, caption)?;
        let PlayCommand::ChatPublic(oteryn_session::ChatIntent::PrivateChannel(intent)) =
            commands.try_recv()?
        else {
            return Err("private chat command".into());
        };
        assert_eq!(intent, expected);
    }
    Ok(())
}

fn app_with_private_channel() -> std::result::Result<Fixture, Box<dyn std::error::Error>> {
    let (app, commands, events) = app()?;
    events.bevy_vip_owned_channel();
    Ok((app, commands, events))
}

#[test]
fn own_menu_customises_and_toggles_the_mount() -> Result {
    let (mut app, mut commands, events) = app()?;
    events.bevy_appearance_selected();
    open(&mut app, OWN);
    assert_eq!(shown(&mut app), ["Customise Character"]);
    choose(&mut app, "Customise Character")?;
    assert!(link(&app)?.appearance_panel().open);
    assert!(commands.try_recv().is_err());

    for (look, caption) in [(0, "Mount"), (9, "Dismount")] {
        let (mut app, mut commands, _events) = app_with_mount(look)?;
        open(&mut app, OWN);
        assert_eq!(shown(&mut app), [caption]);
        choose(&mut app, caption)?;
        let PlayCommand::Feature(command) = commands.try_recv()? else {
            return Err("mount command".into());
        };
        assert_eq!(
            Some(command),
            oteryn_client_ui::actor_motion::mount_command(true, look == 0)
        );
    }
    Ok(())
}

fn app_with_mount(look: u32) -> std::result::Result<Fixture, Box<dyn std::error::Error>> {
    let (app, commands, events) = app()?;
    events.bevy_mount_test_actor(actor(1, OWN.x, look));
    Ok((app, commands, events))
}

#[test]
fn followed_creature_offers_stop_follow_in_place_of_follow() -> Result {
    use oteryn_session::target_move::{TargetMoveIntent, decode_target_move_intent};
    let (mut app, mut commands, events) = app()?;
    events.bevy_follow_target(actor(3, 0, 0).entity);
    open(&mut app, OTHER);
    assert!(shown(&mut app).is_empty(), "another creature is followed");
    assert!(has_row(&mut app, "Follow"));

    events.bevy_follow_target(actor(2, OTHER.x, 0).entity);
    open(&mut app, OTHER);
    assert_eq!(shown(&mut app), ["Stop Follow"]);
    assert!(!has_row(&mut app, "Follow"));
    choose(&mut app, "Stop Follow")?;
    let PlayCommand::ServerMechanic(command) = commands.try_recv()? else {
        return Err("target move command".into());
    };
    assert_eq!(
        decode_target_move_intent(&command.payload).map_err(|error| format!("{error:?}"))?,
        TargetMoveIntent::Stop
    );
    Ok(())
}
