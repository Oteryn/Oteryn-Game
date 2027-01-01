//! The Adventurer's Blessing turns the equipment slots yellow (`blessing.lua`,
//! `onBlessingsChange`).
use super::{expiry::EquipmentCell, *};
use crate::bevy_shell::ui::sheet;

/// The yellow veil over one equipment slot.
#[derive(Component)]
pub struct Veil;
const YELLOW: Color = Color::srgba(1., 0.8, 0.1, 0.28);

pub(super) fn tint(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    cells: Query<(Entity, Option<&Children>), With<EquipmentCell>>,
    veils: Query<Entity, With<Veil>>,
) {
    let blessed = !cells.is_empty()
        && owner
            .play
            .as_ref()
            .is_some_and(|play| play.link.adventurers_blessing());
    if !blessed {
        for veil in &veils {
            commands.entity(veil).despawn();
        }
        return;
    }
    for (cell, children) in &cells {
        if children.is_some_and(|children| children.iter().any(|child| veils.contains(child))) {
            continue;
        }
        commands.spawn((
            Veil,
            sheet::styled(
                "inventory.slot.blessing",
                Node {
                    position_type: PositionType::Absolute,
                    width: percent(100.),
                    height: percent(100.),
                    ..default()
                },
            ),
            BackgroundColor(YELLOW),
            Pickable::IGNORE,
            ChildOf(cell),
        ));
    }
}
