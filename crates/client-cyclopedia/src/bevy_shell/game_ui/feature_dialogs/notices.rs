//! Notifications retain the core expiry/preferences; death follows authoritative vitals.
use super::*;
use crate::bevy_shell::ui::sheet;
use crate::bevy_shell::window_drag::DraggableDialog;
use bevy::{input_focus::tab_navigation::TabGroup, ui_widgets::ScrollArea};
use oteryn_client_ui_bevy as source;

#[derive(Component)]
pub struct DeathOverlay;
#[derive(Component)]
pub struct DeathText;
#[derive(Component)]
pub struct DeathScroll;
#[derive(Component)]
pub struct Banner;
#[derive(Component)]
pub struct NoticeOverlay;
#[derive(Component)]
pub struct NoticeText;
#[derive(Component)]
pub struct CloseNotice(pub u64);

#[path = "death_controls.rs"]
pub mod death_controls;
pub fn install(app: &mut App) {
    app.add_systems(Update, super::guide::project_index.after(project));
    app.add_systems(
        Update,
        (death_controls::auto_reconnect, death_controls::project)
            .chain()
            .after(project),
    );
}

pub fn setup(mut commands: Commands, skins: Res<Skins>) {
    let death = overlay(&mut commands, 175, DeathOverlay);
    let panel = notice_panel(&mut commands, &skins, death, tr!("You are dead"));
    commands.entity(panel).try_insert(death_controls::Panel);
    let text = commands
        .spawn((
            source::text("", source::font(skins.font.clone(), false)),
            DeathText,
            sheet::styled(
                "death_report.text",
                Node {
                    flex_shrink: 0.,
                    ..default()
                },
            ),
        ))
        .try_insert(TextLayout::default())
        .id();
    let scroll = commands
        .spawn((
            ScrollArea,
            DeathScroll,
            sheet::styled(
                "death_report.scroll",
                Node {
                    flex_direction: FlexDirection::Column,
                    overflow: Overflow::scroll_y(),
                    min_height: px(0.),
                    width: percent(100.),
                    ..default()
                },
            ),
        ))
        .id();
    commands.entity(scroll).add_child(text);
    commands.entity(panel).add_child(scroll);
    commands
        .spawn((
            Banner,
            source::text("", source::font(skins.font.clone(), false)),
            sheet::styled(
                "notices.banner",
                Node {
                    position_type: PositionType::Absolute,
                    left: percent(20.),
                    max_width: percent(55.),
                    ..default()
                },
            ),
            GlobalZIndex(30),
        ))
        .try_insert(TextLayout::default());
    let notices = overlay(&mut commands, 170, NoticeOverlay);
    commands
        .entity(notices)
        .try_insert(crate::bevy_shell::ui::window_layout::WindowLayer("notices"));
    let panel = notice_panel(&mut commands, &skins, notices, tr!("Compendium"));
    let scroll = commands
        .spawn((
            ScrollArea,
            sheet::styled(
                "notices.scroll",
                Node {
                    flex_direction: FlexDirection::Column,
                    overflow: Overflow::scroll_y(),
                    min_height: px(0.),
                    width: percent(100.),
                    ..default()
                },
            ),
        ))
        .id();
    let text = commands
        .spawn((
            source::text("", source::font(skins.font.clone(), false)),
            NoticeText,
        ))
        .try_insert(TextLayout::default())
        .id();
    commands.entity(scroll).add_child(text);
    commands.entity(panel).add_child(scroll);
    super::guide::setup(&mut commands, &skins, scroll);
    close_button(&mut commands, &skins, panel, 0);
}
fn overlay<C: Component>(commands: &mut Commands, z: i32, marker: C) -> Entity {
    commands
        .spawn((
            marker,
            GameModal,
            GlobalZIndex(z),
            sheet::styled(
                "notices.overlay",
                Node {
                    position_type: PositionType::Absolute,
                    width: percent(100.),
                    height: percent(100.),
                    justify_content: JustifyContent::Center,
                    align_items: AlignItems::Center,
                    display: Display::None,
                    ..default()
                },
            ),
            sheet::background("notices.overlay"),
        ))
        .id()
}
fn notice_panel(commands: &mut Commands, skins: &Skins, overlay: Entity, title: &str) -> Entity {
    let panel = commands
        .spawn((
            DraggableDialog,
            TabGroup {
                order: 3,
                modal: true,
            },
            crate::bevy_shell::game_ui::dialog::dialog_frame(skins.frame.clone()),
            sheet::styled(
                "notices.window",
                Node {
                    max_width: percent(95.),
                    max_height: percent(94.),
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
            ),
        ))
        .id();
    source::dialog_caption(commands, panel, title, skins.font.clone());
    commands.entity(overlay).add_child(panel);
    panel
}
fn close_button(commands: &mut Commands, skins: &Skins, parent: Entity, generation: u64) -> Entity {
    let button = commands
        .spawn((
            source::button(skins.buttons.clone(), 80.),
            CloseNotice(generation),
        ))
        .observe(close)
        .id();
    let caption = commands
        .spawn(source::button_caption(tr!("Close"), skins.font.clone()))
        .id();
    commands.entity(button).add_child(caption);
    commands.entity(parent).add_child(button);
    button
}
fn close(
    event: On<Activate>,
    buttons: Query<&CloseNotice>,
    owner: NonSend<HostOwner>,
    guard: ModalGuard,
) {
    if !owner
        .play
        .as_ref()
        .is_some_and(|play| play.link.server_modal_active())
        && guard.allows(event.entity)
        && let Ok(button) = buttons.get(event.entity)
        && button.0 == owner.generation()
        && let Some(play) = &owner.play
    {
        play.link.notices_set_open(false);
    }
}
/// Leaves the game. A stalled logout opens the dialog, which offers the local disconnect.
fn leave_play(owner: &mut HostOwner) {
    let Some(play) = &mut owner.play else {
        return;
    };
    if play
        .link
        .stalled_logout(std::time::Instant::now())
        .is_some()
    {
        owner.request_logout_confirmation();
    } else {
        play.view.logout(&play.link);
    }
}
pub fn keyboard(
    mut keys: MessageReader<bevy::input::keyboard::KeyboardInput>,
    mut owner: NonSendMut<HostOwner>,
    guard: ModalGuard,
    overlays: Query<Entity, With<NoticeOverlay>>,
    deaths: Query<Entity, With<DeathOverlay>>,
) {
    if owner
        .play
        .as_ref()
        .is_some_and(|play| play.link.server_modal_active())
    {
        keys.clear();
        return;
    }
    if let Some(play) = &mut owner.play {
        if play.view.death_window_text().is_some() {
            let mut leave = false;
            if deaths.single().is_ok_and(|entity| guard.allows(entity)) {
                for event in keys.read().filter(|event| {
                    event.state == bevy::input::ButtonState::Pressed && !event.repeat
                }) {
                    match event.key_code {
                        KeyCode::Enter | KeyCode::NumpadEnter => {
                            play.view.accept_death(&play.link);
                            break;
                        }
                        KeyCode::Escape => {
                            leave = true;
                            break;
                        }
                        _ => {}
                    }
                }
            }
            keys.clear();
            if leave {
                leave_play(&mut owner);
            }
            return;
        }
        if !overlays.single().is_ok_and(|entity| guard.allows(entity)) {
            keys.clear();
            return;
        }
        if keys.read().any(|event| {
            event.state == bevy::input::ButtonState::Pressed
                && !event.repeat
                && event.key_code == KeyCode::Escape
        }) {
            play.link.notices_set_open(false);
        }
    } else {
        keys.clear();
    }
}
// Bevy injects independent visibility, text and focus projections.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub fn project(
    mut commands: Commands,
    skins: Res<Skins>,
    owner: NonSend<HostOwner>,
    mut death: Query<(Entity, &mut Node), (With<DeathOverlay>, Without<NoticeOverlay>)>,
    mut notice: Query<&mut Node, (With<NoticeOverlay>, Without<DeathOverlay>)>,
    mut death_scroll: Query<&mut ScrollPosition, With<DeathScroll>>,
    mut texts: Query<(&mut Text, Has<DeathText>, Has<Banner>, Has<NoticeText>)>,
    close: Query<(Entity, &CloseNotice, &ChildOf)>,
    mut focus: ResMut<InputFocus>,
    mut previous: Local<(Option<(u64, u64)>, bool)>,
    mut guide: ResMut<super::guide::State>,
) {
    guide.session(owner.generation());
    let (death_id, dead) = owner
        .play
        .as_ref()
        .and_then(|play| {
            let text = play.view.death_window_text()?.to_owned();
            Some(((owner.generation(), play.view.death_sequence()), text))
        })
        .unzip();
    let new_death = death_id.is_some() && death_id != previous.0;
    if new_death {
        for mut offset in &mut death_scroll {
            *offset = ScrollPosition::default();
        }
    }
    let notices = owner
        .play
        .as_ref()
        .map(|p| p.link.notices_panel())
        .filter(|p| p.open);
    let server_modal = owner
        .play
        .as_ref()
        .is_some_and(|p| p.link.server_modal_panel().is_some());
    for (entity, mut node) in &mut death {
        if new_death && !server_modal {
            focus.set(entity, FocusCause::Navigated);
        }
        // The death notice lies above the logout dialog, so an open one takes its place.
        let display = if dead.is_some() && !owner.dialogs.logout_open() {
            Display::Flex
        } else {
            Display::None
        };
        if node.display != display {
            node.display = display;
        }
    }
    for mut node in &mut notice {
        let display = if notices.is_some() {
            Display::Flex
        } else {
            Display::None
        };
        if node.display != display {
            node.display = display;
        }
    }
    for (old_entity, button, parent) in &close {
        let entity = if button.0 != owner.generation() {
            // Replace the action entity so delayed activation cannot target a new session.
            commands.entity(old_entity).despawn();
            close_button(&mut commands, &skins, parent.parent(), owner.generation())
        } else {
            old_entity
        };
        if notices.is_some() && !previous.1 && !server_modal && dead.is_none() {
            focus.set(entity, FocusCause::Navigated);
        }
    }
    if ((previous.0.is_some() && dead.is_none()) || (previous.1 && notices.is_none()))
        && !server_modal
    {
        focus.clear();
    }
    *previous = (death_id, notices.is_some());
    for (mut text, is_death, is_banner, is_notice) in &mut texts {
        let value = if is_death {
            Some(dead.clone().unwrap_or_default())
        } else if is_banner {
            Some(
                owner
                    .play
                    .as_ref()
                    .map(|p| {
                        [
                            p.view.notification_text(false),
                            p.view.notification_text(true),
                        ]
                        .into_iter()
                        .filter(|text| !text.is_empty())
                        .collect::<Vec<_>>()
                        .join("\n")
                    })
                    .unwrap_or_default(),
            )
        } else if is_notice {
            Some(
                notices
                    .as_ref()
                    .map(|panel| {
                        if guide.shows_news() {
                            let title = oteryn_client_ui::localization::tr("News");
                            format!("{title}\n\n{}", owner.news_text())
                        } else {
                            guide.text(panel)
                        }
                    })
                    .unwrap_or_default(),
            )
        } else {
            None
        };
        if let Some(value) = value
            && text.0 != value
        {
            text.0 = value;
        }
    }
}

