//! Source-derived primitives only; actions edit the production owner's transient draft.
use super::owner::{GraphicsDraft, HostOwner};
use bevy::{
    input_focus::{FocusCause, InputFocus, tab_navigation::TabGroup},
    prelude::*,
    ui::{Checked, InteractionDisabled},
    ui_widgets::{Activate, ValueChange},
};
use oteryn_client_ui_bevy as source;
use std::path::Path;

/// Optional packs deliberately omit some icons. Index once, never ask AssetServer to
/// load a path that we already know is absent. Required skin validation stays strict.
#[derive(Resource, Default)]
pub struct OptionalArt {
    paths: std::collections::BTreeSet<String>,
    pub sidebar_frame: Option<Handle<Image>>,
}
impl OptionalArt {
    pub fn scan(root: &Path) -> Self {
        let mut index = Self::default();
        for folder in [
            "images/game/sidebar",
            "images/game/console",
            "images/game/actionbar",
            "images/game/spells",
            "images/game/states",
            "images/login",
            "images/market",
        ] {
            let entries = match std::fs::read_dir(root.join(folder)) {
                Ok(entries) => entries,
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
                Err(err) => {
                    warn!("Cannot index optional UI folder {folder}: {}", err.kind());
                    continue;
                }
            };
            for entry in entries.flatten() {
                if !entry.file_type().is_ok_and(|v| v.is_file()) {
                    continue;
                }
                let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
                if name.ends_with(".png") {
                    index.paths.insert(format!("{folder}/{name}"));
                }
            }
        }
        index
    }
    pub fn contains(&self, path: &str) -> bool {
        self.paths.contains(path)
    }
}
#[cfg(test)]
#[test]
fn optional_ui_catalog_resolves_only_installed_png_files() -> std::io::Result<()> {
    let dir = tempfile::tempdir()?;
    let sidebar = dir.path().join("images/game/sidebar");
    std::fs::create_dir_all(&sidebar)?;
    std::fs::write(sidebar.join("widget-close.png"), b"")?;
    let index = OptionalArt::scan(dir.path());
    assert!(index.contains("images/game/sidebar/widget-close.png"));
    assert!(!index.contains("images/game/sidebar/widget-open.png"));
    assert!(!index.contains("images/login/background.png"));
    assert!(validate_assets(dir.path()).is_err());
    Ok(())
}

#[derive(Component)]
pub struct FallbackOnly;

