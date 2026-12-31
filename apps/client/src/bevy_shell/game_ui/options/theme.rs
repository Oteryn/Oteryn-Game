//! The entry screens and the in-game chrome preview the same preferences draft.
use super::{HostOwner, OptionsDialog};
use crate::{
    bevy_shell::{
        game_ui::hud_panes::WidgetFrame,
        local_art::{
            LocalArt,
            skin::{FRAME, Original},
        },
        login::LoginDialog,
        selection::Picker,
    },
    play::InterfaceTheme,
};
use bevy::{
    prelude::*,
    ui::{Checked, Pressed},
};
use oteryn_client_ui_bevy as source;

mod live;
mod paint;
mod sheet;
pub(in crate::bevy_shell) use paint::{Drawn, Paint, Theme};
pub(in crate::bevy_shell) use sheet::Role;
use sheet::Sheet;

/// Shared roles that cover the `Paint` of an entry screen element in the other themes.
#[derive(Component, Clone, Copy)]
pub(in crate::bevy_shell) enum Surface {
    Header,
    Panel,
    Inset,
    Button,
    Selected,
    Primary,
}
#[derive(Component, Clone, Copy)]
pub(in crate::bevy_shell) enum Ink {
    Text,
    Muted,
    Accent,
    OnPrimary,
}

#[derive(Component)]
struct OriginalSurface {
    fill: Option<BackgroundColor>,
    gradient: Option<BackgroundGradient>,
    edge: Option<BorderColor>,
}
#[derive(Component)]
struct OriginalInk {
    base: Color,
    painted: Color,
}

pub(super) fn install(app: &mut App) {
    app.init_resource::<paint::Palette>().add_systems(
        Update,
        (
            live::receive,
            select,
            paint::repaint,
            (frames, surfaces, inks),
        )
            .chain()
            .after(super::projection::project),
    );
    live::install(app);
}

fn select(owner: NonSend<HostOwner>, mut palette: ResMut<paint::Palette>) {
    let theme = active(&owner);
    if palette.theme != theme {
        palette.theme = theme;
    }
}

pub(super) fn choices(
    commands: &mut Commands,
    parent: Entity,
    skins: &crate::bevy_shell::ui::Skins,
    current: InterfaceTheme,
) {
    super::section::label(commands, parent, skins, tr!("Interface Theme"));
    let group = commands
        .spawn((
            Node {
                flex_wrap: FlexWrap::Wrap,
                column_gap: px(5.),
                row_gap: px(4.),
                ..default()
            },
            ChildOf(parent),
        ))
        .id();
    for (index, (theme, name)) in [
        (InterfaceTheme::Oteryn, "Oteryn"),
        (InterfaceTheme::Soft, tr!("Soft")),
        (InterfaceTheme::Classic, tr!("Classic")),
    ]
    .into_iter()
    .enumerate()
    {
        let button = super::widgets::button(
            commands,
            skins,
            name,
            116.,
            super::Control::Select("interface.theme", index),
            &format!("interface.theme.{index}"),
        );
        commands.entity(button).try_insert(ChildOf(group));
        if theme == current {
            commands.entity(button).try_insert(Checked);
        }
        let sample = commands
            .spawn((
                Node {
                    position_type: PositionType::Absolute,
                    left: px(5.),
                    top: px(4.),
                    width: px(15.),
                    height: px(10.),
                    border: UiRect::all(px(1.)),
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
                paint::Swatch(theme, Role::Panel),
                Pickable::IGNORE,
                ChildOf(button),
            ))
            .id();
        commands.spawn((
            Node {
                height: px(3.),
                width: percent(100.),
                ..default()
            },
            paint::Swatch(theme, Role::Accent),
            Pickable::IGNORE,
            ChildOf(sample),
        ));
    }
}

fn active(owner: &HostOwner) -> InterfaceTheme {
    owner
        .preferences_draft()
        .unwrap_or(&owner.settings.preferences)
        .miscellaneous
        .interface_theme
}
type Roots = Or<(
    With<OptionsDialog>,
    With<WidgetFrame>,
    With<LoginDialog>,
    With<Picker>,
)>;
fn in_scope(entity: Entity, parents: &Query<&ChildOf>, roots: &Query<(), Roots>) -> bool {
    std::iter::once(entity)
        .chain(parents.iter_ancestors(entity))
        .any(|e| roots.contains(e))
}

impl Surface {
    fn role(self) -> Role {
        match self {
            Self::Header => Role::Header,
            Self::Panel => Role::Panel,
            Self::Inset => Role::Inset,
            Self::Button => Role::Button,
            Self::Selected => Role::Selected,
            Self::Primary => Role::Primary,
        }
    }
}
impl Ink {
    fn color(self, sheet: &Sheet, theme: InterfaceTheme) -> Color {
        let role = match self {
            Self::Text => Role::Text,
            Self::Muted => Role::Muted,
            Self::Accent => Role::Accent,
            Self::OnPrimary => Role::OnPrimary,
        };
        sheet.style(theme, role).text()
    }
}

/// Shared frames with the state that picks their palette.
type ThemedFrames<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static ImageNode,
        Has<WidgetFrame>,
        Has<super::super::install::OtuiDialog>,
        Has<source::ButtonImages>,
        Has<Pressed>,
        Has<Checked>,
        Option<&'static source::FramePalette>,
        Option<&'static Original>,
    ),
    (
        With<source::Frame>,
        Without<crate::bevy_shell::game_ui::analyser::Selector>,
    ),
