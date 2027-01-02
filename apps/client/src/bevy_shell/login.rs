//! Shared connection form. Only the existing native-login owner validates and saves settings.
use crate::bevy_shell::ui::sheet;
use bevy::{picking::hover::Hovered, ui::Pressed, window::PrimaryWindow};
use front_page::{full as layer, png};
#[path = "../launcher/window_chrome.rs"]
mod chrome;
use super::{
    game_ui::{
        GameModal, LoginDialog,
        modal::ModalGuard,
        options::theme::{Drawn, Paint, Role, Theme},
    },
    login_state,
    owner::HostOwner,
    ui::Skins,
};
use crate::native_login::LoginSettings;
use bevy::{
    input_focus::{
        FocusCause, InputFocus,
        tab_navigation::{TabGroup, TabIndex},
    },
    prelude::*,
    text::{EditableText, TextCursorStyle},
    ui::InteractionDisabled,
    ui_widgets::{Activate, TextInput},
};
use oteryn_client_ui_bevy as source;
mod bulletin;
mod front_page;
pub(super) mod help;
mod hero;
mod launcher_wait;
pub(in crate::bevy_shell) use hero::EntryArt;
pub(in crate::bevy_shell) mod masthead;
mod submission;

#[derive(Component)]
pub(super) struct LoginProgress;
/// The developer connection fields, shown only while Advanced is on.
#[derive(Component)]
pub(super) struct AdvancedFields;
/// The modal message box that presents login errors and notices.
#[derive(Component)]
pub(super) struct LoginAlert;
#[derive(Component)]
pub(super) struct AlertTitle;
#[derive(Component)]
pub(super) struct AlertText;
#[derive(Component)]
pub(super) struct LoginField(pub usize);
impl LoginField {
    pub fn id(&self) -> &'static str {
        [
            "login.platform_url",
            "login.gateway_url",
            "login.oauth_client_id",
            "login.world_ref",
            "login.character_id",
            "login.dev_root",
        ]
        .get(self.0)
        .copied()
        .unwrap_or("login.unknown")
    }
}
#[derive(Component, Clone, Copy)]
pub(super) enum LoginControl {
    Submit,
    Register,
    PreviewSelection,
    Cancel,
    CloseHelp,
    Advanced,
    DismissAlert,
    News,
    ForgetDevice,
    ConfirmForget,
    About,
    Survey,
    Support,
    Cookies,
}
impl LoginControl {
    pub fn id(self) -> &'static str {
        match self {
            Self::Register => "login.register",
            Self::PreviewSelection => "login.preview_selection",
            Self::ConfirmForget => "login.confirm_forget",
            Self::News => "login.news",
            Self::ForgetDevice => "login.forget_device",
            Self::About => "login.about",
            Self::Survey => "login.survey",
            Self::Support => "login.support",
            Self::Cookies => "login.cookies",
            Self::Submit => "login.submit",
            Self::Cancel => "login.cancel",
            Self::CloseHelp => "login.help.close",
            Self::Advanced => "login.advanced",
            Self::DismissAlert => "login.alert.ok",
        }
    }
}

pub(super) fn install(app: &mut App) {
    bulletin::install(app);
    front_page::install(app);
    hero::install(app);
    app.add_systems(Update, help::hover)
        .add_observer(help::outside);
    launcher_wait::install(app);
    super::ui::window_layout::install(app);
    app.add_systems(Update, super::ui::project_art).add_systems(
        PostUpdate,
        submission::finish.after(bevy::text::EditableTextSystems),
    );
}

