//! The entry screens and the in-game chrome preview the same preferences draft.
use super::{HostOwner, OptionsDialog};
use crate::{
    bevy_shell::{game_ui::hud_panes::WidgetFrame, login::LoginDialog, selection::Picker},
    play::InterfaceTheme,
};
use bevy::{
    prelude::*,
    ui::{Checked, Pressed},
};
use oteryn_client_ui_bevy as source;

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
struct OriginalInk(Color);

pub(super) fn install(app: &mut App) {
    app.add_systems(
        Update,
        (frames, surfaces, inks).after(super::projection::project),
    );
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
                BackgroundColor(Surface::Panel.color(theme)),
                BorderColor::all(edge(theme)),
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
            BackgroundColor(Ink::Accent.color(theme)),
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
fn rgb(v: u32) -> Color {
    Color::srgb_u8((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

impl Surface {
    fn color(self, theme: InterfaceTheme) -> Color {
        use InterfaceTheme::*;
        let values = match theme {
            Oteryn => [0x1b2b23, 0x202e27, 0x14221c, 0x38483a, 0x3e4938, 0xd7ab64],
            Soft => [0xc8d6ca, 0xe6ebe4, 0xf4f6f0, 0xe0e8df, 0xbbd4c3, 0x355f51],
            Classic => [0x494945, 0x3e3e3b, 0x30302e, 0x50504d, 0x595955, 0x50504d],
        };
        rgb(values[self as usize])
    }
}
impl Ink {
    fn color(self, theme: InterfaceTheme) -> Color {
        use InterfaceTheme::*;
        let values = match theme {
            Oteryn => [0xeee9d9, 0xb9c0ad, 0xe6cf97, 0x2c2313],
            Soft => [0x24352f, 0x45594f, 0x28584d, 0xffffff],
            Classic => [0xecebe6, 0xc1c0b9, 0xf0d98c, 0xfff2b5],
        };
        rgb(values[self as usize])
    }
}
fn edge(theme: InterfaceTheme) -> Color {
    rgb(match theme {
        InterfaceTheme::Oteryn => 0x695f44,
        InterfaceTheme::Soft => 0x899c90,
        InterfaceTheme::Classic => 0x252523,
    })
}

fn frames(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    skins: Option<Res<crate::bevy_shell::ui::Skins>>,
    parents: Query<&ChildOf>,
    roots: Query<(), Roots>,
    frames: Query<
        (
            Entity,
            &ImageNode,
            Has<WidgetFrame>,
            Has<source::ButtonImages>,
            Has<Pressed>,
            Has<Checked>,
            Option<&source::FramePalette>,
        ),
        (
            With<source::Frame>,
            Without<crate::bevy_shell::game_ui::analyser::Selector>,
        ),
    >,
) {
    let Some(skins) = skins else { return };
    let theme = active(&owner);
    for (entity, image, widget, button, pressed, checked, former) in &frames {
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
        } else if widget || image.image == skins.frame {
            Surface::Panel
        } else if image.image == skins.inset {
            Surface::Inset
        } else {
            continue;
        };
        let selected = button && (pressed || checked);
        let fill = if selected {
            Surface::Selected.color(theme)
        } else {
            role.color(theme)
        };
        let highlight = if selected {
            edge(theme)
        } else {
            Surface::Header.color(theme)
        };
        let palette = source::FramePalette {
            fill,
            highlight,
            shadow: edge(theme),
            ink: Ink::Text.color(theme),
            muted_ink: Ink::Muted.color(theme),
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

fn surfaces(
    mut commands: Commands,
    parents: Query<&ChildOf>,
    pickers: Query<(), With<Picker>>,
    owner: NonSend<HostOwner>,
    mut last: Local<Option<InterfaceTheme>>,
    query: Query<(
        Entity,
        Ref<Surface>,
        Option<&BackgroundColor>,
        Option<&BackgroundGradient>,
        Option<&BorderColor>,
        Option<&OriginalSurface>,
    )>,
) {
    let theme = active(&owner);
    let changed = last.replace(theme) != Some(theme);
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
        entity
            .try_insert(BackgroundColor(role.color(theme)))
            .remove::<BackgroundGradient>();
        if border.is_some() {
            entity.try_insert(BorderColor::all(edge(theme)));
        }
    }
}

fn inks(
    mut commands: Commands,
    pickers: Query<(), With<Picker>>,
    owner: NonSend<HostOwner>,
    parents: Query<&ChildOf>,
    roots: Query<(), Roots>,
    frame_parents: Query<(), With<source::Frame>>,
    mut last: Local<Option<InterfaceTheme>>,
    mut texts: Query<
        (
            Entity,
            Option<Ref<Ink>>,
            &mut TextColor,
            Option<&OriginalInk>,
        ),
        Without<source::ButtonCaption>,
    >,
) {
    let theme = active(&owner);
    let changed = last.replace(theme) != Some(theme);
    for (entity, role, mut text, original) in &mut texts {
        if !changed && !text.is_changed() && !role.as_ref().is_some_and(|role| role.is_changed()) {
            continue;
        }
        if let Some(role) = role {
            if theme == InterfaceTheme::Oteryn || picker_default(theme, entity, &parents, &pickers)
            {
                if let Some(base) = original {
                    text.set_if_neq(TextColor(base.0));
                    commands.entity(entity).remove::<OriginalInk>();
                }
            } else {
                if original.is_none() {
                    commands.entity(entity).try_insert(OriginalInk(text.0));
                }
                text.set_if_neq(TextColor(role.color(theme)));
            }
        } else if let Some(base) = original {
            if text.0 != base.0
                && ![InterfaceTheme::Oteryn, InterfaceTheme::Soft]
                    .iter()
                    .any(|t| text.0 == Ink::Text.color(*t))
            {
                commands.entity(entity).remove::<OriginalInk>();
                continue;
            }
            if theme == InterfaceTheme::Classic {
                text.set_if_neq(TextColor(base.0));
                commands.entity(entity).remove::<OriginalInk>();
            } else {
                text.set_if_neq(TextColor(Ink::Text.color(theme)));
            }
        } else if theme != InterfaceTheme::Classic
            && text.0 == source::TEXT_COLOR
            && in_scope(entity, &parents, &roots)
            && parents
                .iter_ancestors(entity)
                .any(|p| frame_parents.contains(p))
        {
            commands.entity(entity).try_insert(OriginalInk(text.0));
            text.set_if_neq(TextColor(Ink::Text.color(theme)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bevy_shell::game_ui::options::{Control, Page, activate, tests::app};
    use bevy::ui_widgets::Activate;
    #[test]
    fn classic_restores_private_frames_and_leaves_unrelated_frames_alone()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut app = app(Page::Interface, None)?;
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
        let custom = *app.world().get::<source::FramePalette>(scoped).unwrap();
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
        let base = BackgroundColor(rgb(0x263628));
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
        assert_eq!(app.world().get::<TextColor>(text), Some(&base_text));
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
}
