//! The generic window for the session forms without a dedicated presenter: mail, guild,
//! houses services, boss tools and the other windows the native shell drew as text forms.
//! The session owns every value; this window shows the most recently opened form, keeps
//! typed text until the session's own values change, and submits through the form.
use super::{GameModal, modal::ModalGuard};
use crate::bevy_shell::ui::sheet;
use crate::bevy_shell::{owner::HostOwner, ui::Skins};
use crate::play::{FeatureForm, FormView};
use bevy::{
    ecs::system::SystemParam,
    input::keyboard::KeyboardInput,
    input_focus::{
        InputFocus,
        tab_navigation::{TabGroup, TabIndex},
    },
    prelude::*,
    text::{EditableText, TextCursorStyle, TextReadWriteMode},
    ui::InteractionDisabled,
    ui_widgets::{Activate, ScrollArea, TextInput},
};
use oteryn_client_ui_bevy as source;

#[derive(Component)]
pub struct Field(pub usize);
#[derive(Component)]
pub struct Summary;
#[derive(Component)]
pub struct Control {
    pub generation: u64,
    pub root: Entity,
    /// The form's button index; `None` is the window's own Close.
    pub action: Option<usize>,
}

/// The Cyclopedia page that hosts the existing Character Titles form.
#[derive(Component)]
pub(super) struct TitlesHost;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Host {
    Window(usize),
    TitlesTab(Entity),
}

impl Host {
    fn window_form(self) -> Option<FeatureForm> {
        match self {
            Self::Window(index) => FeatureForm::all().get(index).copied(),
            Self::TitlesTab(_) => None,
        }
    }
}

/// What the built form was made from; a change rebuilds it.
#[derive(PartialEq, Eq)]
pub struct Layout {
    pub host: Host,
    pub title: &'static str,
    pub labels: &'static [&'static str],
    pub buttons: &'static [&'static str],
    localized_captions: bool,
    pub fields: Vec<String>,
}
pub struct Shown {
    pub layout: Layout,
    pub root: Entity,
    pub panel: Entity,
    pub text: String,
    pub pending: bool,
    cooldown_cursor: Option<String>,
}
#[derive(Resource, Default)]
pub struct FormWindow {
    pub generation: Option<u64>,
    /// Open forms by registry index, the most recently opened last.
    order: Vec<usize>,
    pub shown: Option<Shown>,
    /// A pressed form button, submitted once the text editors settled this frame.
    pub request: Option<(Entity, usize)>,
}

pub fn install(app: &mut App) {
    app.init_resource::<FormWindow>()
        .init_resource::<podium::PodiumArtwork>()
        .init_resource::<native::State>()
        .init_resource::<services::Native>()
        .add_message::<KeyboardInput>()
        .add_systems(
            Update,
            (
                keyboard,
                project
                    .after(super::cyclopedia::Projection)
                    .run_if(crate::bevy_shell::frame_pacing::InterfacePace::turn),
                update_communication,
                services::update,
                services::unpick,
                communication_buttons,
                native::update,
                native::items::skill_bars::update,
                podium::project,
                hireling_preview,
            )
                .chain(),
        )
        .add_systems(PostUpdate, finish.after(bevy::text::EditableTextSystems));
}

fn keyboard(
    mut events: MessageReader<KeyboardInput>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    mut state: ResMut<FormWindow>,
) {
    let escape = events.read().any(|event| {
        event.key_code == KeyCode::Escape
            && event.state == bevy::input::ButtonState::Pressed
            && !event.repeat
    });
    if !escape {
        return;
    }
    let Some(shown) = &state.shown else {
        return;
    };
    if !guard.allows(shown.root) {
        return;
    }
    if let (Some(play), Some(form)) = (&owner.play, shown.layout.host.window_form()) {
        state.request = None;
        play.link.feature_form_close(form);
    }
}

