//! Login dialog input: field reads, button activation and keyboard.
use super::*;

pub(super) fn read_fields(
    owner: &mut HostOwner,
    fields: &Query<(Entity, &LoginField, &EditableText)>,
) {
    if owner.login.form.can_submit() {
        let mut values = owner.login.form.settings.values().map(str::to_owned);
        for (_, field, input) in fields {
            if let Some(value) = values.get_mut(field.0) {
                *value = input.value().to_string();
            }
        }
        owner.login.form.settings = LoginSettings::from_values(values);
        owner.login.record_edits();
    }
}

#[allow(clippy::too_many_arguments)] // One observer routes every login control behind the modal guard.
pub(super) fn activate(
    event: On<Activate>,
    controls: Query<&LoginControl>,
    guard: ModalGuard,
    fields: Query<(Entity, &LoginField, &EditableText)>,
    mut owner: NonSendMut<HostOwner>,
    launcher: Option<Res<super::super::LauncherLogin>>,
    menus: Query<(Entity, &Node), With<help::HelpMenu>>,
    mut commands: Commands,
) {
    if !guard.allows(event.entity) || !owner.login.visible || owner.selection.pending().is_some() {
        return;
    }
    if let Ok(control) = controls.get(event.entity) {
        help::dismiss(&mut commands, &menus);
        match control {
            LoginControl::DismissAlert => owner.login.form.dismiss_alert(),
            LoginControl::Advanced => {
                owner.login.advanced = !owner.login.advanced;
            }
            LoginControl::News => owner.login.bulletin.visible = true,
            LoginControl::ForgetDevice => owner.login.form.inform(
                help::FORGET,
                "Przy następnym logowaniu trzeba będzie ponownie potwierdzić konto.".into(),
            ),
            LoginControl::ConfirmForget => {
                if !owner
                    .login
                    .form
                    .alert()
                    .is_some_and(|(title, _)| title == help::FORGET)
                {
                    return;
                }
                owner.login.form.dismiss_alert();
                owner.login.pending_submit = None;
                read_fields(&mut owner, &fields);
                owner.sign_out_device();
            }
            LoginControl::About => owner
                .login
                .form
                .inform("About", crate::about::about_text().replace("\r\n", "\n")),
            // The optional questionnaire reviews its answer and asks for consent in OS dialogs.
            #[cfg(windows)]
            LoginControl::Survey => crate::about::run_survey(),
            #[cfg(not(windows))]
            LoginControl::Survey => owner.login.form.inform(
                "Survey",
                "The optional survey is offered by the Windows client.".into(),
            ),
            LoginControl::Register | LoginControl::Support | LoginControl::Cookies => {
                read_fields(&mut owner, &fields);
                let destination = match control {
                    LoginControl::Register => crate::web_links::WebLink::Register,
                    LoginControl::Support => crate::web_links::WebLink::SupportTickets,
                    _ => crate::web_links::WebLink::CookiePolicy,
                };
                owner.open_web_link(destination);
            }
            LoginControl::PreviewSelection => {
                if !owner.login.form.pending() {
                    crate::bevy_shell::preview_selection::open(&mut owner);
                }
            }
            LoginControl::Submit => {
                submission::request(&mut owner, &fields);
            }
            LoginControl::Cancel if launcher.is_some() => {
                launcher_wait::cancel(&mut owner, &mut commands)
            }
            LoginControl::Cancel if owner.login.form.pending() => {
                owner.login.pending_submit = None;
                owner.cancel_login();
            }
            LoginControl::CloseHelp | LoginControl::Cancel => {}
        }
    }
}

// Bevy independently injects focus, modal fences, host state and the launcher exit command.
#[allow(clippy::too_many_arguments)]
pub(in crate::bevy_shell) fn keyboard(
    mut keys: MessageReader<bevy::input::keyboard::KeyboardInput>,
    fields: Query<(Entity, &LoginField, &EditableText)>,
    focus: Res<InputFocus>,
    dialogs: Query<Entity, With<LoginDialog>>,
    alerts: Query<Entity, With<LoginAlert>>,
    guard: ModalGuard,
    mut owner: NonSendMut<HostOwner>,
    launcher: Option<Res<super::super::LauncherLogin>>,
    menus: Query<(Entity, &Node), With<help::HelpMenu>>,
    mut commands: Commands,
) {
    if !owner.login.visible || owner.selection.pending().is_some() {
        keys.clear();
        return;
    }
    if launcher.is_none()
        && owner.login.form.alert().is_some()
        && alerts.iter().any(|entity| guard.allows(entity))
    {
        for key in keys.read() {
            if key.state == bevy::input::ButtonState::Pressed
                && !key.repeat
                && matches!(
                    key.key_code,
                    KeyCode::Escape | KeyCode::Enter | KeyCode::NumpadEnter
                )
            {
                owner.login.form.dismiss_alert();
            }
        }
        return;
    }
    if !dialogs.iter().any(|entity| guard.allows(entity)) {
        keys.clear();
        return;
    }
    for key in keys.read() {
        if key.state != bevy::input::ButtonState::Pressed || key.repeat {
            continue;
        }
        match key.key_code {
            KeyCode::Escape if launcher.is_some() => {
                launcher_wait::cancel(&mut owner, &mut commands)
            }
            KeyCode::Escape => {
                if help::dismiss(&mut commands, &menus) {
                    continue;
                }
                if owner.login.advanced {
                    owner.login.advanced = false;
                    continue;
                }
                if owner.login.form.pending() || owner.login.save_pending() {
                    owner.login.pending_submit = None;
                    owner.cancel_login();
                }
            }
            KeyCode::Enter | KeyCode::NumpadEnter
                if focus.get().is_some_and(|entity| fields.get(entity).is_ok()) =>
            {
                submission::request(&mut owner, &fields);
            }
            _ => {}
        }
    }
}
