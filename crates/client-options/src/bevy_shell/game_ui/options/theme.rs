//! The entry screens and the in-game chrome preview the same preferences draft.
use super::{HostOwner, OptionsDialog};
use crate::{
    bevy_shell::{
        game_ui::{CharacterPicker as Picker, LoginDialog, hud_panes::WidgetFrame},
        local_art::{
            LocalArt,
            skin::{FRAME, Original},
        },
    },
    play::InterfaceTheme,
};
use bevy::{
    prelude::*,
    ui::{Checked, Pressed},
};
use oteryn_client_ui_bevy as source;

pub mod live;
mod paint;
pub mod sheet;
pub use paint::{Drawn, Paint, Theme};
pub use sheet::Role;
use sheet::Sheet;

/// Shared roles that cover the `Paint` of an entry screen element in the other themes.
#[derive(Component, Clone, Copy)]
pub enum Surface {
    Header,
    Panel,
    Inset,
    Button,
    Selected,
    Primary,
}
#[derive(Component, Clone, Copy)]
pub enum Ink {
    Text,
    Muted,
    Accent,
    OnPrimary,
}

#[derive(Component)]
pub struct OriginalSurface {
    pub fill: Option<BackgroundColor>,
    gradient: Option<BackgroundGradient>,
    edge: Option<BorderColor>,
}
#[derive(Component)]
pub struct OriginalInk {
    base: Color,
    painted: Color,
}

pub fn install(app: &mut App) {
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

pub fn choices(
    commands: &mut Commands,
    parent: Entity,
    skins: &crate::bevy_shell::ui::Skins,
    current: InterfaceTheme,
) {
    super::section::label(commands, parent, skins, tr!("Interface Theme"));
    let group = commands
        .spawn((
            crate::bevy_shell::ui::sheet::styled(
                "options.theme",
                Node {
                    flex_wrap: FlexWrap::Wrap,
                    ..default()
                },
            ),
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
                crate::bevy_shell::ui::sheet::styled(
                    "options.theme.sample",
                    Node {
                        position_type: PositionType::Absolute,
                        flex_direction: FlexDirection::Column,
                        ..default()
                    },
                ),
                paint::Swatch(theme, Role::Panel),
                Pickable::IGNORE,
                ChildOf(button),
            ))
            .id();
        commands.spawn((
            crate::bevy_shell::ui::sheet::styled(
                "options.theme.accent",
                Node {
                    width: percent(100.),
                    ..default()
                },
            ),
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
pub type Roots = Or<(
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
    pub fn role(self) -> Role {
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
    pub fn color(self, sheet: &Sheet, theme: InterfaceTheme) -> Color {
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
pub type ThemedFrames<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static ImageNode,
        Has<WidgetFrame>,
        Has<super::super::dialog::OtuiDialog>,
        Has<source::ButtonImages>,
        Has<Pressed>,
        Has<Checked>,
        Option<&'static source::FramePalette>,
        Option<&'static Original>,
    ),
    (
        With<source::Frame>,
        Without<crate::bevy_shell::game_ui::AnalyserSelector>,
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
pub fn frames(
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
pub type ThemedSurfaces<'w, 's> = Query<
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

pub fn surfaces(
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
pub type ThemedTexts<'w, 's> = Query<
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
pub fn inks(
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

#[cfg(any(test, feature = "test-support"))]
pub fn embedded_fill(role: Role) -> Color {
    sheet::embedded().style(InterfaceTheme::Oteryn, role).fill()
}
