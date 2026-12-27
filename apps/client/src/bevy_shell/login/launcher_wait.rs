//! Compact account handoff after Play in the launcher. Admission owns every status and outcome.
use super::{front_page::label, *};

#[derive(Component)]
struct Status;
#[derive(Component)]
struct Retry;
#[derive(Component)]
struct RetryCaption;
#[derive(Component)]
struct SetupAction;
#[derive(Component)]
struct Panorama;

pub(super) fn install(app: &mut App) {
    app.add_systems(
        Update,
        (project, panorama).run_if(resource_exists::<super::super::LauncherLogin>),
    );
}

pub(super) fn setup(
    commands: &mut Commands,
    modal: Entity,
    advanced: Entity,
    sans: &Handle<Font>,
    mark: ImageNode,
    configure: bool,
) {
    commands.spawn((
        Panorama,
        ImageNode::default(),
        front_page::full(),
        Pickable::IGNORE,
        ChildOf(modal),
    ));
    commands.spawn((
        front_page::full(),
        BackgroundColor(Color::srgba_u8(11, 24, 19, 170)),
        Pickable::IGNORE,
        ChildOf(modal),
    ));
    let card = commands
        .spawn((
            Name::new("login.launcher_wait"),
            bevy::ui_widgets::ScrollArea,
            Node {
                width: px(520.),
                max_width: percent(94.),
                max_height: percent(92.),
                padding: UiRect::axes(px(24.), px(22.)),
                border: UiRect::all(px(1.)),
                flex_direction: FlexDirection::Column,
                row_gap: px(14.),
                overflow: Overflow::scroll_y(),
                ..default()
            },
            BorderColor::all(Color::srgb_u8(115, 105, 78)),
            BackgroundColor(Color::srgba_u8(22, 36, 28, 246)),
            ChildOf(modal),
        ))
        .id();
    commands.spawn((
        mark,
        Node {
            width: px(120.),
            height: px(120. * 236. / 720.),
            flex_shrink: 0.,
            ..default()
        },
        Pickable::IGNORE,
        ChildOf(card),
    ));
    commands.spawn((
        label(
            "Logowanie do Oteryn",
            sans,
            23.,
            Color::srgb_u8(248, 236, 208),
        ),
        ChildOf(card),
    ));
    commands.spawn((
        Status,
        label("", sans, 14., Color::srgb_u8(214, 219, 205)),
        ChildOf(card),
    ));
    commands.entity(card).add_child(advanced);
    let actions = commands
        .spawn((
            Node {
                column_gap: px(10.),
                flex_wrap: FlexWrap::Wrap,
                row_gap: px(6.),
                ..default()
            },
            ChildOf(card),
        ))
        .id();
    for (control, caption) in [
        (
            LoginControl::Submit,
            if configure {
                "Zapisz i zaloguj się"
            } else {
                "Ponów logowanie"
            },
        ),
        (LoginControl::PreviewSelection, "Podgląd światów i postaci"),
        (LoginControl::Advanced, "Ustawienia połączenia"),
        (LoginControl::Cancel, "Anuluj"),
    ] {
        let retry = matches!(control, LoginControl::Submit);
        let setup = matches!(
            control,
            LoginControl::PreviewSelection | LoginControl::Advanced
        );
        if setup && !configure {
            continue;
        }
        let primary = retry || matches!(control, LoginControl::PreviewSelection);
        let mut button = commands.spawn((
            bevy::ui_widgets::Button,
            control,
            TabIndex(if retry { 0 } else { 1 }),
            Node {
                display: if retry { Display::None } else { Display::Flex },
                min_height: px(34.),
                padding: UiRect::horizontal(px(13.)),
                border: UiRect::all(px(1.)),
                align_items: AlignItems::Center,
                ..default()
            },
            BorderColor::all(Color::srgb_u8(148, 130, 86)),
            BackgroundColor(if primary {
                Color::srgb_u8(210, 179, 121)
            } else {
                Color::srgb_u8(34, 46, 38)
            }),
            ChildOf(actions),
        ));
        if retry {
            button.insert(Retry);
        }
        if setup {
            button.insert(SetupAction);
        }
        let entity = button.observe(activate).id();
        let mut text = commands.spawn((
            label(
                caption,
                sans,
                13.,
                if primary {
                    Color::srgb_u8(41, 36, 23)
                } else {
                    Color::srgb_u8(234, 226, 204)
                },
            ),
            ChildOf(entity),
        ));
        if retry {
            text.insert(RetryCaption);
        }
    }
}