#[cfg(test)]
#[path = "notices_death_tests.rs"]
mod tests;

#[cfg(test)]
mod server_save_tests {
    use super::*;
    use crate::{
        bevy_shell::{game_ui::GameRegions, owner::ActivePlay, text_messages},
        play::{PlayView, feature_0179_hotkey_equip::view::supported_capabilities, play_channel},
    };
    use oteryn_protocol_oteryn::zones_nologout::{
        CAPABILITY_SERVER_MESSAGE_CATEGORY_V1, ServerMessageCategory, ServerNotification,
        decode_server_message, encode_server_notification,
    };
    use oteryn_session::{AppliedDelta, ServerMessage, ServerSaveCountdown, SessionEvent};

    #[test]
    fn negotiated_server_save_warning_appears_without_opening_notices()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut owner = HostOwner::new(None)?;
        let (link, _commands, outbox) = play_channel();
        let mut view = PlayView::new(oteryn_renderer::TileCoord::new(1, 1), 0, &[])?;
        view.use_shared_frontend();

        let warning = "Server is saving the game in 5 minute(s). Please logout.";
        outbox.push(vec![SessionEvent::ServerSaveCountdown(AppliedDelta {
            server_sequence: 1,
            base_revision: 0,
            new_revision: 1,
            value: ServerSaveCountdown {
                ending_epoch: 3,
                minutes_remaining: 5,
            },
        })]);
        if supported_capabilities([1; 16], None).contains(&CAPABILITY_SERVER_MESSAGE_CATEGORY_V1) {
            let payload = encode_server_notification(&ServerNotification {
                message: ServerMessage::Warning(warning.into()),
                category: ServerMessageCategory::System,
            })
            .map_err(|_| "encode warning")?;
            outbox.push(vec![SessionEvent::ServerMessage(AppliedDelta {
                server_sequence: 2,
                base_revision: 0,
                new_revision: 1,
                value: decode_server_message(&payload).map_err(|_| "decode warning")?,
            })]);
        }
        view.tick(&link).map_err(|_| "tick")?;
        assert!(!link.notices_panel().open);
        assert_eq!(link.notices_panel().save_minutes, Some(5));
        owner.play = Some(ActivePlay { view, link });

        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .insert_non_send(owner)
            .insert_resource(Skins {
                buttons: source::ButtonImages {
                    up: default(),
                    down: default(),
                },
                checked: default(),
                unchecked: default(),
                frame: default(),
                inset: default(),
                font: default(),
            });
        let world = app.world_mut().spawn_empty().id();
        app.insert_resource(GameRegions {
            vitals: world,
            minimap: world,
            equipment: world,
            containers: world,
            battle: world,
            skills: world,
            vip: world,
            analyzers: world,
            chat: world,
            bars: world,
            world,
        });
        text_messages::install(&mut app);
        app.update();

        let mut texts = app.world_mut().query::<(&Text, &TextColor)>();
        assert!(
            texts.iter(app.world()).any(|(text, color)| {
                text.0 == warning && color.0 == Color::srgb_u8(248, 96, 96)
            })
        );
        Ok(())
    }
}

#[cfg(test)]
#[test]
fn lane03_notices_dialog_localizes_heading_and_close() -> Result<(), Box<dyn std::error::Error>> {
    use bevy::ecs::system::RunSystemOnce;

    let mut app = App::new();
    app.insert_resource(Skins {
        buttons: source::ButtonImages {
            up: default(),
            down: default(),
        },
        checked: default(),
        unchecked: default(),
        frame: default(),
        inset: default(),
        font: default(),
    });
    oteryn_client_ui::localization::with_language(
        oteryn_client_ui::localization::Language::Pl,
        || app.world_mut().run_system_once(setup),
    )
    .map_err(|error| format!("notices setup: {error:?}"))?;
    let labels: Vec<_> = app
        .world_mut()
        .query::<&Text>()
        .iter(app.world())
        .map(|text| text.0.as_str())
        .collect();
    assert!(labels.contains(&"Kompendium"));
    assert!(labels.contains(&"Zamknij"));
    Ok(())
}
