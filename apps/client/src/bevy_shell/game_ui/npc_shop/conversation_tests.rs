use super::*;
use oteryn_session::{ActorPosition, EntityDetail, EntityKind, StepDirection, WorldSpatialEntity};
fn npc() -> EntityRef {
    EntityRef {
        identity: [9; 16],
        generation: 2,
    }
}
fn reply(outbox: &crate::play::Outbox, lines: &[&str]) {
    outbox.push(vec![SessionEvent::NpcConversation(AppliedDelta {
        server_sequence: 1,
        base_revision: 0,
        new_revision: 1,
        value: npc_service::NpcConversation {
            open: Some((npc(), npc_service::NpcConversationState::Open)),
            lines: lines.iter().map(|line| (*line).to_owned()).collect(),
        },
    })]);
}
/// What the player reads in the conversation.
pub(super) fn transcript_text(world: &World, transcript: Entity) -> String {
    world
        .get::<Children>(transcript)
        .into_iter()
        .flatten()
        .filter_map(|child| world.get::<TextSpan>(*child))
        .map(|span| span.0.as_str())
        .collect()
}
/// Presses Enter in the text field.
pub(super) fn enter(app: &mut App, field: Entity) {
    use bevy::input::{
        ButtonState,
        keyboard::{Key, KeyboardInput},
    };
    app.world_mut()
        .resource_mut::<InputFocus>()
        .set(field, bevy::input_focus::FocusCause::Navigated);
    app.world_mut().write_message(KeyboardInput {
        key_code: KeyCode::Enter,
        logical_key: Key::Enter,
        state: ButtonState::Pressed,
        text: None,
        repeat: false,
        window: Entity::PLACEHOLDER,
    });
}
#[test]
fn normalized_npc_shortcut_reaches_current_floor_actor_and_respects_blocked_modal() -> Result {
    use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};
    let (mut host, mut commands, outbox) = fixture()?;
    outbox.bevy_npc_dialogue_supported();
    host.play.as_ref().ok_or("play")?.link.npc_shop_close();
    let mut view = PlayView::new(TileCoord::new(100, 100), 7, &[])?.with_entities(vec![
        WorldSpatialEntity {
            motion: None,
            display_name: None,
            kind: EntityKind::Npc,
            entity: npc(),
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
        },
    ])?;
    view.click(TileCoord::new(101, 100))?;
    assert_eq!(view.selected_npc(), Some(npc()));
    host.play.as_mut().ok_or("play")?.view = view;
    let key = NormalizedInputEvent::Key {
        code: KeyCode::new(27)?,
        state: ButtonState::Pressed,
        modifiers: Modifiers::one(Modifier::Control).with(Modifier::Shift),
        repeat: false,
    };
    host.route_input(std::slice::from_ref(&key), true);
    assert!(commands.try_recv().is_err());
    let dialog = {
        let play = host.play.as_ref().ok_or("play")?;
        play.link.bevy_server_modal_fixture()
    };
    host.route_input(std::slice::from_ref(&key), false);
    assert!(commands.try_recv().is_err());
    drop(dialog);
    // The options are an ordinary window: the shortcut works beside them.
    host.open_graphics();
    host.route_input(&[key], false);
    let PlayCommand::NpcTalk(intent) = commands.try_recv()? else {
        return Err("NPC greeting missing".into());
    };
    assert_eq!(intent.npc_actor, npc());
    assert_eq!(intent.text, "hi");
    assert!(commands.try_recv().is_err());
    let link = &host.play.as_ref().ok_or("play")?.link;
    link.npc_dialogue_close();
    assert!(
        link.npc_dialogue_panel().pending,
        "dismissing must preserve the in-flight gate"
    );
    assert!(!link.npc_dialogue_is_visible());
    assert!(!link.npc_dialogue_submit(npc(), "trade"));
    assert!(commands.try_recv().is_err());
    Ok(())
}
#[test]
fn the_trade_opens_in_the_window_of_the_conversation() -> Result {
    let (host, mut commands, outbox) = fixture()?;
    outbox.bevy_npc_dialogue_supported();
    host.play.as_ref().ok_or("play")?.link.npc_shop_close();
    reply(&outbox, &["Welcome. Ask for {trade}."]);
    assert!(
        host.play
            .as_ref()
            .ok_or("play")?
            .link
            .npc_dialogue_panel()
            .visible()
    );
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        bevy::asset::AssetPlugin::default(),
        source::GlobalUiPlugin,
    ))
    .init_asset::<Image>()
    .init_asset::<Font>()
    .init_resource::<InputFocus>()
    .insert_non_send(host)
    .add_systems(Startup, crate::bevy_shell::ui::setup);
    super::super::super::modal::install(&mut app);
    install(&mut app);
    app.update();
    let panel = app
        .world_mut()
        .query_filtered::<Entity, With<Panel>>()
        .single(app.world())?;
    let widgets = app.world().resource::<State>().widgets.ok_or("widgets")?;
    assert_eq!(
        app.world()
            .get::<Node>(widgets.trade)
            .ok_or("trade region")?
            .display,
        Display::None,
        "plain talk shows no goods"
    );
    publish(&outbox, 8, 12);
    app.update();
    assert_eq!(
        app.world()
            .get::<Node>(widgets.trade)
            .ok_or("trade region")?
            .display,
        Display::Flex
    );
    // The keyword is shown without its braces, below the header of the conversation.
    let transcript = transcript_text(app.world(), widgets.conversation.transcript);
    let (header, words) = transcript.split_once('\n').ok_or("header")?;
    assert!(header.ends_with("Talking to NPC"), "{header}");
    assert_eq!(words, "NPC says: Welcome. Ask for trade.");
    let mode = app
        .world_mut()
        .query::<(Entity, &conversation::Control)>()
        .iter(app.world())
        .find_map(|(e, c)| matches!(c.kind, conversation::Kind::ChatMode).then_some(e))
        .ok_or("chat mode")?;
    let before = app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .chat_panel()
        .console
        .mode;
    app.world_mut().trigger(Activate { entity: mode });
    assert_eq!(
        app.world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .chat_panel()
            .console
            .mode,
        before.next()
    );
    app.update();
    assert!(
        app.world()
            .get::<bevy::ui::InteractionDisabled>(widgets.conversation.message)
            .is_some()
    );
    app.world_mut()
        .entity_mut(widgets.conversation.message)
        .insert(EditableText::new("hi"));
    enter(&mut app, widgets.conversation.message);
    app.update();
    assert!(commands.try_recv().is_err());
    app.world_mut().trigger(Activate { entity: mode });
    app.update();
    assert!(
        app.world()
            .get::<bevy::ui::InteractionDisabled>(widgets.conversation.message)
            .is_none()
    );
    let keyword = app.world_mut().query::<(Entity, &conversation::Control)>().iter(app.world())
        .find(|(_,control)|matches!(&control.kind, conversation::Kind::Keyword(word) if word == "trade"))
        .map(|(entity,_)|entity).ok_or("server keyword")?;
    app.world_mut().trigger(Activate { entity: keyword });
    let PlayCommand::NpcTalk(intent) = commands.try_recv()? else {
        return Err("trade talk".into());
    };
    assert_eq!(intent.npc_actor, npc());
    assert_eq!(intent.text, "trade");
    publish(&outbox, 9, 12);
    reply(&outbox, &["Here are my goods."]);
    app.update();
    assert_eq!(
        app.world_mut()
            .query_filtered::<Entity, With<Panel>>()
            .single(app.world())?,
        panel
    );
    assert_eq!(
        app.world()
            .get::<Node>(widgets.trade)
            .ok_or("trade region")?
            .display,
        Display::Flex
    );
    let close = app
        .world_mut()
        .query::<(Entity, &Action)>()
        .iter(app.world())
        .find(|(_, control)| matches!(control.kind, Kind::Close))
        .map(|(entity, _)| entity)
        .ok_or("close")?;
    app.world_mut().trigger(Activate { entity: close });
    app.update();
    assert!(
        !app.world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .npc_dialogue_is_visible()
    );
    assert!(
        !app.world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .npc_shop_is_open()
    );
    assert_eq!(
        app.world_mut()
            .query_filtered::<Entity, With<Panel>>()
            .iter(app.world())
            .count(),
        0
    );
    assert!(commands.try_recv().is_err());
    Ok(())
}
#[path = "conversation_text_tests.rs"]
mod text_tests;