const FILES: [&str; 4] = [
    "images/skin/classic/checkbox-checked.png",
    "images/skin/classic/checkbox-unchecked.png",
    "images/skin/classic/dialog-frame-borderimage.png",
    "images/1pixel-down-frame.png",
];
pub fn validate_assets(root: &Path) -> Result<(), String> {
    for name in FILES {
        let path = root
            .join(name)
            .canonicalize()
            .map_err(|_| format!("Missing external UI asset: {name}"))?;
        if !path.starts_with(root) || !path.is_file() {
            return Err(format!("UI asset leaves --ui-assets directory: {name}"));
        }
    }
    Ok(())
}
/// Optional Tibia Global art. These files are not required by `validate_assets`: until a slot's
/// file loads, the slot keeps its fallback (a caption child or the parent's plain backdrop).
#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub enum ArtSlot {
    /// Market category icon, keyed by the server's category name.
    MarketCategory(String),
}
impl ArtSlot {
    pub fn path(&self) -> String {
        match self {
            Self::MarketCategory(name) => {
                let key: String = name
                    .chars()
                    .map(|c| {
                        if c.is_ascii_alphanumeric() {
                            c.to_ascii_lowercase()
                        } else {
                            '-'
                        }
                    })
                    .collect();
                format!("images/market/category-{key}.png")
            }
        }
    }
}
/// The caption a slot shows while its art file is absent.
#[derive(Component)]
pub struct ArtFallback;
/// Loads each new slot's file; once the image is available the slot shows and its sibling
/// fallback caption hides.
// One node query covers the slots and their fallbacks; Bevy injects the queries.
#[allow(clippy::type_complexity)]
pub fn project_art(
    mut commands: Commands,
    assets: Res<AssetServer>,
    catalog: Option<Res<OptionalArt>>,
    added: Query<(Entity, &ArtSlot), (Without<ImageNode>, Without<FallbackOnly>)>,
    slots: Query<(Entity, &ImageNode, Option<&ChildOf>), With<ArtSlot>>,
    children: Query<&Children>,
    mut nodes: Query<(&mut Node, Has<ArtFallback>), Or<(With<ArtSlot>, With<ArtFallback>)>>,
) {
    for (entity, slot) in &added {
        let path = slot.path();
        if catalog.as_ref().is_some_and(|c| !c.contains(&path)) {
            commands.entity(entity).insert(FallbackOnly);
            continue;
        }
        commands
            .entity(entity)
            .insert(ImageNode::new(assets.load(path)));
    }
    for (entity, image, parent) in &slots {
        if !assets.is_loaded(&image.image) {
            continue;
        }
        let siblings = parent
            .and_then(|parent| children.get(parent.parent()).ok())
            .into_iter()
            .flat_map(|children| children.iter());
        for target in std::iter::once(entity).chain(siblings) {
            if let Ok((mut node, fallback)) = nodes.get_mut(target) {
                let display = if fallback {
                    Display::None
                } else {
                    Display::Flex
                };
                if node.display != display {
                    node.display = display;
                }
            }
        }
    }
}
#[derive(Resource)]
pub struct Skins {
    pub buttons: source::ButtonImages,
    pub checked: Handle<Image>,
    pub unchecked: Handle<Image>,
    pub frame: Handle<Image>,
    pub inset: Handle<Image>,
    pub font: Handle<Font>,
}
#[derive(Component, Clone, Copy, Debug)]
pub enum Control {
    ChangeChannel,
    Options,
    ManageButtons,
    Shortcut(&'static str),
    Panel(&'static str),
    Analysers,
    CyclopediaMap,
    Depot,
    Inspection,
    Loot,
    Notices,
    Skills,
    Social,
    Market,
    Party,
    Quests,
    Spells,
    StoreInbox,
    UnjustifiedPoints,
    Login,
    CancelLogin,
    Fullscreen,
    Vsync,
    IntegerScaling,
    Apply,
    Ok,
    Cancel,
}
#[cfg(any(test, feature = "live-ui"))]
pub mod live_file;
pub mod one_file;
pub mod toolbar;
pub mod window_layout;
pub mod window_tree;
pub use toolbar::widget_styles as sheet;
use toolbar::{TOOLBAR, open_toolbar};
pub use toolbar::{project_manager, project_toolbar};
impl Control {
    pub fn id(self) -> &'static str {
        match self {
            Self::Panel(id) | Self::Shortcut(id) => id,
            Self::ManageButtons => "shell.manage_buttons",
            Self::Depot => "shell.depot",
            Self::Analysers => "shell.analysers",
            Self::ChangeChannel => "shell.change_channel",
            Self::CyclopediaMap => "shell.cyclopedia_map",
            Self::Inspection => "shell.inspection",
            Self::Loot => "shell.loot",
            Self::Notices => "shell.notices",
            Self::Skills => "shell.skills",
            Self::Social => "shell.social",
            Self::Options => "shell.options",
            Self::Market => "shell.market",
            Self::Party => "shell.party",
            Self::Quests => "shell.quests",
            Self::Spells => "shell.spells",
            Self::StoreInbox => "shell.store_inbox",
            Self::UnjustifiedPoints => "shell.unjustified_points",
            Self::Login => "shell.sign_in",
            Self::CancelLogin => "shell.cancel_sign_in",
            Self::Fullscreen => "graphics.fullscreen",
            Self::Vsync => "graphics.vsync",
            Self::IntegerScaling => "graphics.integer_scaling",
            Self::Apply => "graphics.apply",
            Self::Ok => "graphics.ok",
            Self::Cancel => "graphics.cancel",
        }
    }
    pub fn checked(self, draft: GraphicsDraft) -> bool {
        match self {
            Self::Fullscreen => draft.fullscreen,
            Self::Vsync => draft.vsync,
            Self::IntegerScaling => draft.integer_scaling,
            _ => false,
        }
    }
}
#[derive(Component)]
pub struct ShellToolbar;
#[derive(Component)]
pub struct Dialog;
#[derive(Component)]
pub enum Feedback {
    Settings,
    Admission,
}
#[derive(Component)]
pub struct ScopeLabel;
#[derive(Component)]
pub struct Indicator(pub Entity);

#[derive(Resource)]
pub struct BuiltInFont;

const BUNDLED_FONT: &[u8] =
    include_bytes!("../../../../apps/client/src/launcher/assets/manrope.ttf");
pub const EXTERNAL_FONT: &str = "fonts/verdanab.ttf";

pub fn install_font_fallback(app: &mut App, assets: &std::path::Path) {
    if !assets.join(EXTERNAL_FONT).is_file() {
        app.insert_resource(BuiltInFont)
            .add_systems(PreStartup, bundle_font);
    }
}

/// Bevy's own default font has no Polish letters, so an installation without the external font
/// uses a bundled one for every text that names no font.
fn bundle_font(mut fonts: ResMut<Assets<Font>>) -> Result {
    let font = Font::from_bytes(BUNDLED_FONT.to_vec());
    fonts.insert(&Handle::default(), font)?;
    Ok(())
}

pub fn ui_font(assets: &AssetServer, fallback: bool) -> Handle<Font> {
    if fallback {
        Handle::default()
    } else {
        assets.load(EXTERNAL_FONT)
    }
}

// Tiled frame crops keep the one-pixel bevel sharp at arbitrary widths.
pub(super) fn classic_buttons(images: &mut Assets<Image>) -> source::ButtonImages {
    use bevy::{
        asset::RenderAssetUsages,
        image::ImageSampler,
        render::render_resource::{Extent3d, TextureDimension, TextureFormat},
    };
    let mut surface = |down: bool| {
        let mut pixels = Vec::with_capacity(32 * 20 * 4);
        for y in 0..20 {
            for x in 0..32 {
                let v = if x == 0 || y == 0 {
                    if down { 24 } else { 131 }
                } else if x == 31 || y == 19 {
                    if down { 102 } else { 21 }
                } else {
                    let grain = ((x * 37 + y * 13 + x * y * 17) % 7) as u8;
                    if down {
                        48 + grain + y as u8 / 2
                    } else {
                        84 + grain - y as u8
                    }
                };
                pixels.extend_from_slice(&[v, v, v, 255]);
            }
        }
        let mut image = Image::new(
            Extent3d {
                width: 32,
                height: 20,
                depth_or_array_layers: 1,
            },
            TextureDimension::D2,
            pixels,
            TextureFormat::Rgba8UnormSrgb,
            RenderAssetUsages::default(),
        );
        image.sampler = ImageSampler::nearest();
        images.add(image)
    };
    source::ButtonImages {
        up: surface(false),
        down: surface(true),
    }
}

#[test]
fn classic_button_surfaces_are_neutral_and_reverse_bevel() -> Result<(), Box<dyn std::error::Error>>
{
    let mut images = Assets::<Image>::default();
    let pair = classic_buttons(&mut images);
    for (handle, raised) in [(pair.up, true), (pair.down, false)] {
        let bytes = images
            .get(&handle)
            .ok_or("button image")?
            .data
            .as_ref()
            .ok_or("button pixels")?;
        assert!(
            bytes
                .as_chunks::<4>()
                .0
                .iter()
                .all(|p| p[0] == p[1] && p[1] == p[2] && p[3] == 255)
        );
        assert_eq!(bytes[0] > bytes[bytes.len() - 4], raised);
    }
    Ok(())
}
pub fn setup(
    mut commands: Commands,
    mut images: ResMut<Assets<Image>>,
    assets: Res<AssetServer>,
    fallback: Option<Res<BuiltInFont>>,
    mut local: Option<ResMut<super::local_art::LocalArt>>,
) {
    if let Some(table) = super::game_ui::otui::BUTTON_CAPTIONS {
        commands.insert_resource(oteryn_client_ui_bevy::OtuiCaptions(table));
    }
    commands.init_resource::<toolbar::Manager>();
    commands.add_observer(toolbar::close_behind_dimmed);
    commands.spawn((
        Camera2d,
        Camera {
            order: 1,
            clear_color: bevy::camera::ClearColorConfig::None,
            ..default()
        },
        IsDefaultUiCamera,
    ));
    let base = super::local_art::skin::base(local.as_deref_mut(), &mut images, &assets);
    let skins = Skins {
        buttons: base.buttons,
        checked: base.checked,
        unchecked: base.unchecked,
        frame: base.frame,
        inset: base.inset,
        font: ui_font(&assets, fallback.is_some()),
    };
    let shell = commands
        .spawn((
            ShellToolbar,
            TabGroup::new(0),
            sheet::styled(
                "shell.toolbar",
                Node {
                    position_type: PositionType::Absolute,
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
            ),
            GlobalZIndex(10),
        ))
        .id();
    let toolbar = commands
        .spawn(sheet::styled(
            "shell.toolbar.buttons",
            Node {
                flex_wrap: FlexWrap::Wrap,
                ..default()
            },
        ))
        .id();
    let shell_feedback = commands
        .spawn((
            source::text("", source::font(skins.font.clone(), false)),
            Feedback::Admission,
        ))
        .insert(TextLayout::default())
        .id();
    commands
        .entity(shell)
        .add_children(&[toolbar, shell_feedback]);
    for (control, caption, width) in [
        (Control::Login, "Sign in", 80.),
        (Control::CancelLogin, "Cancel sign-in", 100.),
    ] {
        let button = action_button(&mut commands, &skins, control, caption, width);
        commands.entity(toolbar).add_child(button);
    }
    for &(caption, control) in TOOLBAR {
        let button = action_button(&mut commands, &skins, control, caption, 100.);
        commands.entity(toolbar).add_child(button);
    }
    let manage = action_button(
        &mut commands,
        &skins,
        Control::ManageButtons,
        "Manage Buttons",
        120.,
    );
    commands.entity(toolbar).add_child(manage);
    // Full-window modal scrim blocks world pointer input while settings are open.
    let modal = commands
        .spawn((
            Dialog,
            super::game_ui::GameModal,
            GlobalZIndex(100),
            sheet::styled(
                "shell.dialog.overlay",
                Node {
                    width: percent(100.),
                    height: percent(100.),
                    position_type: PositionType::Absolute,
                    justify_content: JustifyContent::Center,
                    align_items: AlignItems::Center,
                    display: Display::None,
                    ..default()
                },
            ),
            BackgroundColor(Color::srgba(0., 0., 0., 0.65)),
        ))
        .id();
    let panel = commands
        .spawn((
            super::window_drag::DraggableDialog,
            TabGroup {
                order: 1,
                modal: true,
            },
            source::frame(skins.frame.clone(), [4., 17., 4., 4.]),
            Name::new("options.window"),
            // Tibia Global options: 685 wide; a 129px category column beside a 470px page.
            crate::bevy_shell::ui::window_layout::window(
                "options",
                sheet::layout(
                    "options.window",
                    Node {
                        max_width: percent(98.),
                        max_height: percent(98.),
                        flex_direction: FlexDirection::Column,
                        ..default()
                    },
                ),
            ),
        ))
        .id();
    commands.entity(modal).add_child(panel);
    source::dialog_caption(&mut commands, panel, "Options", skins.font.clone());
    let content = commands
        .spawn((
            bevy::ui_widgets::ScrollArea,
            sheet::styled(
                "options.window.content",
                Node {
                    flex_grow: 1.,
                    flex_basis: px(0.),
                    overflow: Overflow::scroll_y(),
                    ..default()
                },
            ),
        ))
        .id();
    let nav = commands
        .spawn((
            source::navigation_outer(),
            source::frame(skins.inset.clone(), [1.; 4]),
        ))
        .id();
    let graphics = commands
        .spawn((source::button(skins.buttons.clone(), 115.), Checked))
        .id();
    let caption = commands
        .spawn(source::button_caption("Graphics", skins.font.clone()))
        .id();
    commands.entity(graphics).add_child(caption);
    commands.entity(nav).add_child(graphics);
    let page = commands
        .spawn(sheet::styled(
            "options.window.page",
            Node {
                flex_direction: FlexDirection::Column,
                flex_grow: 1.,
                ..default()
            },
        ))
        .id();
    let title = commands
        .spawn(source::text(
            "Graphics",
            source::font(skins.font.clone(), false),
        ))
        .id();
    let scope = commands
        .spawn((
            source::text("", source::font(skins.font.clone(), false)),
            ScopeLabel,
        ))
        .id();
    commands.entity(page).add_children(&[title, scope]);
    for (control, caption) in [
        (Control::Fullscreen, "Full Screen"),
        (
            Control::IntegerScaling,
            "Scale Using Only Integral Multiples",
        ),
        (Control::Vsync, "Vertical Synchronisation (V-Sync)"),
    ] {
        let mut node = source::checkbox_row(true);
        node.width = percent(100.);
        let row = commands
            .spawn((
                source::checkbox(node),
                source::frame(skins.inset.clone(), [1.; 4]),
                control,
            ))
            .observe(toggle)
            .id();
        let indicator = commands
            .spawn((
                source::checkbox_indicator(skins.unchecked.clone()),
                Indicator(row),
            ))
            .id();
        let label = commands
            .spawn(source::text(
                caption,
                source::font(skins.font.clone(), false),
            ))
            .id();
        commands.entity(row).add_children(&[indicator, label]);
        commands.entity(page).add_child(row);
    }
    let unsupported = commands
        .spawn((
            source::text(
                "Renderer selection, antialiasing and other pages are unavailable in this host.",
                source::font(skins.font.clone(), false),
            ),
            InteractionDisabled,
        ))
        .insert((
            TextLayout::default(),
            TextColor(source::DISABLED_TEXT_COLOR),
        ))
        .id();
    commands.entity(page).add_child(unsupported);
    let feedback = commands
        .spawn((
            source::text("", source::font(skins.font.clone(), false)),
            Feedback::Settings,
        ))
        .insert(TextLayout::default())
        .id();
    commands.entity(page).add_child(feedback);
    commands.entity(content).add_children(&[nav, page]);
    let footer = commands
        .spawn(sheet::styled(
            "options.window.footer",
            Node {
                justify_content: JustifyContent::End,
                ..default()
            },
        ))
        .id();
    for (control, caption) in [
        (Control::Ok, "Ok"),
        (Control::Apply, "Apply"),
        (Control::Cancel, "Cancel"),
    ] {
        let button = action_button(&mut commands, &skins, control, caption, 60.);
        commands.entity(footer).add_child(button);
    }
    commands.entity(panel).add_children(&[content, footer]);
    commands.insert_resource(skins);
}
pub mod controls;
#[cfg(any(test, feature = "test-support"))]
use controls::activate;
use controls::{action_button, toggle};
// Bevy injects the independent ECS queries/resources in this system signature.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub fn project(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    skins: Res<Skins>,
    mut dialogs: Query<&mut Node, With<Dialog>>,
    mut text: Query<
        (&mut Text, Option<&Feedback>, Has<ScopeLabel>),
        Or<(With<Feedback>, With<ScopeLabel>)>,
    >,
    controls: Query<(Entity, &Control, Has<Checked>)>,
    mut indicators: Query<(&Indicator, &mut ImageNode)>,
    mut focus: ResMut<InputFocus>,
    mut shown: Local<bool>,
    full_options: Option<Res<super::game_ui::OptionsInstalled>>,
) {
    let open = owner.draft().is_some() && full_options.is_none();
    if open != *shown {
        if open {
            if let Some((entity, _, _)) = controls
                .iter()
                .find(|(_, control, _)| matches!(control, Control::Fullscreen))
            {
                focus.set(entity, FocusCause::Navigated);
            }
        } else {
            focus.clear();
        }
        *shown = open;
    }
    for mut node in &mut dialogs {
        let display = if open { Display::Flex } else { Display::None };
        if node.display != display {
            node.display = display;
        }
    }
    for (mut text, feedback, scope) in &mut text {
        let next = match feedback {
            Some(Feedback::Admission)
                if owner.phase == super::owner::Phase::Entering && !owner.login.visible =>
            {
                owner.status.as_str()
            }
            Some(Feedback::Admission) => "",
            Some(Feedback::Settings) => owner.settings.feedback.as_str(),
            None if scope => owner.settings.scope_label(),
            None => continue,
        };
        if text.0 != next {
            text.0 = next.into();
        }
    }
    if let Some(draft) = owner.draft() {
        for (entity, control, checked) in &controls {
            if matches!(
                control,
                Control::Fullscreen | Control::Vsync | Control::IntegerScaling
            ) {
                if control.checked(draft) && !checked {
                    commands.entity(entity).insert(Checked);
                }
                if !control.checked(draft) && checked {
                    commands.entity(entity).remove::<Checked>();
                }
            }
        }
        for (indicator, mut image) in &mut indicators {
            if let Ok((_, control, _)) = controls.get(indicator.0) {
                let next = if control.checked(draft) {
                    &skins.checked
                } else {
                    &skins.unchecked
                };
                if image.image != *next {
                    image.image = next.clone();
                }
            }
        }
    }
}

/// Escape discards the transient draft on every desktop platform.
pub fn keyboard(
    mut keys: MessageReader<bevy::input::keyboard::KeyboardInput>,
    mut owner: NonSendMut<HostOwner>,
    full_options: Option<Res<super::game_ui::OptionsInstalled>>,
    modal: super::game_ui::modal::ModalGuard,
    dialogs: Query<Entity, With<Dialog>>,
) {
    if full_options.is_some() || !dialogs.iter().any(|entity| modal.allows(entity)) {
        keys.clear();
        return;
    }
    if owner
        .play
        .as_ref()
        .is_some_and(|play| play.link.server_modal_active())
    {
        keys.clear();
        return;
    }
    for key in keys.read() {
        if owner.draft().is_some()
            && key.key_code == KeyCode::Escape
            && key.state == bevy::input::ButtonState::Pressed
            && !key.repeat
        {
            owner.cancel();
        }
    }
}

#[cfg(test)]
mod toolbar_tests;

#[cfg(any(test, feature = "test-support"))]
pub fn assert_editor_acquires_focus(world: &mut World, field: Entity) {
    use bevy::input_focus::{AcquireFocus, InputFocus, tab_navigation::acquire_focus_tab_index};
    world.add_observer(acquire_focus_tab_index);
    world.trigger(AcquireFocus {
        focused_entity: field,
        window: Entity::PLACEHOLDER,
    });
    assert_eq!(world.resource::<InputFocus>().get(), Some(field));
}