fn project(
    owner: NonSend<HostOwner>,
    mut status: Query<&mut Text, With<Status>>,
    mut retry: Query<&mut Node, With<Retry>>,
    mut tools: Query<&mut Node, (With<SetupAction>, Without<Retry>)>,
    mut caption: Query<&mut Text, (With<RetryCaption>, Without<Status>)>,
) {
    if !owner.login.visible || owner.selection.pending().is_some() {
        return;
    }
    let form = &owner.login.form;
    let configure = owner.login.launcher_needs_configuration;
    let message = if configure && !owner.login.advanced {
        "Ta instalacja nie ma skonfigurowanego serwera logowania."
    } else if owner.login.save_pending() {
        "Zapisywanie ustawień połączenia…"
    } else {
        form.alert()
            .map_or_else(|| form.message(), |(_, message)| message)
    };
    for mut text in &mut status {
        if text.0 != message {
            text.0 = message.into();
        }
    }
    for mut node in &mut tools {
        let display = if configure && !form.pending() && !owner.login.save_pending() {
            Display::Flex
        } else {
            Display::None
        };
        if node.display != display {
            node.display = display;
        }
    }
    for mut text in &mut caption {
        let title = if configure {
            "Zapisz i zaloguj się"
        } else {
            "Ponów logowanie"
        };
        if text.0 != title {
            text.0 = title.into();
        }
    }
    let display =
        if form.can_submit() && !owner.login.save_pending() && (!configure || owner.login.advanced)
        {
            Display::Flex
        } else {
            Display::None
        };
    for mut node in &mut retry {
        if node.display != display {
            node.display = display;
        }
    }
}

fn panorama(
    art: Option<Res<EntryArt>>,
    window: Query<&Window, With<bevy::window::PrimaryWindow>>,
    mut panoramas: Query<&mut ImageNode, With<Panorama>>,
) {
    let (Some(art), Ok(window)) = (art, window.single()) else {
        return;
    };
    let viewport = Vec2::new(window.width().max(1.), window.height().max(1.));
    let source = Vec2::new(1672., 941.);
    let crop = viewport * (source.x / viewport.x).min(source.y / viewport.y);
    let start = (source - crop) * Vec2::new(0.5, 0.53);
    let rect = Some(Rect::from_corners(start, start + crop));
    for mut image in &mut panoramas {
        if image.image != art.brook || image.rect != rect {
            image.image = art.brook.clone();
            image.image_mode = bevy::ui::widget::NodeImageMode::Stretch;
            image.rect = rect;
        }
    }
}

pub(super) fn cancel(owner: &mut HostOwner, commands: &mut Commands) {
    owner.cancel_login();
    owner.close();
    commands.write_message(AppExit::Success);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn launcher_handoff_waits_for_real_result_and_only_then_allows_a_retry()
    -> std::result::Result<(), Box<dyn std::error::Error>> {
        let mut owner = HostOwner::new(None)?;
        owner.request_login();
        owner.login.form.settings.platform_url = "http://127.0.0.1".into();
        owner.login.form.settings.gateway_url = "http://127.0.0.1".into();
        owner.login.form.settings.oauth_client_id = "native-test".into();
        owner.login.form.submit()?;
        let mut app = App::new();
        app.insert_non_send(owner).add_systems(Update, project);
        let status = app.world_mut().spawn((Status, Text::default())).id();
        let retry = app.world_mut().spawn((Retry, Node::default())).id();
        for pending in [true, false] {
            if !pending {
                app.world_mut()
                    .non_send_mut::<HostOwner>()
                    .login
                    .form
                    .finish(Err(crate::GameplayEntryError::NativeProtocolUnavailable));
            }
            app.update();
            let form = &app.world().non_send::<HostOwner>().login.form;
            assert_eq!(
                app.world().get::<Text>(status).ok_or("status")?.0,
                form.message()
            );
            assert_eq!(
                app.world().get::<Node>(retry).ok_or("retry")?.display,
                if pending {
                    Display::None
                } else {
                    Display::Flex
                }
            );
        }
        Ok(())
    }
}
