//! Server-observed cooldowns above the console. No timer starts on local activation.
//! Reference: edubart/otclient dab86e610991092fe8b2471f7de55a7c986b3cd2,
//! modules/game_cooldown/{cooldown.lua,cooldown.otui}; Global manual §3.8.
use super::super::{otui, spell_art};
use super::*;
use crate::bevy_shell::ui::sheet;

fn group_glyph(icon: &CooldownIcon) -> Option<[u8; 7]> {
    if !icon.group {
        return None;
    }
    Some(match icon.label.as_str() {
        "Attack" => [3, 7, 14, 84, 56, 20, 32],
        "Healing" => [28, 28, 127, 127, 127, 28, 28],
        "Support" => [8, 28, 62, 107, 8, 28, 8],
        "Stance" => [62, 99, 85, 73, 34, 20, 8],
        "Special" => [8, 73, 42, 28, 42, 73, 8],
        _ => return None,
    })
}
use bevy::{
    picking::{Pickable, hover::Hovered},
    ui::widget::ImageNode,
};
use oteryn_client_ui::spell_action_bar::CooldownIcon;

#[derive(Component, Clone, Copy, PartialEq, Eq)]
struct Key(bool, u32);
#[derive(Component)]
struct Remaining;
#[derive(Component)]
struct Caption;
/// The line between the groups and the spells.
#[derive(Component)]
pub struct Line;

