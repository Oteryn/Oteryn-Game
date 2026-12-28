//! Components that take their colours from the active theme when inserted and when it changes.
use super::sheet::{Role, Sheet, Style, embedded};
use crate::play::InterfaceTheme;
use bevy::{
    color::Alpha,
    ecs::{lifecycle::HookContext, system::SystemParam, world::DeferredWorld},
    prelude::*,
    ui::widget::TextShadow,
};
use std::sync::Arc;

#[derive(Resource, Clone)]
pub(in crate::bevy_shell) struct Palette {
    pub(super) sheet: Arc<Sheet>,
    pub(super) theme: InterfaceTheme,
}
impl Default for Palette {
    fn default() -> Self {
        Self {
            sheet: embedded().clone(),
            theme: InterfaceTheme::default(),
        }
    }
}

/// Read access for code that picks a colour by state. Without the theme systems it reads the
/// embedded file.
#[derive(SystemParam)]
pub(in crate::bevy_shell) struct Theme<'w> {
    palette: Option<Res<'w, Palette>>,
}
impl Theme<'_> {
    pub(super) fn sheet(&self) -> &Sheet {
        self.palette
            .as_deref()
            .map_or_else(|| embedded().as_ref(), |palette| palette.sheet.as_ref())
    }
    pub(super) fn changed(&self) -> bool {
        self.palette.as_ref().is_some_and(|p| p.is_changed())
    }
    fn style(&self, role: Role) -> &Style {
        let theme = self.palette.as_deref().map(|p| p.theme);
        self.sheet().style(theme.unwrap_or_default(), role)
    }
    pub(in crate::bevy_shell) fn fill(&self, role: Role) -> Color {
        self.style(role).fill()
    }
    pub(in crate::bevy_shell) fn border(&self, role: Role) -> BorderColor {
        self.style(role).border()
    }
    pub(in crate::bevy_shell) fn shadow(&self, role: Role) -> Color {
        self.style(role).shadow()
    }
}

/// The fill, gradient, border and box shadow colours of a node.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
#[component(on_insert = paint)]
pub(in crate::bevy_shell) struct Paint(pub(in crate::bevy_shell) Role);

/// The colour of a text, with its text shadow, or the tint of an image.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
#[component(on_insert = draw)]
pub(in crate::bevy_shell) struct Drawn {
    role: Role,
    opacity: f32,
}
impl Drawn {
    pub(in crate::bevy_shell) fn new(role: Role) -> Self {
        Self { role, opacity: 1. }
    }
    pub(in crate::bevy_shell) fn faded(role: Role, opacity: u8) -> Self {
        Self {
            role,
            opacity: f32::from(opacity) / 255.,
        }
    }
}

/// A sample of one named theme, whichever theme is active.
#[derive(Component, Clone, Copy)]
#[component(on_insert = sample)]
pub(super) struct Swatch(pub(super) InterfaceTheme, pub(super) Role);

fn palette(world: &World) -> Palette {
    world.get_resource::<Palette>().cloned().unwrap_or_default()
}

fn paint(mut world: DeferredWorld, context: HookContext) {
    let entity = context.entity;
    world.commands().queue(move |world: &mut World| {
        let Some(&Paint(role)) = world.get::<Paint>(entity) else {
            return;
        };
        let palette = palette(world);
        let style = palette.sheet.style(palette.theme, role);
        let Ok(mut node) = world.get_entity_mut(entity) else {
            return;
        };
        // The colours below are the base that the shared surface roles cover and restore.
        node.remove::<super::OriginalSurface>();
        if role.has_face() {
            node.insert(BackgroundColor(style.fill()));
            if let Some(gradient) = style.gradient() {
                node.insert(gradient);
            } else {
                node.remove::<BackgroundGradient>();
            }
        }
        if role.has_border() {
            node.insert(style.border());
        }
        if let Some(mut shadows) = node.get_mut::<BoxShadow>() {
            for (shadow, color) in shadows.0.iter_mut().zip(&style.shadow) {
                shadow.color = color.0;
            }
        }
    });
}

fn draw(mut world: DeferredWorld, context: HookContext) {
    let entity = context.entity;
    world.commands().queue(move |world: &mut World| {
        let Some(&Drawn { role, opacity }) = world.get::<Drawn>(entity) else {
            return;
        };
        let palette = palette(world);
        let color = palette.sheet.style(palette.theme, role).text();
        let color = color.with_alpha(color.alpha() * opacity);
        let shade = palette.sheet.style(palette.theme, Role::TextShadow);
        let Ok(mut node) = world.get_entity_mut(entity) else {
            return;
        };
        node.remove::<super::OriginalInk>();
        if let Some(mut text) = node.get_mut::<TextColor>() {
            text.0 = color;
        }
        if let Some(mut image) = node.get_mut::<ImageNode>() {
            image.color = color;
        }
        if let Some(mut shadow) = node.get_mut::<TextShadow>() {
            shadow.color = shade.shadow();
        }
    });
}

fn sample(mut world: DeferredWorld, context: HookContext) {
    let entity = context.entity;
    world.commands().queue(move |world: &mut World| {
        let Some(&Swatch(theme, role)) = world.get::<Swatch>(entity) else {
            return;
        };
        let palette = palette(world);
        let style = palette.sheet.style(theme, role);
        let fill = style.fill.or(style.text).map_or(Color::NONE, |c| c.0);
        if let Ok(mut node) = world.get_entity_mut(entity) {
            node.insert((BackgroundColor(fill), style.border()));
        }
    });
}

/// Inserting the component again runs its hook with the new colours.
pub(super) fn repaint(
    mut commands: Commands,
    theme: Theme,
    painted: Query<(Entity, &Paint)>,
    drawn: Query<(Entity, &Drawn)>,
    samples: Query<(Entity, &Swatch)>,
) {
    if !theme.changed() {
        return;
    }
    for (entity, role) in &painted {
        commands.entity(entity).try_insert(*role);
    }
    for (entity, role) in &drawn {
        commands.entity(entity).try_insert(*role);
    }
    for (entity, sample) in &samples {
        commands.entity(entity).try_insert(*sample);
    }
}
