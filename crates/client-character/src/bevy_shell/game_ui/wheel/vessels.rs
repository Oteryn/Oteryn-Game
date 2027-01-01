//! The vessels: small squares beside the wheel, and the wide row on top of the Gem Atelier.
use super::{
    parts::{HoverText, Tile, tile},
    perks::ACTIVE,
    shell::{DIM, group, label},
    *,
};
use crate::bevy_shell::ui::sheet;
use bevy::{input_focus::tab_navigation::TabIndex, picking::hover::Hovered, ui_widgets::Button};
use oteryn_client_ui_bevy as source;

/// A vessel that is still closed.
const CLOSED: Color = Color::srgb_u8(70, 70, 70);

/// A vessel of the Atelier's row.
#[derive(PartialEq)]
pub(super) struct Shown {
    pub quality: Option<u8>,
    pub open: bool,
    pub selected: bool,
    pub hint: String,
    /// The quality and the mods of the gem in it.
    pub gem: Option<(u8, Vec<Modifier>)>,
}

/// The first letter of the quality an empty vessel takes.
fn letter(quality: Option<u8>) -> &'static str {
    quality
        .and_then(|quality| wording::QUALITIES.get(usize::from(quality)))
        .and_then(|name| name.get(..1))
        .unwrap_or("-")
}

/// One frame for each vessel over the whole width; it is as wide as the mods its gem can have.
pub(super) fn frames(commands: &mut Commands, draw: &Draw, parent: Entity, vessels: &[Shown]) {
    let skins = draw.skins;
    if vessels.is_empty() {
        label(commands, skins, parent, tr!("No vessels"), Some(DIM));
    }
    for (slot, vessel) in (0_u8..).zip(vessels) {
        let mods = f32::from(vessel.quality.unwrap_or(2).min(2)) + 1.;
        let frame = commands
            .spawn((
                source::frame(skins.inset.clone(), [1.; 4]),
                Button,
                Hovered::default(),
                HoverText(vessel.hint.clone()),
                Control(Kind::Vessel(slot)),
                sheet::styled(
                    "wheel.vessel",
                    Node {
                        flex_grow: mods,
                        flex_basis: px(0.),
                        min_width: px(0.),
                        height: percent(100.),
                        flex_direction: FlexDirection::Column,
                        align_items: AlignItems::Center,
                        ..default()
                    },
                ),
                ChildOf(parent),
            ))
            .observe(activate)
            .id();
        if vessel.selected {
            let edge = Outline::new(px(2.), px(0.), Color::WHITE);
            commands.entity(frame).try_insert((edge, ZIndex(1)));
        }
        let color = if vessel.open { ACTIVE } else { CLOSED };
        let gem = vessel.gem.as_ref().map_or_else(
            || Picture::Letters(letter(vessel.quality).into(), color),
            |(quality, _)| draw.gem(*quality),
        );
        parts::picture(commands, skins, frame, &gem, 34.);
        let row = group(commands, frame, Node::default());
        commands.entity(row).try_insert(Pickable::IGNORE);
        // The pictures shrink where many vessels share the row.
        let side = if vessels.len() > 8 { 30. } else { 35. };
        for modifier in vessel.gem.iter().flat_map(|(_, mods)| mods) {
            if let Some(icon) = art::modifier(*modifier) {
                parts::picture(commands, skins, row, &art::optional(icon), side);
            }
        }
    }
}

pub(super) fn tiles(
    commands: &mut Commands,
    draw: &Draw,
    parent: Entity,
    vessels: &[(Option<u8>, bool, bool, String)],
    held: &[Option<u8>],
) {
    if vessels.is_empty() {
        label(commands, draw.skins, parent, tr!("No vessels"), Some(DIM));
        return;
    }
    let row = group(
        commands,
        parent,
        sheet::styled(
            "wheel.vessel.tiles",
            Node {
                width: percent(100.),
                flex_wrap: FlexWrap::Wrap,
                ..default()
            },
        ),
    );
    let size = if vessels.len() > 8 { 26. } else { 30. };
    for (slot, ((quality, open, selected, hint), gem)) in vessels.iter().zip(held).enumerate() {
        let Ok(slot) = u8::try_from(slot) else {
            continue;
        };
        let entity = tile(
            commands,
            draw.skins,
            row,
            Tile {
                picture: gem.map_or(Picture::None, |quality| draw.gem(quality)),
                size,
                selected: *selected,
                hover: hint.clone(),
                button: true,
                ..default()
            },
        );
        commands
            .entity(entity)
            .try_insert(Control(Kind::Vessel(slot)))
            .observe(activate)
            .try_remove::<TabIndex>();
        if gem.is_none() {
            // An empty vessel names the quality it takes; a locked one is dark.
            let mark = group(
                commands,
                entity,
                sheet::styled(
                    "wheel.vessel.mark",
                    Node {
                        position_type: PositionType::Absolute,
                        ..default()
                    },
                ),
            );
            commands.entity(mark).try_insert(Pickable::IGNORE);
            let color = if *open { ACTIVE } else { CLOSED };
            label(commands, draw.skins, mark, letter(*quality), Some(color));
        }
    }
}
