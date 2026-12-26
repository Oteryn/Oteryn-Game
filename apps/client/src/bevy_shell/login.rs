//! Shared connection form. Only the existing native-login owner validates and saves settings.
use super::{
    game_ui::{GameModal, modal::ModalGuard},
    owner::HostOwner,
    ui::Skins,
};
use crate::native_login::{LoginForm, LoginSettings};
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
use std::path::PathBuf;
mod bulletin;
mod persistence;
mod submission;

pub(super) struct LoginState {
    pub form: LoginForm,
    pub bulletin: bulletin::State,
    pub visible: bool,
    /// Shows the developer connection fields; off by default.
    pub advanced: bool,
    pub revision: u64,
    path: Option<PathBuf>,
    shown_settings: LoginSettings,
    edited_fields: [bool; 6],
    env_fallback: [bool; 6],
    pending_submit: Option<submission::Pending>,
    saving: Option<persistence::PendingSave>,
}
impl Default for LoginState {
    fn default() -> Self {
        Self {
            form: LoginForm::new(LoginSettings::default()),
            bulletin: Default::default(),
            visible: false,
            advanced: false,
            revision: 0,
            path: None,
            shown_settings: LoginSettings::default(),
            edited_fields: [false; 6],
            env_fallback: [false; 6],
            pending_submit: None,
            saving: None,
        }
    }
}
impl LoginState {
    pub fn load(&mut self, path: Option<PathBuf>, lookup: impl Fn(&str) -> Option<String>) {
        let loaded = path
            .as_ref()
            .map_or_else(|| Ok(LoginSettings::default()), |p| LoginSettings::load(p));
        let error = loaded.as_ref().err().cloned();
        (self.shown_settings, self.env_fallback) =
            loaded.unwrap_or_default().with_env_fields(lookup);
        self.form = LoginForm::new(self.shown_settings.clone());
        self.edited_fields.fill(false);
        if let Some(error) = error {
            self.form.feedback(error);
        }
        self.path = path;
        self.revision = self.revision.saturating_add(1);
    }
    /// A client without a saved or supplied server signs in to the test server.
    pub(super) fn use_test_server_when_unconfigured(&mut self) {
        // A file that could not be read keeps its error, and is never replaced by defaults.
        if self.form.settings != LoginSettings::default() || self.form.alert().is_some() {
            return;
        }
        if let Some(settings) = LoginSettings::test_server() {
            self.shown_settings = settings.clone();
            self.form.settings = settings;
            self.revision = self.revision.saturating_add(1);
        }
    }
    fn record_edits(&mut self) {
        // Once edited, a field belongs to this form until reload, even after a revert or failed save.
        for ((edited, shown), current) in self
            .edited_fields
            .iter_mut()
            .zip(self.shown_settings.values())
            .zip(self.form.settings.values())
        {
            *edited |= shown != current;
        }
    }

    pub fn show(&mut self) {
        self.visible = true;
        self.revision = self.revision.saturating_add(1);
    }
}
#[derive(Component)]
pub(super) struct LoginDialog;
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
    Cancel,
    Advanced,
    DismissAlert,
    News,
    ForgetDevice,
    About,
    Survey,
    Support,
    Cookies,
}
impl LoginControl {
    pub fn id(self) -> &'static str {
        match self {
            Self::News => "login.news",
            Self::ForgetDevice => "login.forget_device",
            Self::About => "login.about",
            Self::Survey => "login.survey",
            Self::Support => "login.support",
            Self::Cookies => "login.cookies",
            Self::Submit => "login.submit",
            Self::Cancel => "login.cancel",
            Self::Advanced => "login.advanced",
            Self::DismissAlert => "login.alert.ok",
        }
    }
}

pub(super) fn install(app: &mut App) {
    bulletin::install(app);
    super::ui::window_layout::install(app);
    app.add_systems(Update, super::ui::project_art).add_systems(
        PostUpdate,
        submission::finish.after(bevy::text::EditableTextSystems),
    );
}

fn control_button(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    control: LoginControl,
    caption: &str,
    width: f32,
) -> Entity {
    let button = commands
        .spawn((source::button(skins.buttons.clone(), width), control))
        .observe(activate)
        .id();
    let text = commands
        .spawn(source::button_caption(caption, skins.font.clone()))
        .id();
    commands.entity(button).add_child(text);
    commands.entity(parent).add_child(button);
    button
}

