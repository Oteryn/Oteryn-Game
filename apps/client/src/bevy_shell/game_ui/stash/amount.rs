//! The scroll bar of the amount window, over the same amount as the field and the keys.
use super::super::amount_slider;
use super::*;
use bevy::ui_widgets::{SliderRange, SliderValue, ValueChange};

#[derive(Component)]
struct Slide;

pub(super) fn install(app: &mut App) {
    app.add_systems(Update, follow.after(super::project));
}

pub(super) fn build(commands: &mut Commands, skins: &Skins, parent: Entity, amount: &Amount) {
    let slider = amount_slider::spawn(
        commands,
        skins,
        "stash.amount-slider",
        amount.max,
        amount.value,
    );
    commands
        .entity(slider)
        .try_insert(Slide)
        .observe(chosen)
        .observe(
            |_: On<bevy::picking::events::PointerRelease>,
             focus: ResMut<InputFocus>,
             fields: Query<Entity, With<Quantity>>| back_to_field(focus, &fields),
        )
        .observe(
            |_: On<bevy::picking::events::PointerDragEnd>,
             focus: ResMut<InputFocus>,
             fields: Query<Entity, With<Quantity>>| back_to_field(focus, &fields),
        );
    commands.entity(parent).add_child(slider);
}

/// The field takes the focus back, so typing goes on after a drag.
fn back_to_field(mut focus: ResMut<InputFocus>, fields: &Query<Entity, With<Quantity>>) {
    if let Ok(field) = fields.single() {
        focus.set(field, bevy::input_focus::FocusCause::Navigated);
    }
}

fn chosen(
    event: On<ValueChange<f32>>,
    sliders: Query<(), With<Slide>>,
    mut fields: Query<&mut EditableText, With<Quantity>>,
    guard: ModalGuard,
    mut state: ResMut<State>,
) {
    if !sliders.contains(event.source) || !guard.allows(event.source) {
        return;
    }
    if let Some(amount) = &mut state.amount
        && let Some(value) = amount_slider::chosen(event.value, amount.max)
        && let Ok(mut text) = fields.single_mut()
    {
        amount.value = value;
        text.pending_edits.clear();
        text.pending_paste = None;
        text.editor_mut().set_text(&value.to_string());
    }
}

fn follow(
    mut commands: Commands,
    state: Res<State>,
    sliders: Query<(Entity, &SliderRange, &SliderValue), With<Slide>>,
) {
    if let Some(amount) = &state.amount {
        for (slider, range, value) in &sliders {
            amount_slider::show(
                &mut commands,
                slider,
                (range, value),
                amount.max,
                amount.value,
            );
        }
    }
}
