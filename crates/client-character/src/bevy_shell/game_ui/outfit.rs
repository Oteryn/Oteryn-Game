//! Outfit editor over the session-owned appearance model.
use super::{
    super::{owner::HostOwner, ui::Skins},
    GameModal, cancel_outfit as cancel,
    modal::ModalGuard,
    restore_outfit_draft as restore_draft,
};
use crate::bevy_shell::ui::sheet;
use bevy::{prelude::*, ui_widgets::Activate};
use oteryn_client_ui::appearance::{Intent, Panel};
use oteryn_client_ui_bevy as source;
pub mod animation;
pub mod familiar;
pub mod gallery;
mod kept;
mod layout;
pub mod presets;
pub mod search;
pub const PARTS: [&str; 4] = ["Head", "Primary", "Secondary", "Detail"];
#[derive(Component)]
pub struct Window;
#[derive(Component, Clone)]
pub struct Action {
    pub generation: u64,
    pub kind: Kind,
}
#[derive(Clone)]
pub enum Kind {
    Familiar(familiar::Control),
    Gallery(gallery::Action),
    Preset(presets::Control),
    Preview(animation::Control),
    Outfit(String),
    Addon(u8),
    Colour(usize, usize),
    ColourPart(usize),
    MountTab(bool),
    FamiliarTab,
    PresetsTab,
    Bars,
    Mount(String),
    Riding,
    Ok,
    Close,
}
#[derive(Resource, Default)]
pub struct State {
    pub rendered: Option<(u64, Panel)>,
    pub gallery: gallery::Gallery,
    pub familiar: familiar::Editor,
    pub riding: Option<bool>,
    pub preset: Option<String>,
    pub preset_riding: Option<bool>,
    /// Why the last preset button did nothing.
    pub preset_refusal: Option<&'static str>,
    pub search: String,
    pub colour_part: usize,
    pub mount_tab: bool,
    pub familiar_tab: bool,
    pub presets_tab: bool,
    pub show_bars: bool,
    pub levels: [u8; 2],
    pub dirty: bool,
    pub playback: animation::Playback,
    pub artwork: Option<preview::Assets>,
    pub metadata: Option<std::sync::Arc<crate::appearance_mount_binding::Metadata>>,
    pub draw: Option<animation::Draw>,
    pub art_error: Option<String>,
    pub image: Option<Handle<Image>>,
}
pub fn install(app: &mut App) {
    super::dialog::install_scroll_memory(app);
    app.init_resource::<bevy::input_focus::InputFocus>()
        .init_resource::<State>()
        .add_systems(
            Update,
            (search::update, project, kept::remember, animation::animate).chain(),
        );
}
pub fn outfits(panel: &Panel) -> Vec<&str> {
    panel.catalogue.as_ref().map_or_else(Vec::new, |c| {
        c.outfits.iter().map(|o| o.key.as_str()).collect()
    })
}
pub fn button(
    commands: &mut Commands,
    skin: &Skins,
    parent: Entity,
    generation: u64,
    kind: Kind,
    label: &str,
) -> Entity {
    let local_label = match &kind {
        Kind::Preset(presets::Control::Apply(_)) | Kind::Outfit(_) => label,
        Kind::Preview(_)
        | Kind::Gallery(_)
        | Kind::Familiar(_)
        | Kind::Preset(_)
        | Kind::Riding
        | Kind::Close => caption(label),
        Kind::Mount(key) if key.is_empty() => caption(label),
        _ => label,
    };
    let width = match &kind {
        Kind::MountTab(_) | Kind::FamiliarTab | Kind::PresetsTab => percent(100.),
        Kind::ColourPart(3) => px(81.),
        Kind::ColourPart(_) => px(80.),
        Kind::Ok => px(55.),
        Kind::Close => px(65.),
        Kind::Addon(_) | Kind::Riding => px(123.),
        _ => percent(100.),
    };
    let height = match &kind {
        Kind::Ok | Kind::Close | Kind::MountTab(_) | Kind::FamiliarTab | Kind::PresetsTab => 20.,
        Kind::ColourPart(_) => 25.,
        _ => 22.,
    };
    let entity = commands
        .spawn((
            source::button(skin.buttons.clone(), 155.),
            Action { generation, kind },
        ))
        .try_insert(sheet::styled(
            "outfit.button",
            Node {
                width,
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                overflow: Overflow::clip(),
                height: px(height),
                flex_shrink: 0.,
                ..default()
            },
        ))
        .observe(activate)
        .id();
    let caption = commands
        .spawn(source::button_caption(local_label, skin.font.clone()))
        .id();
    commands.entity(entity).add_child(caption);
    commands.entity(parent).add_child(entity);
    entity
}
/// Puts the creature before the name of its row.
pub fn picture(commands: &mut Commands, row: Entity, look: Option<u32>) {
    let Some(look) = look else { return };
    super::portraits::attach_look(commands, row, look, 36.);
    commands.entity(row).entry::<Node>().and_modify(|mut node| {
        node.height = px(40.);
        node.justify_content = JustifyContent::FlexStart;
        node.column_gap = px(6.);
        node.padding = UiRect::horizontal(px(4.));
    });
}
fn outfit_look(panel: &Panel, key: &str) -> Option<u32> {
    let outfits = &panel.catalogue.as_ref()?.outfits;
    outfits.iter().find(|o| o.key == key).map(|o| o.look_type)
}
fn mark_selected(commands: &mut Commands, entity: Entity) {
    commands
        .entity(entity)
        .try_insert(BorderColor::all(Color::srgb_u8(234, 197, 122)))
        .entry::<Node>()
        .and_modify(|mut node| node.border = UiRect::all(px(1.)));
}
fn group(commands: &mut Commands, parent: Entity, node: impl Bundle) -> Entity {
    let child = commands.spawn(node).id();
    commands.entity(parent).add_child(child);
    child
}