>;

/// The player's own window pictures replace the default theme's flat frames and their ink.
fn framed(theme: InterfaceTheme, local: Option<&LocalArt>) -> InterfaceTheme {
    if theme == InterfaceTheme::Oteryn && local.is_some_and(|art| art.known(FRAME).is_some()) {
        InterfaceTheme::Classic
    } else {
        theme
    }
}

#[allow(clippy::too_many_arguments)] // One system reads every surface of the theme.
fn frames(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    palette: Theme,
    skins: Option<Res<crate::bevy_shell::ui::Skins>>,
    local: Option<Res<LocalArt>>,
    parents: Query<&ChildOf>,
    roots: Query<(), Roots>,
    frames: ThemedFrames,
) {
    let Some(skins) = skins else { return };
    let theme = framed(active(&owner), local.as_deref());
    let sheet = palette.sheet();
    for (entity, image, widget, dialog, button, pressed, checked, former, original) in &frames {
        let image = original.map_or(&image.image, |original| &original.0);
        if theme == InterfaceTheme::Classic {
            // Only undo palettes owned by this theme. HUD controls such as the
            // analyser selector supply their own palette even in classic mode.
            if former.is_some() && in_scope(entity, &parents, &roots) {
                commands.entity(entity).remove::<source::FramePalette>();
            }
            continue;
        }
        let role = if button {
            Surface::Button
        } else if widget || dialog || *image == skins.frame {
            Surface::Panel
        } else if *image == skins.inset {
            Surface::Inset
        } else {
            continue;
        };
        let selected = button && (pressed || checked);
        let style = |surface: Surface| sheet.style(theme, surface.role());
        let shown = style(if selected { Surface::Selected } else { role });
        let highlight = if selected {
            shown.edge()
        } else {
            style(Surface::Header).fill()
        };
        let palette = source::FramePalette {
            fill: shown.fill(),
            highlight,
            shadow: shown.edge(),
            ink: Ink::Text.color(sheet, theme),
            muted_ink: Ink::Muted.color(sheet, theme),
        };
        if former != Some(&palette) && in_scope(entity, &parents, &roots) {
            commands.entity(entity).try_insert(palette);
        }
    }
}

// The picker already supplies a classic surface, including pressed edges,
// gradients, disabled ink and semantic colours. Soft still overrides it.
fn picker_default(
    theme: InterfaceTheme,
    entity: Entity,
    parents: &Query<&ChildOf>,
    pickers: &Query<(), With<Picker>>,
) -> bool {
    theme == InterfaceTheme::Classic
        && std::iter::once(entity)
            .chain(parents.iter_ancestors(entity))
            .any(|e| pickers.contains(e))
}