/// The shown window's summary text and buttons, updated in place while its layout holds.
#[derive(SystemParam)]
struct ShownWidgets<'w, 's> {
    titles_host: Query<'w, 's, Entity, With<TitlesHost>>,
    summaries: Query<'w, 's, &'static mut Text, With<Summary>>,
    controls: Query<'w, 's, (Entity, &'static Control)>,
    letters: Query<'w, 's, Entity, With<native::items::LetterText>>,
    native: ResMut<'w, native::State>,
}

#[allow(clippy::too_many_arguments)] // Projection owns the retained form, its fields and input focus together.
fn project(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    skin: Res<Skins>,
    mut state: ResMut<FormWindow>,
    mut focus: ResMut<InputFocus>,
    fields: Query<(), With<Field>>,
    mut shown_widgets: ShownWidgets,
    sidebar_frame: Option<Res<super::dialog::ReportFrame>>,
) {
    let generation = owner.generation();
    if state.generation != Some(generation) || owner.play.is_none() {
        despawn(&mut commands, &mut state, &mut focus, &fields);
        state.generation = Some(generation);
        state.order.clear();
        state.request = None;
    }
    let mut top: Option<(Host, FormView)> = None;
    if let Some(play) = &owner.play {
        let mut open = Vec::new();
        for (index, form) in FeatureForm::all().iter().enumerate() {
            play.link.feature_form_tick(*form);
            let view = play.link.feature_form_view(*form);
            if view.open || view.suspended {
                open.push((index, view));
            }
        }
        state
            .order
            .retain(|index| open.iter().any(|(at, _)| at == index));
        for (index, _) in &open {
            if !state.order.contains(index) {
                state.order.push(*index);
            }
        }
        if let Ok(page) = shown_widgets.titles_host.single() {
            top = Some((
                Host::TitlesTab(page),
                play.link.feature_form_view(FeatureForm::CHARACTER_TITLES),
            ));
        } else {
            top = open
                .into_iter()
                .filter(|(_, view)| view.open)
                .max_by_key(|(index, _)| state.order.iter().position(|at| at == index))
                .map(|(index, view)| (Host::Window(index), view));
        }
    }
    let Some((host, mut view)) = top else {
        despawn(&mut commands, &mut state, &mut focus, &fields);
        return;
    };
    if let Some(play) = &owner.play {
        shown_widgets.native.read(&play.link, &play.view, &mut view);
    }
    let layout = Layout {
        host,
        title: view.title,
        labels: view.labels,
        buttons: view.buttons,
        localized_captions: view.localized_captions,
        fields: view.fields,
    };
    if let Some(shown) = &mut state.shown
        && shown.layout == layout
    {
        shown.cooldown_cursor = view.cooldown_cursor;
        if shown.text != view.text {
            for mut text in &mut shown_widgets.summaries {
                text.0.clone_from(&view.text);
            }
            shown.text = view.text;
        }
        if shown.pending != view.pending {
            let buttons = shown_widgets
                .controls
                .iter()
                .filter(|(_, control)| control.root == shown.root && control.action.is_some())
                .map(|(entity, _)| entity);
            for letter in &shown_widgets.letters {
                commands.entity(letter).try_insert(if view.pending {
                    TextReadWriteMode::ReadOnly
                } else {
                    TextReadWriteMode::Editable
                });
            }
            for entity in buttons.chain(&shown_widgets.letters) {
                if view.pending {
                    commands.entity(entity).try_insert(InteractionDisabled);
                } else {
                    commands.entity(entity).try_remove::<InteractionDisabled>();
                }
            }
            shown.pending = view.pending;
        }
        return;
    }
    despawn(&mut commands, &mut state, &mut focus, &fields);
    let (root, panel) = build(
        &mut commands,
        &skin,
        generation,
        &layout,
        &view.text,
        view.pending,
    );
    if layout.title == "Communication lists"
        && let Some(frame) = sidebar_frame
    {
        commands
            .entity(panel)
            .try_insert(source::frame(frame.0.clone(), [4., 17., 4., 4.]));
    }
    state.shown = Some(Shown {
        layout,
        root,
        panel,
        text: view.text,
        pending: view.pending,
        cooldown_cursor: view.cooldown_cursor,
    });
}

fn despawn(
    commands: &mut Commands,
    state: &mut FormWindow,
    focus: &mut InputFocus,
    fields: &Query<(), With<Field>>,
) {
    if let Some(shown) = state.shown.take() {
        if focus.get().is_some_and(|entity| fields.contains(entity)) {
            focus.clear();
        }
        commands.entity(shown.root).try_despawn();
        state.request = None;
    }
}

fn activate(
    event: On<Activate>,
    controls: Query<&Control>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    mut state: ResMut<FormWindow>,
) {
    let Ok(control) = controls.get(event.entity) else {
        return;
    };
    let Some(shown) = &state.shown else {
        return;
    };
    if !guard.allows(event.entity)
        || control.generation != owner.generation()
        || shown.root != control.root
        || owner.input_locked()
    {
        return;
    }
    let host = shown.layout.host;
    match control.action {
        Some(action) => state.request = Some((control.root, action)),
        None => {
            state.request = None;
            if let (Some(play), Some(form)) = (&owner.play, host.window_form()) {
                play.link.feature_form_close(form);
            }
        }
    }
}

pub fn finish(
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    mut state: ResMut<FormWindow>,
    fields: Query<(&Field, &EditableText)>,
    mut native: ResMut<native::State>,
    services: Res<services::Native>,
) {
    let Some((root, action)) = state.request else {
        return;
    };
    if fields.iter().any(|(_, text)| {
        text.pending_paste.is_some()
            || text
                .pending_edits
                .iter()
                .any(bevy::text::TextEdit::is_destructive)
    }) {
        return;
    }
    state.request = None;
    let Some(shown) = &state.shown else {
        return;
    };
    if shown.root != root
        || state.generation != Some(owner.generation())
        || owner.input_locked()
        || !guard.allows(shown.root)
    {
        return;
    }
    let Some(play) = &owner.play else {
        return;
    };
    if play.view.gameplay_input_blocked(&play.link) {
        return;
    }
    if shown.layout.title == FeatureForm::COOLDOWN_TRACKER_TITLE && action == 1 {
        if let Some(cursor) = &shown.cooldown_cursor {
            play.link.boss_cooldown_tracker_page(cursor);
        }
        return;
    }
    let mut values = shown.layout.fields.clone();
    let communication = shown.layout.title == "Communication lists";
    if communication {
        values.resize(2, String::new());
    }
    if values.len() < shown.layout.labels.len() {
        values.resize(shown.layout.labels.len(), String::new());
    }
    native.fill(shown, action, &mut values);
    for (field, text) in &fields {
        if let Some(value) = values.get_mut(field.0) {
            *value = text.value().to_string();
        }
    }
    services.values(shown.layout.title, action, &play.link, &mut values);
    if communication && matches!(action, 1 | 10) {
        values.swap(0, 1);
    }
    let limit = match shown.layout.title {
        "Timed items" => 64,
        "House move-out" => 512,
        "Training" | "Character information" | "Guild bank" | "Guild wars" | "House podium" => 7996,
        "Staff authorized actions" => 8192,
        _ => usize::MAX,
    };
    if values
        .iter()
        .any(|value| !oteryn_client_ui::modal_dialogs::TextEditor::accepts(value, limit))
    {
        play.link.action_bar_notice(native::local(
            "The text is too long.",
            "Tekst jest za długi.",
        ));
        return;
    }
    if let Some(form) = shown.layout.host.window_form() {
        play.link.feature_form_submit(form, action, values);
    } else {
        play.link.embedded_titles_submit(action, values);
    }
    native.sent();
}

fn build_window(commands: &mut Commands, skin: &Skins, title: &str) -> (Entity, Entity) {
    let communication = title == "Communication lists";
    let native = native::window(title);
    let root = commands
        .spawn((
            GameModal,
            crate::bevy_shell::ui::window_layout::WindowLayer("feature_form"),
            // Above the Cyclopedia (165), which opens forms such as the boss difficulty.
            GlobalZIndex(166),
            TabGroup {
                order: 3,
                modal: true,
            },
            sheet::styled(
                "feature_form.overlay",
                Node {
                    position_type: PositionType::Absolute,
                    width: percent(100.),
                    height: percent(100.),
                    align_items: AlignItems::Center,
                    justify_content: JustifyContent::Center,
                    ..default()
                },
            ),
            BackgroundColor(Color::srgba(0., 0., 0., 0.55)),
        ))
        .id();
    let panel = commands
        .spawn((
            crate::bevy_shell::window_drag::DraggableDialog,
            source::frame(skin.frame.clone(), [4., 17., 4., 4.]),
            sheet::styled(
                "feature_form.window",
                Node {
                    width: px(if let Some(native) = native {
                        native.width
                    } else if title == "Communication lists" {
                        super::otui::COMMUNICATION[0]
                    } else {
                        560.
                    }),
                    height: if title == "Communication lists" {
                        px(super::otui::COMMUNICATION[1])
                    } else {
                        Val::Auto
                    },
                    max_width: percent(96.),
                    max_height: percent(94.),
                    padding: if native.is_some() {
                        native::PADDING
                    } else if communication {
                        UiRect {
                            top: px(29.),
                            bottom: px(15.),
                            left: px(15.),
                            right: px(15.),
                        }
                    } else {
                        UiRect {
                            top: px(24.),
                            bottom: px(10.),
                            left: px(12.),
                            right: px(12.),
                        }
                    },
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
            ),
        ))
        .id();
    commands.entity(root).add_child(panel);
    let title = if title == "Communication lists" {
        communication_caption("Communication lists")
    } else if native.is_some() {
        native::title(title)
    } else {
        title
    };
    source::dialog_caption(commands, panel, title, skin.font.clone());
    (root, panel)
}

fn build(
    commands: &mut Commands,
    skin: &Skins,
    generation: u64,
    layout: &Layout,
    text: &str,
    pending: bool,
) -> (Entity, Entity) {
    let (root, panel) = match layout.host {
        Host::TitlesTab(parent) => {
            let panel = commands
                .spawn(sheet::styled(
                    "feature_form.page",
                    Node {
                        width: percent(100.),
                        flex_grow: 1.,
                        min_height: px(0.),
                        flex_direction: FlexDirection::Column,
                        ..default()
                    },
                ))
                .id();
            commands.entity(parent).add_child(panel);
            (panel, panel)
        }
        Host::Window(_) => build_window(commands, skin, services::caption(layout.title)),
    };
    if let (Host::Window(_), Some(kind)) = (layout.host, services::Kind::of(layout.title)) {
        services::build(
            kind,
            &mut services::Body {
                commands,
                skin,
                root,
                panel,
                generation,
                layout,
                pending,
            },
        );
        return (root, panel);
    }
    let content = commands
        .spawn((
            ScrollArea,
            sheet::styled(
                "feature_form.content",
                Node {
                    width: percent(100.),
                    min_height: px(0.),
                    flex_shrink: 1.,
                    overflow: Overflow::scroll_y(),
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
            ),
        ))
        .id();
    commands.entity(panel).add_child(content);
    if layout.title == "Communication lists" {
        build_communication(commands, skin, root, content, generation, layout);
        return (root, panel);
    }
    if let Some(window) = native::window(layout.title) {
        let target = native::Target {
            window,
            generation,
            root,
            pending,
            page: matches!(layout.host, Host::TitlesTab(_)),
        };
        let body = native::Body {
            commands,
            skin,
            target,
            layout,
            text,
        };
        native::build(body, content, panel);
        return (root, panel);
    }
    let summary = commands
        .spawn((
            Summary,
            source::text(text, source::font(skin.font.clone(), false)),
        ))
        .id();
    commands.entity(summary).try_insert((
        TextLayout::default(),
        sheet::styled(
            "feature_form.summary",
            Node {
                width: percent(100.),
                flex_shrink: 0.,
                ..default()
            },
        ),
    ));
    commands.entity(content).add_child(summary);
    let caption = |source: &'static str| {
        if layout.title == "Communication lists" {
            communication_caption(source)
        } else if layout.localized_captions {
            oteryn_client_ui::localization::tr(source)
        } else {
            source
        }
    };
    for (index, prompt) in layout.labels.iter().enumerate() {
        let label = commands
            .spawn(source::text(
                caption(prompt),
                source::font(skin.font.clone(), false),
            ))
            .id();
        commands.entity(content).add_child(label);
        let mut editable = EditableText::new(layout.fields.get(index).map_or("", String::as_str));
        // A letter has several lines; the other forms take one value per field.
        editable.allow_newlines = layout.title == "Writing and mail" && index == 2;
        editable.max_characters = Some(8192);
        editable.visible_lines = Some(1.);
        let field = commands
            .spawn((
                Field(index),
                TextInput,
                editable,
                TabIndex(i32::try_from(index).unwrap_or(i32::MAX)),
                source::font(skin.font.clone(), false),
                TextColor(source::TEXT_COLOR),
                TextLayout::default(),
                TextCursorStyle::default(),
                sheet::styled(
                    "feature_form.field",
                    Node {
                        width: percent(100.),
                        ..default()
                    },
                ),
                BackgroundColor(Color::srgb(0.1, 0.1, 0.1)),
            ))
            .id();
        commands.entity(content).add_child(field);
    }
    let footer = commands
        .spawn(sheet::styled(
            "feature_form.buttons",
            Node {
                flex_wrap: FlexWrap::Wrap,
                ..default()
            },
        ))
        .id();
    commands.entity(panel).add_child(footer);
    let actions = layout
        .buttons
        .iter()
        .enumerate()
        .map(|(index, caption)| (Some(index), *caption))
        .chain([(None, "Close")]);
    for (action, label) in actions {
        let button = commands
            .spawn((
                source::button(skin.buttons.clone(), 120.),
                Control {
                    generation,
                    root,
                    action,
                },
            ))
            .observe(activate)
            .id();
        if pending && action.is_some() {
            commands.entity(button).try_insert(InteractionDisabled);
        }
        let text = commands
            .spawn(source::button_caption(caption(label), skin.font.clone()))
            .id();
        commands.entity(button).add_child(text);
        commands.entity(footer).add_child(button);
    }
    (root, panel)
}

type OutfitArtwork = super::outfit_preview::Assets;

#[derive(Component, Clone, Copy, PartialEq, Eq)]
pub struct HirelingPreview {
    pub panel: Entity,
    pub look_type: u16,
    pub colours: Option<[[u8; 3]; 4]>,
}

#[derive(SystemParam)]
struct HirelingPreviewWidgets<'w, 's> {
    services: Res<'w, services::Native>,
    places: Query<'w, 's, Entity, With<services::Portrait>>,
    previews: Query<'w, 's, (Entity, &'static HirelingPreview)>,
    images: ResMut<'w, Assets<Image>>,
}

fn hireling_preview(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    window: Res<FormWindow>,
    skins: Res<Skins>,
    mut widgets: HirelingPreviewWidgets,
    mut artwork: Local<Option<Result<OutfitArtwork, String>>>,
) {
    use oteryn_client_ui::hireling_management::{outfits, wire};
    let wanted = (|| {
        let shown = window.shown.as_ref()?;
        if shown.layout.title != tr!("Hireling management") {
            return None;
        }
        let play = owner.play.as_ref()?;
        let panel = play.link.hireling_management_panel();
        let entry = panel
            .entries
            .iter()
            .find(|entry| Some(entry.hireling) == panel.identity)?;
        let mut values = shown.layout.fields.clone();
        widgets
            .services
            .values(shown.layout.title, 1, &play.link, &mut values);
        let draft: [Option<u16>; 5] = std::array::from_fn(|i| values.get(i + 1)?.parse().ok());
        let (look_type, colors) = match panel.pending {
            Some(wire::Request::Outfit {
                hireling,
                look_type,
                colors,
            }) if hireling == entry.hireling => (look_type, colors),
            _ => {
                let look = draft[0]
                    .and_then(|index| index.checked_sub(1))
                    .and_then(|index| {
                        outfits(entry)
                            .get(usize::from(index))
                            .map(|&(_, look)| look)
                    })
                    .unwrap_or(entry.look_type);
                let colors = std::array::from_fn(|i| {
                    draft[i + 1]
                        .and_then(|color| u8::try_from(color).ok())
                        .unwrap_or(entry.colors[i])
                });
                (look, colors)
            }
        };
        let colours = play
            .link
            .appearance_panel()
            .catalogue
            .and_then(|catalogue| {
                let [head, body, legs, feet] = colors.map(usize::from);
                Some([
                    *catalogue.palette.get(head)?,
                    *catalogue.palette.get(body)?,
                    *catalogue.palette.get(legs)?,
                    *catalogue.palette.get(feet)?,
                ])
            });
        Some(HirelingPreview {
            panel: widgets.places.single().unwrap_or(shown.panel),
            look_type,
            colours,
        })
    })();
    for (entity, preview) in &widgets.previews {
        if Some(*preview) == wanted {
            return;
        }
        commands.entity(entity).try_despawn();
    }
    let Some(preview) = wanted else {
        return;
    };
    let rendered = artwork
        .get_or_insert_with(|| {
            let root = std::env::var_os(crate::map::ASSET_DIR_ENV).map(std::path::PathBuf::from);
            #[cfg(any(test, feature = "test-support"))]
            let root = root
                .or_else(|| Some(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")));
            OutfitArtwork::load(&root.ok_or_else(|| tr!("Outfit preview unavailable").to_owned())?)
        })
        .as_mut()
        .ok()
        .and_then(|art| {
            art.draw_portrait(u32::from(preview.look_type), 0, preview.colours)
                .ok()
        });
    if let Some(mut pixels) = rendered {
        for pixel in pixels.as_chunks_mut::<4>().0 {
            pixel[3] = 255;
        }
        use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
        let image = widgets.images.add(Image::new(
            Extent3d {
                width: 96,
                height: 96,
                depth_or_array_layers: 1,
            },
            TextureDimension::D2,
            pixels,
            TextureFormat::Bgra8UnormSrgb,
            bevy::asset::RenderAssetUsages::default(),
        ));
        let entity = commands
            .spawn((
                preview,
                ImageNode::new(image),
                sheet::styled(
                    "hireling.outfit-preview",
                    Node {
                        flex_shrink: 0.,
                        ..default()
                    },
                ),
            ))
            .id();
        commands.entity(preview.panel).add_child(entity);
    } else {
        let entity = commands
            .spawn((
                preview,
                source::text(
                    tr!("Outfit preview unavailable"),
                    source::font(skins.font.clone(), false),
                ),
            ))
            .id();
        commands.entity(preview.panel).add_child(entity);
    }
}

mod known;
#[path = "feature_forms/podium.rs"]
pub mod podium;
pub mod services;

pub mod native;

pub mod communication;
use communication::{
    build_communication, communication_buttons, communication_caption, update_communication,
};