fn heading(commands: &mut Commands, skin: &Skins, parent: Entity, text: &str) {
    let bar = group(
        commands,
        parent,
        (
            sheet::styled(
                "outfit.heading",
                Node {
                    width: percent(100.),
                    flex_shrink: 0.,
                    align_items: AlignItems::Center,
                    justify_content: JustifyContent::Center,
                    ..default()
                },
            ),
            sheet::background("outfit.heading"),
        ),
    );
    let text = commands
        .spawn(source::text(
            caption(text),
            source::font(skin.font.clone(), false),
        ))
        .try_insert(TextColor(Color::srgb_u8(177, 177, 177)))
        .id();
    commands.entity(bar).add_child(text);
}

type ProjectQueries<'w, 's> = (
    Res<'w, ButtonInput<KeyCode>>,
    Query<'w, 's, Entity, With<Window>>,
    Query<'w, 's, Entity, With<search::Field>>,
    Query<'w, 's, (Entity, &'static presets::NameField)>,
);
fn project(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    (keys, windows, searches, names): ProjectQueries,
    skin: Res<Skins>,
    mut images: ResMut<Assets<Image>>,
    mut state: ResMut<State>,
    guard: ModalGuard,
) {
    let generation = owner.generation();
    if state
        .rendered
        .as_ref()
        .is_some_and(|(old, _)| *old != generation)
    {
        state.reset_gallery();
        state.search.clear();
    }
    let Some(play) = &owner.play else {
        for entity in &windows {
            commands.entity(entity).despawn();
        }
        state.reset_gallery();
        return;
    };
    play.link.apply_committed_riding();
    if keys.just_pressed(KeyCode::Escape)
        && !owner.input_locked()
        && windows.iter().any(|entity| guard.allows(entity))
    {
        cancel(&play.link);
    }
    if state.rendered.is_none() && play.link.appearance_panel().open {
        restore_draft(&play.link);
        kept::restore(&owner, &play.link, &mut state);
    }
    let panel = play.link.appearance_panel();
    if !panel.open {
        for entity in &windows {
            commands.entity(entity).despawn();
        }
        state.reset_gallery();
        return;
    }
    if state.show_bars {
        let levels = play.link.actor_vitals().map_or([0, 0], |v| {
            let percent = |a: u64, b: u64| (a.saturating_mul(100) / b.max(1)).min(100) as u8;
            [
                percent(v.health as u64, v.max_health as u64),
                percent(v.mana as u64, v.max_mana as u64),
            ]
        });
        if levels != state.levels {
            state.levels = levels;
            state.dirty = true;
        }
    }
    state.refresh_familiar(&play.link);
    state.dirty |= state.gallery.refresh(&play.link);
    let riding = play.link.riding();
    state.dirty |= state.riding != riding;
    state.riding = riding;
    if !state.dirty
        && state
            .rendered
            .as_ref()
            .is_some_and(|(previous, rendered)| *previous == generation && rendered == &panel)
    {
        return;
    }
    let retained = searches.single().ok().filter(|_| {
        state
            .rendered
            .as_ref()
            .is_some_and(|(previous, _)| *previous == generation)
    });
    let retained_name = names
        .single()
        .ok()
        .filter(|(_, field)| {
            state
                .rendered
                .as_ref()
                .is_some_and(|(old, _)| *old == generation)
                && state.preset.as_deref() == Some(field.0.as_str())
        })
        .map(|(id, _)| id);
    if let Some(entity) = retained_name {
        commands.entity(entity).remove::<ChildOf>();
    }
    if let Some(field) = retained {
        commands.entity(field).remove::<ChildOf>();
    }
    for entity in &windows {
        commands.entity(entity).despawn();
    }
    let root = commands
        .spawn((
            Window,
            GameModal,
            crate::bevy_shell::ui::window_layout::WindowLayer("outfit"),
            GlobalZIndex(175),
            sheet::styled(
                "outfit.window",
                Node {
                    position_type: PositionType::Absolute,
                    left: percent(15.),
                    top: percent(8.),
                    width: px(super::otui::OUTFIT[0]),
                    height: px(super::otui::OUTFIT[1]),
                    max_height: percent(96.),
                    flex_direction: FlexDirection::Column,
                    overflow: Overflow::scroll_y(),
                    ..default()
                },
            ),
            bevy::ui_widgets::ScrollArea,
            crate::bevy_shell::game_ui::dialog::RememberScroll("outfit", 0),
            crate::bevy_shell::game_ui::dialog::dialog_frame(skin.frame.clone()),
        ))
        .id();
    let title = group(
        &mut commands,
        root,
        (
            sheet::styled(
                "outfit.title",
                Node {
                    position_type: PositionType::Absolute,
                    justify_content: JustifyContent::Center,
                    align_items: AlignItems::Center,
                    ..default()
                },
            ),
            source::DialogCaption,
            Pickable::IGNORE,
            sheet::background("outfit.title"),
        ),
    );
    commands.entity(title).with_child(source::text(
        caption("Customise Character"),
        source::font(skin.font.clone(), false),
    ));
    let body = group(
        &mut commands,
        root,
        sheet::styled(
            "outfit.body",
            Node {
                flex_shrink: 0.,
                ..default()
            },
        ),
    );
    let left = group(
        &mut commands,
        body,
        sheet::styled(
            "outfit.left",
            Node {
                flex_direction: FlexDirection::Column,
                ..default()
            },
        ),
    );
    let top = layout::panel(&mut commands, &skin, left, "Preview", 469., 220., true);
    let controls = group(
        &mut commands,
        top,
        sheet::styled(
            "outfit.controls",
            Node {
                flex_direction: FlexDirection::Column,
                ..default()
            },
        ),
    );
    let scene = group(
        &mut commands,
        top,
        (
            sheet::styled(
                "outfit.preview",
                Node {
                    overflow: Overflow::clip(),
                    ..default()
                },
            ),
            sheet::border_color("outfit.preview"),
            sheet::background("outfit.preview"),
        ),
    );
    let bottom = group(
        &mut commands,
        left,
        sheet::styled("outfit.bottom", Node::default()),
    );
    let settings = layout::panel(&mut commands, &skin, bottom, "Configure", 130., 263., false);
    let appearance = layout::panel(
        &mut commands,
        &skin,
        bottom,
        "Change Appearance",
        335.,
        263.,
        false,
    );
    commands
        .entity(appearance)
        .entry::<Node>()
        .and_modify(|mut n| n.row_gap = px(2.));
    let right = group(
        &mut commands,
        body,
        sheet::styled(
            "outfit.right",
            Node {
                flex_direction: FlexDirection::Column,
                ..default()
            },
        ),
    );
    let filter = layout::panel(&mut commands, &skin, right, "Filter", 230., 50., true);
    layout::checkbox(
        &mut commands,
        &skin,
        filter,
        Action {
            generation,
            kind: Kind::Gallery(gallery::Action::Ownership),
        },
        "Only mine",
        !state.gallery.all,
        true,
    );
    if let Some(field) = retained {
        commands.entity(filter).add_child(field);
    } else {
        search::build(&mut commands, &skin, filter, &state.search);
    }
    let list = group(
        &mut commands,
        right,
        (
            sheet::styled("outfit.catalogue", Node::default()),
            sheet::border_color("outfit.catalogue"),
            sheet::background("outfit.catalogue"),
        ),
    );
    let catalogue_area = group(
        &mut commands,
        list,
        sheet::styled(
            "outfit.catalogue.rows",
            Node {
                flex_grow: 1.,
                min_width: px(0.),
                margin: UiRect::right(px(super::otui::SCROLL_W)),
                flex_direction: FlexDirection::Column,
                overflow: Overflow::scroll_y(),
                ..default()
            },
        ),
    );
    commands.entity(catalogue_area).try_insert((
        bevy::ui_widgets::ScrollArea,
        ScrollPosition::default(),
        super::dialog::RememberScroll(
            "outfit",
            if state.presets_tab {
                5
            } else if state.familiar_tab {
                6
            } else if state.mount_tab {
                4
            } else {
                3
            },
        ),
    ));
    super::hud_panes::scroll::spawn(&mut commands, list, None, catalogue_area);
    let labels = outfit_labels(&panel);
    let tabs = group(
        &mut commands,
        appearance,
        (
            sheet::styled(
                "outfit.tabs",
                Node {
                    height: px(if state.familiar.enabled { 90. } else { 86. }),
                    flex_shrink: 0.,
                    flex_direction: FlexDirection::Column,
                    row_gap: px(if state.familiar.enabled { 1. } else { 2. }),
                    padding: px(if state.familiar.enabled { 3. } else { 4. }).all(),
                    ..default()
                },
            ),
            sheet::background("outfit.tabs"),
        ),
    );
    let current_outfit = labels
        .get(panel.fields[0].as_str())
        .cloned()
        .unwrap_or_else(|| appearance_name(&panel.fields[0]));
    let current_mount = if panel.fields[2].is_empty() {
        caption("No mount").to_owned()
    } else {
        appearance_name(&panel.fields[2])
    };
    let current_familiar = state.familiar.chosen().unwrap_or_else(|| "-".into());
    for (kind, label, value, active) in [
        (
            Kind::PresetsTab,
            "Preset",
            state.preset.as_deref().unwrap_or("-"),
            state.presets_tab,
        ),
        (
            Kind::MountTab(false),
            "Outfit",
            current_outfit.as_str(),
            !state.presets_tab && !state.mount_tab && !state.familiar_tab,
        ),
        (
            Kind::MountTab(true),
            "Mount",
            current_mount.as_str(),
            !state.presets_tab && state.mount_tab,
        ),
        (
            Kind::FamiliarTab,
            "Familiar",
            current_familiar.as_str(),
            !state.presets_tab && state.familiar_tab,
        ),
    ] {
        if matches!(kind, Kind::FamiliarTab) && !state.familiar.enabled {
            continue;
        }
        // The tab label and selected value are distinct. Riding has its own checkbox.
        let id = button(&mut commands, &skin, tabs, generation, kind, caption(label));
        commands.entity(id).entry::<Node>().and_modify(|mut node| {
            node.justify_content = JustifyContent::SpaceBetween;
            node.padding = UiRect::horizontal(px(6.));
        });
        let value_cell = commands
            .spawn((
                Pickable::IGNORE,
                sheet::background("outfit.value"),
                sheet::border_color("outfit.value"),
                sheet::styled(
                    "outfit.value",
                    Node {
                        overflow: Overflow::clip(),
                        align_items: AlignItems::Center,
                        justify_content: JustifyContent::Center,
                        ..default()
                    },
                ),
            ))
            .with_child(source::text(
                value.to_owned(),
                source::font(skin.font.clone(), true),
            ))
            .id();
        commands.entity(id).add_child(value_cell);
        if active {
            mark_selected(&mut commands, id);
        }
    }
    if !state.mount_tab && !state.presets_tab && !state.familiar_tab {
        for key in outfits(&panel).into_iter().filter(|key| {
            search::matches(key, &state.search)
                || labels[*key]
                    .to_lowercase()
                    .contains(state.search.to_lowercase().trim())
        }) {
            let name = &labels[key];
            let option = button(
                &mut commands,
                &skin,
                catalogue_area,
                generation,
                Kind::Outfit(key.into()),
                name,
            );
            picture(&mut commands, option, outfit_look(&panel, key));
            if panel.fields[0] == key {
                mark_selected(&mut commands, option);
            }
        }
    }
    if let Some(catalogue) = &panel.catalogue {
        let permitted = catalogue
            .outfits
            .iter()
            .find(|o| o.key == panel.fields[0])
            .map_or(0, |o| o.permitted_addons);
        for bit in [1, 2] {
            let enabled = permitted & bit != 0;
            let checked = panel.fields[1].parse::<u8>().unwrap_or(0) & bit != 0;
            layout::checkbox(
                &mut commands,
                &skin,
                settings,
                Action {
                    generation,
                    kind: Kind::Addon(bit),
                },
                &format!("{} {bit}", caption("Addon")),
                checked,
                enabled,
            );
        }
        let parts = group(
            &mut commands,
            appearance,
            sheet::styled(
                "outfit.parts",
                Node {
                    justify_content: JustifyContent::Center,
                    flex_shrink: 0.,
                    ..default()
                },
            ),
        );
        let part = state.colour_part;
        for (index, label) in PARTS.iter().enumerate() {
            let label = caption(label);
            let caption = if part == index {
                format!("[{label}]")
            } else {
                label.to_string()
            };
            button(
                &mut commands,
                &skin,
                parts,
                generation,
                Kind::ColourPart(index),
                &caption,
            );
        }
        let selected = panel.fields[3]
            .split(',')
            .nth(part)
            .and_then(|v| v.parse::<usize>().ok());
        let palette = group(
            &mut commands,
            appearance,
            sheet::styled(
                "outfit.palette",
                Node {
                    display: Display::Grid,
                    grid_template_columns: RepeatedGridTrack::px(19, 15.),
                    align_self: AlignSelf::Center,
                    flex_shrink: 0.,
                    ..default()
                },
            ),
        );
        for (index, rgb) in catalogue.palette.iter().enumerate() {
            let cell = commands
                .spawn((
                    Name::new(format!("{} {index}", PARTS[part])),
                    bevy::ui_widgets::Button,
                    Action {
                        generation,
                        kind: Kind::Colour(part, index),
                    },
                    sheet::layout("outfit.palette.cell", Node::default()),
                    BorderColor::all(if selected == Some(index) {
                        Color::WHITE
                    } else {
                        Color::srgb_u8(22, 22, 22)
                    }),
                    BackgroundColor(Color::srgb_u8(rgb[0], rgb[1], rgb[2])),
                ))
                .observe(activate)
                .id();
            commands.entity(palette).add_child(cell);
        }
        if state.mount_tab && !state.presets_tab {
            let no_mount = button(
                &mut commands,
                &skin,
                catalogue_area,
                generation,
                Kind::Mount(String::new()),
                "No mount",
            );
            if panel.fields[2].is_empty() {
                mark_selected(&mut commands, no_mount);
            }
        }
        let riding = state.preset_riding.or_else(|| play.link.riding());
        layout::checkbox(
            &mut commands,
            &skin,
            settings,
            Action {
                generation,
                kind: Kind::Riding,
            },
            "Ride",
            riding.unwrap_or(false),
            riding.is_some(),
        );
        if state.mount_tab && !state.presets_tab {
            let looks = state
                .artwork
                .as_ref()
                .and_then(|art| art.mounts.clone())
                .or_else(|| state.metadata.clone())
                .filter(|m| m.digest == catalogue.context.cosmetics_digest);
            for key in catalogue
                .mounts
                .iter()
                .filter(|key| search::matches(key, &state.search))
            {
                let option = button(
                    &mut commands,
                    &skin,
                    catalogue_area,
                    generation,
                    Kind::Mount(key.clone()),
                    &appearance_name(key),
                );
                let look = looks.as_ref().and_then(|m| m.mounts.get(key).copied());
                picture(&mut commands, option, look);
                if &panel.fields[2] == key {
                    mark_selected(&mut commands, option);
                }
            }
        }
    }
    if let Some(art) = &state.artwork {
        state.metadata = art.mounts.clone();
    }
    if !state.presets_tab {
        if state.familiar_tab {
            heading(&mut commands, &skin, catalogue_area, "Familiar");
            familiar::build(
                &mut commands,
                &skin,
                catalogue_area,
                generation,
                &state.familiar,
                &state.search,
            );
        }
        gallery::build(
            &mut commands,
            &skin,
            catalogue_area,
            generation,
            &state,
            &panel,
        );
    }
    heading(&mut commands, &skin, catalogue_area, "Presets");
    presets::build(
        &mut commands,
        &skin,
        catalogue_area,
        &owner,
        &panel,
        state.preset.as_deref(),
        retained_name,
    );
    if panel.preview().is_some() {
        let handle = state
            .image
            .get_or_insert_with(|| images.add(Image::default()))
            .clone();
        let picture = commands
            .spawn((
                ImageNode::new(handle),
                sheet::styled(
                    "outfit.preview.picture",
                    Node {
                        justify_content: JustifyContent::Center,
                        align_items: AlignItems::Start,
                        position_type: PositionType::Absolute,
                        top: px(-63.),
                        ..default()
                    },
                ),
            ))
            .id();
        state.gallery.attach_title(&mut commands, &skin, picture);
        commands.entity(scene).add_child(picture);
        if let Some(message) = &state.art_error {
            let label = commands
                .spawn(source::button_caption(
                    caption(message).to_owned(),
                    skin.font.clone(),
                ))
                .id();
            commands.entity(settings).add_child(label);
        }
    }
    layout::portrait_controls(&mut commands, &skin, scene, generation, &state);
    let layers = state.playback.layers;
    for (action, label, checked) in [
        (
            Kind::Preview(animation::Control::Floor),
            if layers.floor {
                "Hide floor"
            } else {
                "Show floor"
            },
            layers.floor,
        ),
        (
            Kind::Preview(animation::Control::Character),
            if layers.character {
                "Hide character"
            } else {
                "Show character"
            },
            layers.character,
        ),
        (
            Kind::Preview(animation::Control::Mount),
            if layers.mount {
                "Hide mount"
            } else {
                "Show mount"
            },
            layers.mount,
        ),
        (Kind::Bars, "Show bars", state.show_bars),
    ] {
        layout::checkbox(
            &mut commands,
            &skin,
            controls,
            Action {
                generation,
                kind: action,
            },
            label,
            checked,
            true,
        );
    }
    group(
        &mut commands,
        root,
        (
            sheet::styled(
                "outfit.separator",
                Node {
                    flex_shrink: 0.,
                    ..default()
                },
            ),
            sheet::border_color("outfit.separator"),
            sheet::background("outfit.separator"),
            crate::bevy_shell::local_art::skin::Dress::Groove,
        ),
    );
    let footer = group(
        &mut commands,
        root,
        sheet::styled(
            "outfit.footer",
            Node {
                flex_shrink: 0.,
                align_items: AlignItems::Center,
                ..default()
            },
        ),
    );
    let preview = commands
        .spawn(source::button_caption(
            format!(
                "{}: {} / {}\n{}",
                caption("Preview"),
                labels
                    .get(panel.fields[0].as_str())
                    .cloned()
                    .unwrap_or_else(|| appearance_name(&panel.fields[0])),
                if panel.fields[2].is_empty() {
                    caption("No mount").to_owned()
                } else {
                    format!(
                        "{}: {}",
                        caption("Mount"),
                        appearance_name(&panel.fields[2])
                    )
                },
                // The familiar tab tells its own refusal.
                caption(
                    state
                        .familiar
                        .error()
                        .filter(|_| !state.familiar_tab)
                        .or(state.preset_refusal)
                        .unwrap_or(panel.feedback.as_str())
                )
            ),
            skin.font.clone(),
        ))
        .id();
    commands.entity(preview).try_insert(sheet::styled(
        "outfit.status",
        Node {
            flex_grow: 1.,
            min_width: px(0.),
            ..default()
        },
    ));
    commands.entity(footer).add_child(preview);
    button(&mut commands, &skin, footer, generation, Kind::Ok, "OK");
    button(
        &mut commands,
        &skin,
        footer,
        generation,
        Kind::Close,
        "Cancel",
    );
    state.dirty = false;
    state.playback.invalidate();
    state.rendered = Some((generation, panel));
}
use super::outfit_preview as preview;

pub mod actions;

use actions::{activate, edit, send};

pub mod labels;
use labels::{appearance_name, caption, outfit_labels};