#[derive(bevy::ecs::system::SystemParam)]
pub struct Projection<'w, 's> {
    // This filter proves the root and fill Node queries are disjoint to Bevy.
    #[allow(clippy::type_complexity)]
    roots: Query<'w, 's, (Entity, &'static mut Node), (With<CooldownLine>, Without<Remaining>)>,
    icons: Query<'w, 's, (Entity, &'static Key, &'static Children, &'static mut Hint)>,
    images: Query<'w, 's, &'static mut ImageNode>,
    fills: Query<'w, 's, (&'static mut Node, &'static mut BackgroundGradient), With<Remaining>>,
    captions: Query<'w, 's, &'static mut Text, With<Caption>>,
    own: Option<Res<'w, super::super::art::LocalIcons>>,
    lines: Query<'w, 's, (), With<Line>>,
}

pub fn project(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    skins: Res<Skins>,
    assets: Res<AssetServer>,
    catalog: Option<Res<crate::bevy_shell::ui::OptionalArt>>,
    mut loaded_images: ResMut<Assets<Image>>,
    mut ui: Projection,
) {
    let Some((root, mut container)) = ui.roots.iter_mut().next() else {
        return;
    };
    let icons = owner
        .play
        .as_ref()
        .map_or_else(Vec::new, |play| play.link.cooldown_bar_icons());
    let display = if icons.is_empty() {
        Display::None
    } else {
        Display::Flex
    };
    if container.display != display {
        container.display = display;
    }
    for (entity, key, _, _) in &ui.icons {
        if !icons.iter().any(|icon| *key == Key(icon.group, icon.id)) {
            commands.entity(entity).despawn();
        }
    }
    for (_, key, _, mut hint) in &mut ui.icons {
        if let Some(icon) = icons.iter().find(|icon| *key == Key(icon.group, icon.id)) {
            Hint::show(&mut hint, cooldown_hint(icon, polish()));
        }
    }
    if ui.lines.is_empty() {
        commands.spawn((
            Line,
            sheet::named("cooldown.line"),
            sheet::background("cooldown.line"),
            sheet::border_color("cooldown.line"),
            Pickable::IGNORE,
            ChildOf(root),
        ));
    }
    for (place, icon) in icons.iter().enumerate() {
        let key = Key(icon.group, icon.id);
        if let Some((_, _, children, _)) = ui
            .icons
            .iter()
            .find(|(_, candidate, _, _)| **candidate == key)
        {
            let artwork = children
                .iter()
                .filter_map(|child| ui.images.get(child).ok())
                .any(|image| loaded_images.contains(image.image.id()));
            for child in children.iter() {
                if let Ok(mut image) = ui.images.get_mut(child) {
                    // A spell keeps its own cell; the state picks the cell of a group.
                    let next = image
                        .rect
                        .and_then(|cell| group_rect(icon).or((!icon.group).then_some(cell)));
                    let color = picture_color(icon);
                    if image.rect != next || image.color != color {
                        image.rect = next;
                        image.color = color;
                    }
                }
                if let Ok((mut node, mut shade)) = ui.fills.get_mut(child) {
                    let display = sweep_display(icon);
                    if node.display != display {
                        node.display = display;
                    }
                    shade.set_if_neq(sweep(icon.overlay_per_mille, SWEEP));
                }
                if let Ok(mut text) = ui.captions.get_mut(child) {
                    let next = caption(icon, artwork);
                    if text.0 != next {
                        text.0 = next;
                    }
                }
            }
        } else {
            let has_sheet = || {
                catalog
                    .as_ref()
                    .is_none_or(|c| c.contains("images/game/spells/cooldowns.png"))
            };
            let picture = if let Some(own) = own_picture(ui.own.as_deref(), icon) {
                Some((own, None))
            } else if let Some(cell) = (!icon.group)
                .then(|| owner.play.as_ref()?.link.spell_cell(icon.id))
                .flatten()
            {
                let image = spell_art::image(&assets, cell);
                Some((image.image, image.rect))
            } else if let Some(rect) = group_rect(icon).filter(|_| has_sheet()) {
                Some((assets.load("images/game/spells/cooldowns.png"), Some(rect)))
            } else {
                group_glyph(icon).map(|rows| {
                    let glyph = super::super::art::pixel_controls::icon(rows);
                    (loaded_images.add(glyph), None)
                })
            };
            let cell = spawn(&mut commands, &skins, picture, icon);
            if icon.group {
                // The groups come first, in their order, before the line.
                commands.entity(root).insert_children(place, &[cell]);
            } else {
                commands.entity(root).add_child(cell);
            }
        }
    }
}

// The external UI sheet has verified mappings for the four classic groups only.
// A cast index is never used as a spell image index. Other icons retain their real label.
fn group_rect(icon: &CooldownIcon) -> Option<Rect> {
    (icon.group && (1..=4).contains(&icon.id)).then(|| {
        let x = (icon.id - 1) as f32 * 20.;
        let y = if icon.remaining_ms > 0 { 20. } else { 0. };
        Rect::new(x, y, x + 20., y + 20.)
    })
}

/// The player's own picture of a spell group.
fn own_picture(
    own: Option<&super::super::art::LocalIcons>,
    icon: &CooldownIcon,
) -> Option<Handle<Image>> {
    let key = format!("spell-group-{}", icon.label);
    let (handle, _) = own.filter(|_| icon.group)?.get(&key)?;
    Some(handle.clone())
}
#[test]
fn only_a_group_takes_the_players_own_picture() {
    let own = super::super::art::LocalIcons::fixture(&["spell-group-Focus"]);
    let mut icon = CooldownIcon {
        id: 7,
        group: true,
        label: "Focus".into(),
        cooldown_ms: None,
        remaining_ms: 0,
        overlay_per_mille: 0,
    };
    assert!(own_picture(Some(&own), &icon).is_some());
    assert!(own_picture(None, &icon).is_none());
    icon.group = false;
    assert!(own_picture(Some(&own), &icon).is_none());
}

/// The background of the reference's `SpellProgressRect`.
const SWEEP: [u8; 4] = [0x58, 0x58, 0x58, 0xaa];

/// OTClient's `UIProgressRect`: the shade over the time left, which opens clockwise from the top.
pub(super) fn sweep(left_per_mille: u16, [r, g, b, a]: [u8; 4]) -> BackgroundGradient {
    use std::f32::consts::TAU;
    let passed = TAU * (1. - f32::from(left_per_mille.min(1000)) / 1000.);
    let (clear, dark) = (Color::srgba_u8(r, g, b, 0), Color::srgba_u8(r, g, b, a));
    BackgroundGradient::from(ConicGradient::new(
        UiPosition::CENTER,
        vec![
            AngularColorStop::new(clear, 0.),
            AngularColorStop::new(clear, passed),
            AngularColorStop::new(dark, passed),
            AngularColorStop::new(dark, TAU),
        ],
    ))
}

/// The share of a [`sweep`] that is still dark, in percent.
#[cfg(any(test, feature = "test-support"))]
pub fn swept(shade: &BackgroundGradient) -> Option<f32> {
    let Some(Gradient::Conic(ConicGradient { stops, .. })) = shade.0.first() else {
        return None;
    };
    let passed = stops.get(2)?.angle?;
    Some(100. * (1. - passed / std::f32::consts::TAU))
}

fn sweep_display(icon: &CooldownIcon) -> Display {
    if icon.overlay_per_mille == 0 {
        Display::None
    } else {
        Display::Flex
    }
}

/// A group without a cooldown is at half strength.
fn picture_color(icon: &CooldownIcon) -> Color {
    Color::WHITE.with_alpha(if icon.remaining_ms > 0 { 1. } else { 0.5 })
}

pub(super) fn polish() -> bool {
    use oteryn_client_ui::localization::{Language, current};
    current() == Language::Pl
}

fn group_label(label: &str, group: bool, pl: bool) -> &str {
    if !pl || !group {
        return label;
    }
    match label {
        "Attack" => "Atak",
        "Healing" => "Leczenie",
        "Support" => "Wsparcie",
        "Special" => "Specjalne",
        "Bursts of Nature" => "Siły natury",
        "Crippling" => "Osłabienie",
        "Focus" => "Skupienie",
        "Great Beams" => "Wielkie promienie",
        "Stance" => "Postawa",
        "Ultimate Strikes" => "Potężne ciosy",
        "Virtue" => "Cnota",
        _ => label,
    }
}

/// A group is only named; a spell tells its cooldown once the server told it.
fn cooldown_hint(icon: &CooldownIcon, pl: bool) -> String {
    let name = group_label(&icon.label, icon.group, pl);
    match icon.cooldown_ms {
        Some(whole) if !icon.group => {
            let seconds = (whole as f64 / 1000.).to_string();
            if pl {
                format!("{name} (odnowienie {} s)", seconds.replace('.', ","))
            } else {
                format!("{name} ({seconds} sec. cooldown)")
            }
        }
        _ => name.to_owned(),
    }
}

#[test]
fn group_translations_preserve_spell_names_and_english() {
    assert_eq!(group_label("Healing", true, true), "Leczenie");
    assert_eq!(group_label("Healing", false, true), "Healing");
    assert_eq!(group_label("Healing", true, false), "Healing");
}

#[test]
fn a_hint_names_the_group_and_tells_the_cooldown_of_a_spell() {
    let mut icon = CooldownIcon {
        id: 1,
        group: true,
        label: "Attack".into(),
        cooldown_ms: None,
        remaining_ms: 700,
        overlay_per_mille: 700,
    };
    assert_eq!(cooldown_hint(&icon, false), "Attack");
    assert_eq!(cooldown_hint(&icon, true), "Atak");
    icon.group = false;
    icon.label = "Light Healing".into();
    assert_eq!(cooldown_hint(&icon, false), "Light Healing");
    icon.cooldown_ms = Some(1500);
    assert_eq!(
        cooldown_hint(&icon, false),
        "Light Healing (1.5 sec. cooldown)"
    );
    assert_eq!(
        cooldown_hint(&icon, true),
        "Light Healing (odnowienie 1,5 s)"
    );
}

fn caption(icon: &CooldownIcon, artwork: bool) -> String {
    // The sweep over a picture tells the time; the tooltip has the seconds.
    if artwork {
        String::new()
    } else if icon.remaining_ms == 0 {
        group_label(&icon.label, icon.group, polish()).to_owned()
    } else {
        format!(
            "{} {:.1}s",
            group_label(&icon.label, icon.group, polish()),
            icon.remaining_ms as f64 / 1000.
        )
    }
}

fn spawn(
    commands: &mut Commands,
    skins: &Skins,
    picture: Option<(Handle<Image>, Option<Rect>)>,
    icon: &CooldownIcon,
) -> Entity {
    let entity = commands
        .spawn((
            Key(icon.group, icon.id),
            Name::new(format!(
                "Cooldown {} {}",
                if icon.group { "group" } else { "spell" },
                icon.id
            )),
            sheet::styled_as(
                "cooldown.cell",
                Node {
                    height: px(otui::CD_ICON_HEIGHT),
                    min_width: px(otui::CD_WIDTH),
                    ..default()
                },
            ),
            sheet::background("cooldown.cell"),
            Hovered::default(),
            Hint::default(),
        ))
        .id();
    if let Some((handle, rect)) = picture {
        let image = commands
            .spawn((
                ImageNode {
                    image: handle,
                    rect,
                    color: picture_color(icon),
                    ..default()
                },
                sheet::styled(
                    "cooldown.picture",
                    Node {
                        width: px(otui::CD_WIDTH),
                        height: px(otui::CD_ICON_HEIGHT),
                        ..default()
                    },
                ),
                Pickable::IGNORE,
            ))
            .id();
        commands.entity(entity).add_child(image);
    }
    let label = commands
        .spawn((
            Caption,
            source::text(
                &caption(icon, false),
                source::font(skins.font.clone(), true),
            ),
            sheet::named("action_bar.cooldown.caption"),
        ))
        .id();
    let fill = commands
        .spawn((
            Remaining,
            sheet::styled(
                "Cooldown remaining",
                Node {
                    display: sweep_display(icon),
                    ..default()
                },
            ),
            sweep(icon.overlay_per_mille, SWEEP),
            Pickable::IGNORE,
        ))
        .id();
    commands.entity(entity).add_children(&[label, fill]);
    entity
}