pub(super) fn setup(mut commands: Commands, skins: Res<Skins>) {
    bulletin::setup(&mut commands, &skins);
    let modal = commands
        .spawn((
            LoginDialog,
            GameModal,
            GlobalZIndex(150),
            Node {
                position_type: PositionType::Absolute,
                width: percent(100.),
                height: percent(100.),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                display: Display::None,
                ..default()
            },
            BackgroundColor(Color::srgba(0., 0., 0., 0.65)),
        ))
        .id();
    // Entry-screen art fills the screen behind the login window; the scrim stays without it.
    let background = commands
        .spawn((
            super::ui::ArtSlot::LoginBackground,
            Name::new("login.background"),
            Node {
                position_type: PositionType::Absolute,
                width: percent(100.),
                height: percent(100.),
                ..default()
            },
            bevy::picking::Pickable::IGNORE,
        ))
        .id();
    // Tibia Global's entry top bar (1028x33) carries the secondary account actions.
    let top_bar = commands
        .spawn((
            Name::new("login.top_bar"),
            Node {
                position_type: PositionType::Absolute,
                top: px(0.),
                width: px(1028.),
                max_width: percent(100.),
                height: px(33.),
                column_gap: px(5.),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            },
        ))
        .id();
    for (control, caption, width) in [
        (LoginControl::News, "News", 60.),
        (LoginControl::About, "About", 60.),
        (LoginControl::Survey, "Survey", 60.),
        (LoginControl::Support, "Support", 70.),
        (LoginControl::Cookies, "Cookie policy", 108.),
        (LoginControl::ForgetDevice, "Sign out device", 108.),
    ] {
        control_button(&mut commands, &skins, top_bar, control, caption, width);
    }
    let menu_handle = commands
        .spawn((
            source::button(skins.buttons.clone(), 52.),
            Name::new("login.toggle_top_bar"),
        ))
        .observe(
            move |event: On<Activate>, mut commands: Commands, guard: ModalGuard| {
                if guard.allows(event.entity) {
                    commands
                        .entity(top_bar)
                        .entry::<Node>()
                        .and_modify(|mut node| {
                            node.display = if node.display == Display::None {
                                Display::Flex
                            } else {
                                Display::None
                            };
                        });
                }
            },
        )
        .id();
    commands
        .entity(menu_handle)
        .entry::<Node>()
        .and_modify(|mut node| {
            node.position_type = PositionType::Absolute;
            node.left = px(2.);
            node.top = px(2.);
        });
    let caption = commands
        .spawn(source::button_caption("Menu", skins.font.clone()))
        .id();
    commands.entity(menu_handle).add_child(caption);
    let panel = commands
        .spawn((
            super::window_drag::DraggableDialog,
            bevy::ui_widgets::ScrollArea,
            Name::new("login.window"),
            TabGroup {
                order: 2,
                modal: true,
            },
            source::frame(skins.frame.clone(), [4., 17., 4., 4.]),
            // Tibia Global login mask: 280 wide.
            Node {
                width: px(280.),
                max_width: percent(100.),
                max_height: percent(100.),
                padding: UiRect {
                    left: px(10.),
                    right: px(10.),
                    top: px(27.),
                    bottom: px(10.),
                },
                flex_direction: FlexDirection::Column,
                row_gap: px(5.),
                overflow: Overflow::scroll_y(),
                ..default()
            },
        ))
        .id();
    let hint = bulletin::featured_hint(&mut commands, &skins);
    commands
        .entity(modal)
        .add_children(&[background, hint, top_bar, menu_handle, panel]);
    source::dialog_caption(&mut commands, panel, "Login", skins.font.clone());
    let advanced = commands
        .spawn((
            AdvancedFields,
            Name::new("login.advanced_fields"),
            Node {
                flex_direction: FlexDirection::Column,
                row_gap: px(5.),
                display: Display::None,
                ..default()
            },
        ))
        .id();
    for (index, (label, _)) in crate::native_login::FIELDS.iter().enumerate() {
        let label = commands
            .spawn(source::text(
                *label,
                source::font(skins.font.clone(), false),
            ))
            .id();
        // Bevy's text/image intrinsic-size writers must not own the same node.
        // Keep the source chrome on its own parent; the child owns editing/rendering.
        let frame = commands
            .spawn((
                source::frame(skins.inset.clone(), [1.; 4]),
                Node {
                    width: percent(100.),
                    height: px(20.),
                    min_height: px(20.),
                    ..default()
                },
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
                Node {
                    width: percent(100.),
                    height: px(20.),
                    min_height: px(20.),
                    padding: UiRect::axes(px(4.), px(2.)),
                    ..default()
                },
            ))
            .id();
        commands.entity(frame).add_child(input);
        commands.entity(advanced).add_children(&[label, frame]);
    }
    let toggle = commands
        .spawn(Node {
            justify_content: JustifyContent::Start,
            ..default()
        })
        .id();
    control_button(
        &mut commands,
        &skins,
        toggle,
        LoginControl::Advanced,
        "Advanced",
        86.,
    );
    let footer = commands
        .spawn(Node {
            justify_content: JustifyContent::End,
            column_gap: px(5.),
            ..default()
        })
        .id();
    for (control, caption, width) in [
        (LoginControl::Submit, "Login", 86.),
        (LoginControl::Cancel, "Cancel", 86.),
    ] {
        control_button(&mut commands, &skins, footer, control, caption, width);
    }
    let progress = commands
        .spawn((
            LoginProgress,
            source::text("", source::font(skins.font.clone(), false)),
        ))
        .insert(TextLayout::default())
        .id();
    commands
        .entity(panel)
        .add_children(&[advanced, toggle, progress, footer]);
    let alert = commands
        .spawn((
            LoginAlert,
            GameModal,
            GlobalZIndex(160),
            Node {
                position_type: PositionType::Absolute,
                width: percent(100.),
                height: percent(100.),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                display: Display::None,
                ..default()
            },
        ))
        .id();
    let box_panel = commands
        .spawn((
            TabGroup {
                order: 3,
                modal: true,
            },
            Name::new("login.alert"),
            source::frame(skins.frame.clone(), [4., 17., 4., 4.]),
            Node {
                width: px(260.),
                max_width: percent(100.),
                max_height: percent(100.),
                padding: UiRect {
                    left: px(10.),
                    right: px(10.),
                    top: px(27.),
                    bottom: px(10.),
                },
                flex_direction: FlexDirection::Column,
                row_gap: px(10.),
                ..default()
            },
        ))
        .id();
    commands.entity(alert).add_child(box_panel);
    let header = source::dialog_caption(&mut commands, box_panel, "", skins.font.clone());
    commands.entity(header).insert(AlertTitle);
    let text = commands
        .spawn((
            AlertText,
            source::text("", source::font(skins.font.clone(), false)),
        ))
        .insert(TextLayout::default())
        .id();
    let actions = commands
        .spawn(Node {
            justify_content: JustifyContent::End,
            ..default()
        })
        .id();
    control_button(
        &mut commands,
        &skins,
        actions,
        LoginControl::DismissAlert,
        "Ok",
        43.,
    );
    commands.entity(box_panel).add_children(&[text, actions]);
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
    mut progress_text: Query<&mut Text, With<LoginProgress>>,
    alert_text: Query<Entity, With<AlertText>>,
    alert_title: Query<&Children, With<AlertTitle>>,
    controls: Query<(Entity, &LoginControl)>,
    mut focus: ResMut<InputFocus>,
    mut revision: Local<Option<u64>>,
    mut shown: Local<bool>,
) {
    let visible = owner.login_dialog_visible()
        && owner.selection.pending().is_none()
        && owner.selection.topology_pending().is_none();
    if *shown && !visible && focus.get().is_some_and(|entity| fields.get(entity).is_ok()) {
        focus.clear();
    }
    *shown = visible;
    let pending = owner.login.form.pending();
    let progress = if visible && owner.login.form.show_status() {
        owner.login.form.message()
    } else {
        ""
    };
    for mut text in &mut progress_text {
        if text.0 != progress {
            text.0 = progress.to_owned();
        }
    }
    let alert = owner.login.form.alert();
    for (mut node, dialog, alert_box) in &mut dialogs {
        let shown = if dialog {
            visible
        } else if alert_box {
            visible && alert.is_some()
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
        if matches!(control, LoginControl::Submit) && !owner.login.form.can_submit() {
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