/// Themed surfaces with their current and original paint.
type ThemedSurfaces<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        Ref<'static, Surface>,
        Option<&'static BackgroundColor>,
        Option<&'static BackgroundGradient>,
        Option<&'static BorderColor>,
        Option<&'static OriginalSurface>,
    ),
>;

fn surfaces(
    mut commands: Commands,
    parents: Query<&ChildOf>,
    pickers: Query<(), With<Picker>>,
    owner: NonSend<HostOwner>,
    palette: Theme,
    mut last: Local<Option<InterfaceTheme>>,
    query: ThemedSurfaces,
) {
    let theme = active(&owner);
    let changed = last.replace(theme) != Some(theme) || palette.changed();
    for (entity, role, fill, gradient, border, original) in &query {
        if !changed && !role.is_changed() {
            continue;
        }
        let restore =
            theme == InterfaceTheme::Oteryn || picker_default(theme, entity, &parents, &pickers);
        let mut entity = commands.entity(entity);
        if restore {
            if let Some(original) = original {
                if let Some(value) = original.fill {
                    entity.try_insert(value);
                } else {
                    entity.remove::<BackgroundColor>();
                }
                if let Some(value) = &original.gradient {
                    entity.try_insert(value.clone());
                }
                if let Some(value) = original.edge {
                    entity.try_insert(value);
                }
                entity.remove::<OriginalSurface>();
            }
            continue;
        }
        if original.is_none() {
            entity.try_insert(OriginalSurface {
                fill: fill.copied(),
                gradient: gradient.cloned(),
                edge: border.copied(),
            });
        }
        let style = palette.sheet().style(theme, role.role());
        entity
            .try_insert(BackgroundColor(style.fill()))
            .remove::<BackgroundGradient>();
        if border.is_some() {
            entity.try_insert(style.border());
        }
    }
}

/// Texts outside button captions with their current and original ink.
type ThemedTexts<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        Option<Ref<'static, Ink>>,
        &'static mut TextColor,
        Option<&'static OriginalInk>,
    ),
    Without<source::ButtonCaption>,
>;

#[allow(clippy::too_many_arguments)] // Ink scope depends on pickers, dialog roots, frames and the palette.
fn inks(
    mut commands: Commands,
    pickers: Query<(), With<Picker>>,
    owner: NonSend<HostOwner>,
    palette: Theme,
    parents: Query<&ChildOf>,
    roots: Query<(), Roots>,
    frame_parents: Query<(), With<source::Frame>>,
    local: Option<Res<LocalArt>>,
    mut last: Local<Option<InterfaceTheme>>,
    mut texts: ThemedTexts,
) {
    let theme = active(&owner);
    let changed = last.replace(theme) != Some(theme) || palette.changed();
    let ink = Ink::Text.color(palette.sheet(), theme);
    let plain = framed(theme, local.as_deref());
    for (entity, role, mut text, original) in &mut texts {
        if !changed && !text.is_changed() && !role.as_ref().is_some_and(|role| role.is_changed()) {
            continue;
        }
        if let Some(role) = role {
            if theme == InterfaceTheme::Oteryn || picker_default(theme, entity, &parents, &pickers)
            {
                if let Some(original) = original {
                    text.set_if_neq(TextColor(original.base));
                    commands.entity(entity).remove::<OriginalInk>();
                }
            } else {
                let painted = role.color(palette.sheet(), theme);
                if original.is_none() {
                    let base = text.0;
                    commands
                        .entity(entity)
                        .try_insert(OriginalInk { base, painted });
                }
                text.set_if_neq(TextColor(painted));
            }
        } else if let Some(original) = original {
            if text.0 != original.base && text.0 != original.painted {
                commands.entity(entity).remove::<OriginalInk>();
                continue;
            }
            if plain == InterfaceTheme::Classic {
                text.set_if_neq(TextColor(original.base));
                commands.entity(entity).remove::<OriginalInk>();
            } else {
                if original.painted != ink {
                    commands.entity(entity).try_insert(OriginalInk {
                        base: original.base,
                        painted: ink,
                    });
                }
                text.set_if_neq(TextColor(ink));
            }
        } else if plain != InterfaceTheme::Classic
            && text.0 == source::TEXT_COLOR
            && in_scope(entity, &parents, &roots)
            && parents
                .iter_ancestors(entity)
                .any(|p| frame_parents.contains(p))
        {
            commands.entity(entity).try_insert(OriginalInk {
                base: text.0,
                painted: ink,
            });
            text.set_if_neq(TextColor(ink));
        }
    }
}