#[test]
fn a_trade_or_a_look_clears_why_the_last_words_were_not_said() -> Result {
    const REFUSED: &str = "This message cannot be sent in the current conversation.";
    let status = |app: &App| -> std::result::Result<String, Box<dyn std::error::Error>> {
        let widgets = app.world().resource::<State>().widgets.ok_or("widgets")?;
        let text = app.world().get::<Text>(widgets.status).ok_or("status")?;
        Ok(text.0.clone())
    };
    for look in [false, true] {
        let (host, mut commands, outbox) = fixture()?;
        outbox.bevy_npc_dialogue_supported();
        reply(&outbox, &["Here are my goods."]);
        let mut app = open_trade(host)?;
        let widgets = app.world().resource::<State>().widgets.ok_or("widgets")?;
        // Enter in an empty field: nothing can be said.
        enter(&mut app, widgets.conversation.message);
        app.update();
        app.update();
        assert!(status(&app)?.starts_with(REFUSED));
        assert!(commands.try_recv().is_err());
        let button = app
            .world_mut()
            .query::<(Entity, &Action)>()
            .iter(app.world())
            .find_map(|(entity, action)| {
                let wanted = match action.kind {
                    Kind::Look => look,
                    Kind::Trade => !look,
                    _ => false,
                };
                wanted.then_some(entity)
            })
            .ok_or("button")?;
        app.world_mut().trigger(Activate { entity: button });
        assert!(match commands.try_recv()? {
            PlayCommand::NpcShop(_) => look,
            PlayCommand::NpcTrade(_) => !look,
            _ => false,
        });
        app.update();
        assert!(!status(&app)?.contains(REFUSED));
    }
    Ok(())
}