pub(super) fn setup(
    mut commands: Commands,
    skins: Res<Skins>,
    mut images: ResMut<Assets<Image>>,
    mut fonts: ResMut<Assets<Font>>,
    launcher: Option<Res<super::LauncherLogin>>,
    owner: Option<NonSend<HostOwner>>,
) -> Result {
    let modal = commands
        .spawn((
            LoginDialog,
            GameModal,
            GlobalZIndex(150),
            sheet::styled(
                "login.overlay",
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
            Paint(Role::LoginBackdrop),
            TabGroup {
                order: 2,
                modal: true,
            },
        ))
        .id();
    let entry = if launcher.is_some() {
        // The shared fonts and artwork also belong to the subsequent realm and character screens.
        commands
            .spawn((
                sheet::styled(
                    "login.hidden",
                    Node {
                        display: Display::None,
                        ..default()
                    },
                ),
                ChildOf(modal),
            ))
            .id()
    } else {
        modal
    };
    let page = front_page::spawn(&mut commands, entry, &mut images, &mut fonts)?;

    let panel = page.panel;
    bulletin::setup(&mut commands, &page.sans);
    help::menu(&mut commands, &page);
    commands.entity(page.menu_button).observe(hero::quick::help);
    let advanced = commands
        .spawn((
            AdvancedFields,
            sheet::styled(
                "login.advanced_fields",
                Node {
                    flex_direction: FlexDirection::Column,
                    display: Display::None,
                    ..default()
                },
            ),
        ))
        .id();
    let body = if launcher.is_none() {
        help::connection(&mut commands, modal, advanced, &page.sans)
    } else {
        advanced
    };
    for (index, (label, _)) in crate::native_login::FIELDS.iter().enumerate() {
        let label = commands
            .spawn(front_page::label(
                match *label {
                    "Platform URL" => "Adres platformy",
                    "Gateway URL" => "Adres bramy gry",
                    "OAuth client ID" => "Identyfikator klienta OAuth",
                    "World reference (optional)" => "Świat (opcjonalnie)",
                    "Character UUIDv7 (optional preselect)" => "UUIDv7 postaci (opcjonalnie)",
                    "Trust certificate path (PEM / DER)" => "Ścieżka certyfikatu (PEM / DER)",
                    other => other,
                },
                &page.sans,
                13.,
                Role::LoginFieldLabel,
            ))
            .id();
        // Bevy's text/image intrinsic-size writers must not own the same node.
        // Keep the source chrome on its own parent; the child owns editing/rendering.
        let frame = commands
            .spawn((
                source::frame(skins.inset.clone(), [1.; 4]),
                sheet::styled(
                    "login.field.frame",
                    Node {
                        width: percent(100.),
                        ..default()
                    },
                ),
            ))
            .id();
        let input = commands
            .spawn((
                LoginField(index),
                TextInput,
                EditableText {
                    max_characters: Some(4096),
                    ..EditableText::default()
                },
                source::font(skins.font.clone(), false),
                TextColor(source::TEXT_COLOR),
                TextLayout::no_wrap(),
                TextCursorStyle::default(),
                TabIndex(index as i32),
                sheet::styled(
                    "login.field",
                    Node {
                        width: percent(100.),
                        ..default()
                    },
                ),
            ))
            .id();
        commands.entity(frame).add_child(input);
        commands.entity(body).add_children(&[label, frame]);
    }
    if launcher.is_none() {
        help::button(
            &mut commands,
            body,
            &page.sans,
            LoginControl::Advanced,
            "Wróć",
            false,
        );
    }
    let footer = commands
        .spawn(sheet::styled(
            "login.footer",
            Node {
                width: percent(100.),
                align_items: AlignItems::FlexStart,
                flex_direction: FlexDirection::Column,
                ..default()
            },
        ))
        .id();
    if launcher.is_none() {
        hero::actions(&mut commands, &page, footer, &mut images)?;
    }
    let progress = commands
        .spawn((
            LoginProgress,
            sheet::styled(
                "login.progress",
                Node {
                    display: Display::None,
                    ..default()
                },
            ),
            front_page::label("", &page.sans, 13., Role::LoginNote),
        ))
        .id();
    commands.entity(panel).add_children(&[footer, progress]);
    if launcher.is_none() {
        help::button(
            &mut commands,
            panel,
            &page.sans,
            LoginControl::Cancel,
            "Anuluj logowanie",
            false,
        );
    }

    if launcher.is_some() {
        launcher_wait::setup(
            &mut commands,
            modal,
            advanced,
            &page.sans,
            page.mark,
            owner.is_some_and(|owner| owner.login.launcher_needs_configuration),
        );
    }
    let alert = commands
        .spawn((
            LoginAlert,
            GameModal,
            GlobalZIndex(160),
            sheet::styled(
                "login.alert.overlay",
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
        ))
        .id();
    help::alert(&mut commands, alert, &page.sans);
    Ok(())
}
mod interaction;
pub(super) use interaction::keyboard;
use interaction::{activate, read_fields};

type DialogNodes<'w, 's> = Query<
    'w,
    's,
    (&'static mut Node, Has<LoginDialog>, Has<LoginAlert>),
    Or<(With<LoginDialog>, With<LoginAlert>, With<AdvancedFields>)>,
>;

// These ECS queries are independent widget projections and focus state.
#[allow(clippy::too_many_arguments)]
pub(super) fn project(
    mut commands: Commands,
    mut owner: NonSendMut<HostOwner>,
    mut dialogs: DialogNodes,
    mut fields: Query<(Entity, &LoginField, &mut EditableText)>,
    mut texts: Query<&mut Text, Without<LoginProgress>>,
    mut progress_text: Query<(Entity, &mut Text), With<LoginProgress>>,
    alert_text: Query<Entity, With<AlertText>>,
    alert_title: Query<&Children, With<AlertTitle>>,
    controls: Query<(Entity, &LoginControl)>,
    mut focus: ResMut<InputFocus>,
    mut revision: Local<Option<u64>>,
    mut shown: Local<bool>,
    launcher: Option<Res<super::LauncherLogin>>,
) {
    let visible = owner.login_dialog_visible()
        && owner.selection.pending().is_none()
        && owner.selection.topology_pending().is_none();
    if *shown && !visible && focus.get().is_some_and(|entity| fields.get(entity).is_ok()) {
        focus.clear();
    }
    *shown = visible;
    let pending = owner.login.form.pending();
    if launcher.is_some() && (pending || owner.login.save_pending()) {
        owner.login.launcher_needs_configuration = false;
        owner.login.advanced = false;
    }
    let progress = if visible && owner.login.form.show_status() {
        owner.login.form.message()
    } else {
        ""
    };
    for (entity, mut text) in &mut progress_text {
        if text.0 != progress {
            text.0 = progress.to_owned();
            let display = if progress.is_empty() {
                Display::None
            } else {
                Display::Flex
            };
            commands
                .entity(entity)
                .entry::<Node>()
                .and_modify(move |mut node| node.display = display);
        }
    }
    let alert = owner.login.form.alert();
    for (mut node, dialog, alert_box) in &mut dialogs {
        let shown = if dialog {
            visible
        } else if alert_box {
            visible && alert.is_some() && launcher.is_none()
        } else {
            owner.login.advanced
        };
        let display = if shown { Display::Flex } else { Display::None };
        if node.display != display {
            node.display = display;
        }
    }
    if let Some((title, message)) = alert {
        let titles = alert_title.iter().flat_map(|children| children.iter());
        let entries = titles
            .map(|entity| (entity, title))
            .chain(alert_text.iter().map(|entity| (entity, message)));
        for (entity, next) in entries {
            if let Ok(mut text) = texts.get_mut(entity)
                && text.0 != next
            {
                text.0 = next.to_owned();
            }
        }
    }
    if visible && *revision != Some(owner.login.revision) {
        for (entity, field, mut text) in &mut fields {
            if let Some(value) = owner.login.form.settings.values().get(field.0) {
                // Replacing EditableText would discard the font styles already synced by Bevy.
                text.pending_edits.clear();
                text.pending_paste = None;
                text.editor_mut().set_text(value);
                text.queue_edit(bevy::text::TextEdit::TextEnd(false));
                text.max_characters = Some(4096);
            }
            if field.0 == 0 && owner.login.advanced {
                focus.set(entity, FocusCause::Navigated);
            }
        }
        if !owner.login.advanced
            && !owner.login.launcher_needs_configuration
            && (launcher.is_none() || (!pending && !owner.login.save_pending()))
            && let Some((submit, _)) = controls
                .iter()
                .find(|(_, control)| matches!(control, LoginControl::Submit))
        {
            focus.set(submit, FocusCause::Navigated);
        }
        *revision = Some(owner.login.revision);
    }
    for (entity, _, _) in &fields {
        if pending {
            commands.entity(entity).insert(InteractionDisabled);
        } else {
            commands.entity(entity).remove::<InteractionDisabled>();
        }
    }
    for (entity, control) in &controls {
        if launcher.is_none() && matches!(control, LoginControl::Cancel) {
            let display = if pending {
                Display::Flex
            } else {
                Display::None
            };
            commands
                .entity(entity)
                .entry::<Node>()
                .and_modify(move |mut n| {
                    if n.display != display {
                        n.display = display;
                    }
                });
        }
        if matches!(control, LoginControl::ConfirmForget) {
            let display = if alert.is_some_and(|(title, _)| title == help::FORGET) {
                Display::Flex
            } else {
                Display::None
            };
            commands
                .entity(entity)
                .entry::<Node>()
                .and_modify(move |mut n| {
                    if n.display != display {
                        n.display = display;
                    }
                });
        }
        if (matches!(control, LoginControl::Submit) && !owner.login.form.can_submit())
            || (matches!(control, LoginControl::PreviewSelection) && pending)
        {
            commands.entity(entity).insert(InteractionDisabled);
        } else {
            commands.entity(entity).remove::<InteractionDisabled>();
        }
    }
    // Keep edits in the existing form even when an action is dispatched by keyboard next frame.
    if visible && !pending {
        let mut values = owner.login.form.settings.values().map(str::to_owned);
        for (_, field, text) in &fields {
            if let Some(value) = values.get_mut(field.0) {
                *value = text.value().to_string();
            }
        }
        owner.login.form.settings = LoginSettings::from_values(values);
        owner.login.record_edits();
    }
}

#[cfg(test)]
mod tests;

#[derive(Component)]
struct EntryChrome;

pub(super) fn install_chrome(app: &mut App) {
    chrome::install(app);
    app.add_systems(Startup, setup_chrome)
        .add_systems(Update, project_chrome);
}

fn setup_chrome(mut commands: Commands, mut images: ResMut<Assets<Image>>) -> Result {
    let root = commands
        .spawn((
            EntryChrome,
            sheet::styled("entry.chrome", layer()),
            Pickable::IGNORE,
            GlobalZIndex(201),
        ))
        .id();
    let mast = commands
        .spawn((
            sheet::styled(
                "entry.controls",
                Node {
                    position_type: PositionType::Absolute,
                    align_items: AlignItems::Center,
                    ..default()
                },
            ),
            ChildOf(root),
        ))
        .id();
    chrome::spawn(&mut commands, root, mast, &mut images)
}

fn project_chrome(
    owner: NonSend<HostOwner>,
    mut window: Single<&mut Window, With<PrimaryWindow>>,
    mut root: Single<&mut Node, With<EntryChrome>>,
    launcher: Option<Res<super::LauncherLogin>>,
) {
    let entry = owner.selection.pending().is_some() || (owner.login.visible && launcher.is_none());
    let display = if entry { Display::Flex } else { Display::None };
    if root.display != display {
        root.display = display;
    }
    if window.decorations == entry {
        window.decorations = !entry;
    }
}