#[cfg(test)]
pub(in crate::bevy_shell) fn embedded_fill(role: Role) -> Color {
    sheet::embedded().style(InterfaceTheme::Oteryn, role).fill()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bevy_shell::game_ui::options::{Control, Page, activate, tests::app};
    use bevy::ui_widgets::Activate;
    fn rgb(v: u32) -> Color {
        Color::srgb_u8((v >> 16) as u8, (v >> 8) as u8, v as u8)
    }
    impl Surface {
        fn color(self, theme: InterfaceTheme) -> Color {
            sheet::embedded().style(theme, self.role()).fill()
        }
    }

    #[test]
    fn classic_restores_private_frames_and_leaves_unrelated_frames_alone()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut app = app(Page::Interface, None)?;
        app.world_mut()
            .non_send_mut::<HostOwner>()
            .edit_preferences(|p| p.miscellaneous.interface_theme = InterfaceTheme::Oteryn);
        let images = source::ButtonImages {
            up: default(),
            down: default(),
        };
        app.insert_resource(crate::bevy_shell::ui::Skins {
            buttons: images.clone(),
            checked: default(),
            unchecked: default(),
            frame: default(),
            inset: default(),
            font: default(),
        })
        .add_systems(Update, frames);
        let root = app.world_mut().spawn((OptionsDialog, Node::default())).id();
        let scoped = app
            .world_mut()
            .spawn((source::button(images.clone(), 60.), ChildOf(root)))
            .id();
        let unrelated = app.world_mut().spawn(source::button(images, 60.)).id();
        app.update();
        assert_eq!(
            app.world()
                .get::<source::FramePalette>(scoped)
                .ok_or("missing Oteryn palette")?
                .fill,
            Surface::Button.color(InterfaceTheme::Oteryn)
        );
        assert!(app.world().get::<source::FramePalette>(unrelated).is_none());
        let custom = *app
            .world()
            .get::<source::FramePalette>(scoped)
            .ok_or("custom palette")?;
        app.world_mut().entity_mut(unrelated).insert(custom);
        app.world_mut().entity_mut(scoped).insert(Checked);
        app.world_mut()
            .non_send_mut::<HostOwner>()
            .edit_preferences(|p| p.miscellaneous.interface_theme = InterfaceTheme::Soft);
        app.update();
        assert_eq!(
            app.world()
                .get::<source::FramePalette>(scoped)
                .ok_or("missing active swatch")?
                .fill,
            Surface::Selected.color(InterfaceTheme::Soft)
        );
        app.world_mut()
            .non_send_mut::<HostOwner>()
            .edit_preferences(|p| p.miscellaneous.interface_theme = InterfaceTheme::Classic);
        app.update();
        assert!(app.world().get::<source::FramePalette>(scoped).is_none());
        assert!(app.world().get::<source::Frame>(scoped).is_some());
        assert!(app.world().get::<source::FramePalette>(unrelated) == Some(&custom));
        Ok(())
    }

    #[test]
    fn preview_cancel_apply_and_reload_use_the_same_theme() -> Result<(), Box<dyn std::error::Error>>
    {
        let directory = tempfile::tempdir()?;
        let path = directory.path().join("prefs.json");
        let mut app = app(Page::Interface, Some(path.clone()))?;
        app.add_systems(Update, (surfaces, inks));
        let base = BackgroundColor(rgb(0x3e3e3b));
        let panel = app.world_mut().spawn((Surface::Panel, base)).id();
        let base_text = TextColor(rgb(0xece7da));
        let text = app.world_mut().spawn((Ink::Text, base_text)).id();
        let control = |app: &mut App, control| {
            let entity = app.world_mut().spawn(control).observe(activate).id();
            app.world_mut().trigger(Activate { entity });
            app.update();
        };
        control(&mut app, Control::Select("interface.theme", 1));
        assert_eq!(
            app.world().get::<BackgroundColor>(panel),
            Some(&BackgroundColor(rgb(0xe6ebe4)))
        );
        assert_eq!(
            app.world().get::<TextColor>(text),
            Some(&TextColor(rgb(0x24352f)))
        );
        control(&mut app, Control::Cancel);
        assert_eq!(app.world().get::<BackgroundColor>(panel), Some(&base));
        assert_eq!(
            app.world().get::<TextColor>(text),
            Some(&TextColor(
                Ink::Text.color(sheet::embedded(), InterfaceTheme::Classic)
            ))
        );
        app.world_mut().non_send_mut::<HostOwner>().open_graphics();
        let generation = app.world().non_send::<HostOwner>().generation();
        app.world_mut()
            .resource_mut::<super::super::OptionsState>()
            .generation = Some(generation);
        control(&mut app, Control::Select("interface.theme", 2));
        control(&mut app, Control::Apply);
        let mut restored = crate::play::SettingsState::new(Some(path));
        assert_eq!(
            restored.preferences.miscellaneous.interface_theme,
            InterfaceTheme::Classic
        );
        restored.select_character(Some([1; 16]));
        assert_eq!(
            restored.preferences.miscellaneous.interface_theme,
            InterfaceTheme::Classic
        );
        restored.select_character(None);
        assert_eq!(
            restored.preferences.miscellaneous.interface_theme,
            InterfaceTheme::Classic
        );
        assert_eq!(
            app.world().get::<BackgroundColor>(panel),
            Some(&BackgroundColor(rgb(0x3e3e3b)))
        );
        Ok(())
    }

    fn sources(path: &std::path::Path, found: &mut Vec<std::path::PathBuf>) -> std::io::Result<()> {
        for entry in std::fs::read_dir(path)? {
            let path = entry?.path();
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            if name.contains("tests") {
                continue;
            }
            if path.is_dir() {
                sources(&path, found)?;
            } else if name.ends_with(".rs") {
                found.push(path);
            }
        }
        Ok(())
    }

    /// The transparent `BackgroundColor::default()` and the toolkit's `source::TEXT_COLOR` stay.
    #[test]
    fn entry_screens_hold_no_literal_colours() -> Result<(), Box<dyn std::error::Error>> {
        let shell = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/bevy_shell");
        let mut files = vec![shell.join("login.rs"), shell.join("selection.rs")];
        sources(&shell.join("login"), &mut files)?;
        sources(&shell.join("selection"), &mut files)?;
        assert!(files.len() > 15, "the source folders moved");
        let mut literals = Vec::new();
        for file in files {
            for (number, line) in std::fs::read_to_string(&file)?.lines().enumerate() {
                // `Color::` names a colour, `BackgroundColor::` and `BorderColor::` do not.
                let named = line.match_indices("Color::").any(|(at, _)| {
                    !line[..at].ends_with(|c: char| c.is_alphanumeric() || c == '_')
                });
                let built = [
                    "srgb",
                    "Srgb",
                    "LinearRgba",
                    "linear_rgb",
                    "Hsla",
                    "Hsva",
                    "Hwba",
                    "Laba",
                    "Lcha",
                    "Oklab",
                    "Oklch",
                    "Xyza",
                    "hsl",
                    "palettes::",
                    "ColorStop",
                    "LinearGradient",
                    "RadialGradient",
                    "ConicGradient",
                ]
                .iter()
                .any(|word| line.contains(word));
                if named || built {
                    literals.push(format!("{}:{}", file.display(), number + 1));
                }
            }
        }
        assert!(literals.is_empty(), "literal colours: {literals:#?}");
        Ok(())
    }
}
