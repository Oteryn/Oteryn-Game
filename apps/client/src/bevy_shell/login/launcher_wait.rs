//! Compact account handoff after Play in the launcher. Admission owns every status and outcome.
use super::{front_page::label, *};
use crate::bevy_shell::ui::sheet;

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
        sheet::styled("login.launcher.scene", front_page::full()),
        Pickable::IGNORE,
        ChildOf(modal),
    ));
    commands.spawn((
        sheet::styled("login.launcher.shade", front_page::full()),
        Paint(Role::LauncherShade),
        Pickable::IGNORE,
        ChildOf(modal),
    ));
    let card = commands
        .spawn((
            bevy::ui_widgets::ScrollArea,
            sheet::styled(
                "login.launcher_wait",
                Node {
                    max_width: percent(94.),
                    max_height: percent(92.),
                    flex_direction: FlexDirection::Column,
                    overflow: Overflow::scroll_y(),
                    ..default()
                },
            ),
            Paint(Role::LauncherCard),
            ChildOf(modal),
        ))
        .id();
    commands.spawn((
        mark,
        sheet::styled(
            "login.launcher.mark",
            Node {
                height: px(120. * 236. / 720.),
                flex_shrink: 0.,
                ..default()
            },
        ),
        Pickable::IGNORE,
        ChildOf(card),
    ));
    commands.spawn((
        label("Logowanie do Oteryn", sans, 23., Role::LauncherTitle),
        ChildOf(card),
    ));
    commands.spawn((
        Status,
        label("", sans, 14., Role::LauncherCard),
        ChildOf(card),
    ));
    commands.entity(card).add_child(advanced);
    let actions = commands
        .spawn((
            sheet::styled(
                "login.launcher.actions",
                Node {
                    flex_wrap: FlexWrap::Wrap,
                    ..default()
                },
            ),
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
        let role = if retry || matches!(control, LoginControl::PreviewSelection) {
            Role::LauncherPrimary
        } else {
            Role::LauncherButton
        };
        let mut button = commands.spawn((
            bevy::ui_widgets::Button,
            control,
            TabIndex(if retry { 0 } else { 1 }),
            sheet::styled(
                "login.launcher.button",
                Node {
                    display: if retry { Display::None } else { Display::Flex },
                    align_items: AlignItems::Center,
                    ..default()
                },
            ),
            Paint(role),
            ChildOf(actions),
        ));
        if retry {
            button.insert(Retry);
        }
        if setup {
            button.insert(SetupAction);
        }
        let entity = button.observe(activate).id();
        let mut text = commands.spawn((label(caption, sans, 13., role), ChildOf(entity)));
        if retry {
            text.insert(RetryCaption);
        }
    }
}

type SetupTools<'w, 's> =
    Query<'w, 's, (&'static mut Node, &'static LoginControl), (With<SetupAction>, Without<Retry>)>;

fn project(
    owner: NonSend<HostOwner>,
    mut status: Query<&mut Text, With<Status>>,
    mut retry: Query<&mut Node, With<Retry>>,
    mut tools: SetupTools,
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
    for (mut node, control) in &mut tools {
        // A failed attempt can need other settings, so they stay reachable between attempts.
        let offered = configure || matches!(control, LoginControl::Advanced);
        let display = if offered && !form.pending() && !owner.login.save_pending() {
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

    #[test]
    fn a_failed_configured_launcher_login_offers_the_connection_settings()
    -> std::result::Result<(), Box<dyn std::error::Error>> {
        let mut owner = HostOwner::new(None)?;
        owner.request_login();
        owner.login.form.settings.platform_url = "http://127.0.0.1".into();
        owner.login.form.settings.gateway_url = "http://127.0.0.1".into();
        owner.login.form.settings.oauth_client_id = "native-test".into();
        owner.login.form.settings.dev_root = "missing.pem".into();
        owner.login.form.submit()?;
        let mut app = App::new();
        app.insert_non_send(owner).add_systems(Update, project);
        let modal = app.world_mut().spawn_empty().id();
        let advanced = app.world_mut().spawn_empty().id();
        let mut commands = app.world_mut().commands();
        setup(
            &mut commands,
            modal,
            advanced,
            &Handle::default(),
            ImageNode::default(),
            false,
        );
        app.world_mut().flush();
        for pending in [true, false] {
            if !pending {
                app.world_mut()
                    .non_send_mut::<HostOwner>()
                    .login
                    .form
                    .finish(Err(crate::GameplayEntryError::InvalidConfiguration));
            }
            app.update();
            let mut buttons = app.world_mut().query::<(&LoginControl, &Node)>();
            for (wanted, offered) in [
                ("login.advanced", !pending),
                ("login.submit", !pending),
                ("login.preview_selection", false),
            ] {
                let shown = buttons
                    .iter(app.world())
                    .find(|(control, _)| control.id() == wanted)
                    .ok_or(wanted)?
                    .1
                    .display
                    == Display::Flex;
                assert_eq!(shown, offered, "{wanted}");
            }
        }
        Ok(())
    }
}