#[test]
fn retained_reply_boundary_rejects_changed_actor_or_server_context_before_mutating() -> Result {
    let (host, mut commands, outbox) = fixture()?;
    outbox.bevy_npc_dialogue_supported();
    reply(&outbox, &["First {trade} question."]);
    let link = &host.play.as_ref().ok_or("play")?.link;
    let first = link.npc_dialogue_panel();
    reply(&outbox, &["Different {trade} question."]);
    assert!(!link.npc_dialogue_reply(npc(), &first.lines, "trade"));
    let current = link.npc_dialogue_panel();
    assert!(!link.npc_dialogue_reply(
        EntityRef {
            identity: [8; 16],
            generation: 3
        },
        &current.lines,
        "trade"
    ));
    assert!(!link.npc_dialogue_panel().pending);
    assert!(commands.try_recv().is_err());
    assert!(link.npc_dialogue_reply(npc(), &current.lines, "trade"));
    let PlayCommand::NpcTalk(intent) = commands.try_recv()? else {
        return Err("talk".into());
    };
    assert_eq!(intent.npc_actor, npc());
    assert_eq!(intent.text, "trade");
    Ok(())
}

impl crate::window_tests::AldoRepairFixture for crate::play::PlayLink {
    /// Runs both native clicks against the link owned by the wire-backed repair scenario.
    fn click_bevy_aldo_repair(self) -> Result {
        let mut host = HostOwner::new(None)?;
        self.use_shared_frontend();
        let mut view = PlayView::new(TileCoord::new(100, 100), 7, &[])?;
        view.use_shared_frontend();
        host.play = Some(crate::bevy_shell::owner::ActivePlay { view, link: self });
        host.phase = crate::bevy_shell::owner::Phase::Playing;
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            bevy::asset::AssetPlugin::default(),
            source::GlobalUiPlugin,
        ))
        .init_asset::<Image>()
        .init_asset::<Font>()
        .init_resource::<InputFocus>()
        .insert_non_send(host)
        .add_systems(Startup, crate::bevy_shell::ui::setup);
        super::super::super::modal::install(&mut app);
        super::super::super::feature_forms::install(&mut app);
        install(&mut app);
        app.update();

        for label in ["Repair…", "Repair"] {
            let button = app
                .world_mut()
                .query::<(&Text, &ChildOf)>()
                .iter(app.world())
                .find_map(|(caption, parent)| (caption.0 == label).then_some(parent.parent()))
                .ok_or_else(|| format!("native {label} button missing"))?;
            assert_eq!(
                app.world().get::<Node>(button).map(|node| node.display),
                Some(Display::Flex),
                "{label} must be visible",
            );
            app.world_mut().trigger(Activate { entity: button });
            app.update();
        }
        Ok(())
    }
}
