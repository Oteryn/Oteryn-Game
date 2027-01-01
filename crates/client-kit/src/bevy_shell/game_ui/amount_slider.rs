//! The scroll bar of the amount windows: from 1 to the whole stack.
use super::super::ui::Skins;
use crate::bevy_shell::ui::sheet;
use bevy::{
    prelude::*,
    ui_widgets::{Slider, SliderRange, SliderThumb, SliderValue, TrackClick},
};
use oteryn_client_ui_bevy as source;

const THUMB: f32 = 8.;

/// A slider and its thumb, which follows the value.
#[derive(Component)]
pub(super) struct AmountSlider(Entity);

type Moved = Or<(Changed<SliderValue>, Changed<SliderRange>)>;

pub fn install(app: &mut App) {
    app.add_systems(PostUpdate, place.before(bevy::ui::UiSystems::Layout));
}

/// A slider that reports a chosen amount as `ValueChange<f32>`.
pub fn spawn(
    commands: &mut Commands,
    skins: &Skins,
    name: &'static str,
    maximum: u32,
    amount: u32,
) -> Entity {
    let travel = commands
        .spawn((
            Pickable::IGNORE,
            sheet::styled(
                "part.slider.travel",
                Node {
                    position_type: PositionType::Absolute,
                    right: px(THUMB),
                    height: percent(100.),
                    ..default()
                },
            ),
        ))
        .id();
    let thumb = commands
        .spawn((
            SliderThumb,
            source::frame(skins.buttons.up.clone(), [1.; 4]),
            sheet::styled(
                "part.slider.thumb",
                Node {
                    position_type: PositionType::Absolute,
                    width: px(THUMB),
                    height: percent(100.),
                    ..default()
                },
            ),
            ChildOf(travel),
        ))
        .id();
    let slider = commands
        .spawn((
            AmountSlider(thumb),
            Slider {
                track_click: TrackClick::Snap,
                ..default()
            },
            SliderRange::new(1., maximum.max(1) as f32),
            SliderValue(amount as f32),
            Name::new(name),
            source::frame(skins.inset.clone(), [1.; 4]),
            sheet::styled_as(
                "part.amount_slider",
                Node {
                    width: percent(100.),
                    flex_shrink: 0.,
                    ..default()
                },
            ),
        ))
        .id();
    commands.entity(slider).add_child(travel);
    slider
}

/// Shows an amount that was chosen with the keys or the buttons.
pub fn show(
    commands: &mut Commands,
    slider: Entity,
    now: (&SliderRange, &SliderValue),
    maximum: u32,
    amount: u32,
) {
    let range = SliderRange::new(1., maximum.max(1) as f32);
    if *now.0 != range {
        commands.entity(slider).try_insert(range);
    }
    let amount = range.clamp(amount as f32);
    if now.1.0 != amount {
        commands.entity(slider).try_insert(SliderValue(amount));
    }
}

/// The whole amount under the thumb.
pub fn chosen(value: f32, maximum: u32) -> Option<u32> {
    value
        .is_finite()
        .then(|| value.round().clamp(1., maximum.max(1) as f32) as u32)
}

fn place(
    sliders: Query<(&AmountSlider, &SliderRange, &SliderValue), Moved>,
    mut nodes: Query<&mut Node>,
) {
    for (slider, range, value) in &sliders {
        if let Ok(mut node) = nodes.get_mut(slider.0) {
            node.left = percent(100. * range.thumb_position(value.0));
        }
    }
}
