//! Pinned characters: the roster order, the pin control of a row and its tooltip.
use super::super::selection_bridge::SelectionRequest;
use super::*;
use crate::bevy_shell::ui::sheet;
use crate::play::ReferencePreferences;
use bevy::picking::events::{PointerEnter, PointerLeave};

const TIP: Vec2 = Vec2::new(204., 26.);

/// The tooltip of the pin control under the pointer.
#[derive(Component)]
pub(super) struct PinTip;

/// The saved pins of the login picker. The preview shows sample characters, and the training
/// window opens in play, where the settings belong to one character and not to the roster.
pub(super) fn offered<'a>(
    request: &SelectionRequest,
    preferences: &'a ReferencePreferences,
    preview: bool,
) -> Option<&'a [String]> {
    (!preview && !request.training_only()).then_some(preferences.pinned_characters.as_slice())
}

/// The rows in the chosen sort order, pinned characters first except in the order by level.
pub(super) fn roster_order(
    request: &SelectionRequest,
    preferences: &ReferencePreferences,
    preview: bool,
    pins: Option<&[String]>,
) -> Vec<usize> {
    let mut order: Vec<_> = (0..request.rows.len()).collect();
    if preview {
        return order;
    }
    let column = preferences.miscellaneous.character_sort_column;
    order.sort_by_cached_key(|&index| {
        let row = &request.rows[index];
        let name = row.character.name.to_lowercase();
        let world = row.world_name.to_lowercase();
        let vocation = row.character.vocation.as_deref().unwrap_or_default();
        let (number, text) = match column {
            1 => (u32::from(!row.available), String::new()),
            2 => (0, world.clone()),
            3 => (row.character.level.unwrap_or_default(), String::new()),
            4 => (0, vocation.to_lowercase()),
            _ => (0, String::new()),
        };
        // Equal rows follow the name, then the world.
        (number, text, name, world)
    });
    if preferences.miscellaneous.character_sort_descending {
        order.reverse();
    }
    // The level order mixes the pinned characters in.
    if let Some(pins) = pins.filter(|_| column != 3) {
        order.sort_by_key(|&index| !pins.contains(&request.rows[index].character.character_id));
    }
    order
}

/// A small push pin at the end of a row, drawn from plain nodes in the picker's own colours.
pub(super) fn button(
    commands: &mut Commands,
    row: Entity,
    face: &Handle<Font>,
    request: u64,
    index: usize,
    pinned: bool,
) {
    let pin = commands
        .spawn((
            bevy::ui_widgets::Button,
            bevy::input_focus::tab_navigation::TabIndex(0),
            sheet::styled(
                "selection.pin",
                Node {
                    flex_shrink: 0.,
                    flex_direction: FlexDirection::Column,
                    align_items: AlignItems::Center,
                    justify_content: JustifyContent::Center,
                    ..default()
                },
            ),
            if pinned {
                (Paint(Role::SelectionButtonPrimary), Surface::Primary)
            } else {
                (Paint(Role::SelectionButton), Surface::Button)
            },
            ChildOf(row),
        ))
        .id();
    realm_view::feedback(commands, pin);
    // The cap, the collar and the needle.
    for (width, height) in [(6_f32, 6_f32), (10., 2.), (2., 5.)] {
        commands.spawn((
            // The plain white image; `Drawn` gives it the colour of its role.
            ImageNode::new(Handle::default()),
            Drawn::new(if pinned {
                Role::CharacterAccent
            } else {
                Role::SelectionMuted
            }),
            sheet::styled(
                "selection.pin.mark",
                Node {
                    width: px(width),
                    height: px(height),
                    flex_shrink: 0.,
                    ..default()
                },
            ),
            Pickable::IGNORE,
            ChildOf(pin),
        ));
    }
    tag_button(commands, pin, request, Choice::Pin(index));
    let face = face.clone();
    let caption = if pinned {
        "Odepnij postać"
    } else {
        "Przypnij postać na górze listy"
    };
    commands
        .entity(pin)
        .observe(
            move |event: On<PointerEnter>,
                  mut commands: Commands,
                  owner: NonSend<HostOwner>,
                  state: Res<PickerState>,
                  scale: Option<Res<UiScale>>,
                  roots: Query<Entity, With<Picker>>| {
                if !owner.settings.preferences.tooltips_enabled {
                    return;
                }
                let scale = scale.as_deref().map_or(1., |s| s.0).max(0.01);
                let window = state.viewport.as_vec2();
                let pointer = event.pointer.position / scale;
                let left = (pointer.x + 12.).min(window.x - TIP.x - 4.).max(0.);
                let below = pointer.y + 20.;
                let top = if below + TIP.y <= window.y {
                    below
                } else {
                    (pointer.y - TIP.y - 8.).max(0.)
                };
                for root in &roots {
                    // A rebuild of the picker removes the tooltip with the rest of its children.
                    let tip = commands
                        .spawn((
                            PinTip,
                            sheet::styled(
                                "selection.pin.tip",
                                Node {
                                    position_type: PositionType::Absolute,
                                    left: px(left),
                                    top: px(top),
                                    width: px(TIP.x),
                                    height: px(TIP.y),
                                    align_items: AlignItems::Center,
                                    justify_content: JustifyContent::Center,
                                    ..default()
                                },
                            ),
                            ZIndex(10),
                            Paint(Role::SelectionPanel),
                            Surface::Panel,
                            Pickable::IGNORE,
                            ChildOf(root),
                        ))
                        .id();
                    realm_view::label(&mut commands, tip, &face, caption, 11., Role::SelectionText);
                }
            },
        )
        .observe(
            |_: On<PointerLeave>, mut commands: Commands, tips: Query<Entity, With<PinTip>>| {
                for tip in &tips {
                    commands.entity(tip).try_despawn();
                }
            },
        );
}
