//! The amount control: step buttons, slider, number field and a total that follows them.
use super::*;
use crate::bevy_shell::ui::sheet;
use crate::bevy_shell::ui::window_layout::wheel_zooms;
use bevy::{
    input_focus::{InputFocus, tab_navigation::TabIndex},
    picking::events::PointerScroll,
    text::{EditableText, EditableTextFilter, TextEdit},
    ui::InteractionDisabled,
    ui_widgets::{
        Activate, Slider, SliderDragState, SliderRange, SliderStep, SliderThumb, SliderValue,
        TrackClick,
    },
};
use std::sync::Arc;

/// Turns the amount into the text of the total, such as its price.
pub type Total = Arc<dyn Fn(u32) -> String + Send + Sync>;

#[derive(Clone)]
pub struct AmountSpec {
    pub min: u32,
    pub max: u32,
    pub value: u32,
    /// What one press of a button and one turn of the wheel changes.
    pub step: u32,
    pub total: Total,
}

/// The state of an amount control, on the entity `amount` returns.
#[derive(Component)]
pub struct Amount {
    min: u32,
    max: u32,
    value: u32,
    step: u32,
    total: Total,
    /// The text of the field after the last look at it.
    typed: String,
    parts: Parts,
}
#[derive(Clone, Copy)]
struct Parts {
    slider: Entity,
    thumb: Entity,
    steps: [Entity; 2],
    field: Entity,
    label: Entity,
}
impl Amount {
    pub fn value(&self) -> u32 {
        self.value
    }
    /// The field the player types the amount into.
    #[cfg(any(test, feature = "test-support"))]
    pub fn field(&self) -> Entity {
        self.parts.field
    }
    /// The amount the player sees, or `None` while typed digits have not reached it yet: a paste
    /// or a key can still change the field, and the value follows the field one frame later.
    pub fn settled(&self, fields: &Query<&EditableText>) -> Option<u32> {
        fields
            .get(self.parts.field)
            .is_ok_and(|field| {
                !crate::bevy_shell::pending_text::editing(field)
                    && field.value() == self.typed.as_str()
            })
            .then_some(self.value)
    }
    /// Whether the field shows a number and not an emptied line, which only means the minimum.
    pub fn written(&self) -> bool {
        !self.typed.is_empty()
    }
    /// New limits, value and total without an event, for example for another offer.
    pub fn limit(&mut self, min: u32, max: u32, value: u32, total: Total) {
        self.min = min;
        self.max = max.max(min);
        self.value = value.clamp(self.min, self.max);
        self.total = total;
    }
    /// The changed value, if it changed.
    fn set(&mut self, value: u32) -> Option<u32> {
        let value = value.clamp(self.min, self.max);
        (self.value != value).then(|| {
            self.value = value;
            value
        })
    }
}

/// Points a control inside the amount at its state.
#[derive(Component, Clone, Copy)]
pub(in crate::bevy_shell::game_ui) struct AmountPart {
    amount: Entity,
    /// `Some` for a step button; true counts up.
    up: Option<bool>,
}

/// An amount control; the amount arrives as `ValueChange<u32>`, not final while the slider moves.
pub fn amount(commands: &mut Commands, skins: &Skins, parent: Entity, spec: AmountSpec) -> Entity {
    let max = spec.max.max(spec.min);
    let value = spec.value.clamp(spec.min, max);
    let root = commands
        .spawn((
            sheet::styled(
                "part.amount",
                Node {
                    width: percent(100.),
                    flex_direction: FlexDirection::Column,
                    flex_shrink: 0.,
                    ..default()
                },
            ),
            ChildOf(parent),
        ))
        .id();
    let row = commands
        .spawn((
            sheet::styled(
                "part.amount.row",
                Node {
                    width: percent(100.),
                    align_items: AlignItems::Center,
                    ..default()
                },
            ),
            ChildOf(root),
        ))
        .id();
    let part = AmountPart {
        amount: root,
        up: None,
    };
    let down = step_button(commands, skins, row, part, false);
    let slider = commands
        .spawn((
            Slider {
                track_click: TrackClick::Snap,
                ..default()
            },
            SliderRange::new(spec.min as f32, max as f32),
            SliderValue(value as f32),
            SliderStep(spec.step as f32),
            TabIndex(0),
            part,
            source::frame(skins.inset.clone(), [1.; 4]),
            sheet::styled(
                "part.amount.track",
                Node {
                    flex_grow: 1.,
                    ..default()
                },
            ),
            ChildOf(row),
        ))
        .observe(slide)
        .observe(wheel)
        .id();
    // The thumb's left edge runs over the track less the thumb's width.
    let travel = commands
        .spawn((
            Pickable::IGNORE,
            sheet::styled(
                "part.amount.travel",
                Node {
                    position_type: PositionType::Absolute,
                    height: percent(100.),
                    ..default()
                },
            ),
            ChildOf(slider),
        ))
        .id();
    let thumb = commands
        .spawn((
            SliderThumb,
            source::frame(skins.buttons.up.clone(), [1.; 4]),
            sheet::styled(
                "part.amount.thumb",
                Node {
                    position_type: PositionType::Absolute,
                    height: percent(100.),
                    ..default()
                },
            ),
            ChildOf(travel),
        ))
        .id();
    let up = step_button(commands, skins, row, part, true);
    let field = commands
        .spawn((
            super::fields::field(skins, &value.to_string(), px(70.), 10),
            EditableTextFilter::new(|letter| letter.is_ascii_digit()),
            part,
            ChildOf(row),
        ))
        .id();
    let label = commands
        .spawn((
            source::text((spec.total)(value), source::font(skins.font.clone(), false)),
            ChildOf(root),
        ))
        .id();
    commands.entity(root).try_insert(Amount {
        min: spec.min,
        max,
        value,
        step: spec.step.max(1),
        total: spec.total,
        typed: value.to_string(),
        parts: Parts {
            slider,
            thumb,
            steps: [down, up],
            field,
            label,
        },
    });
    root
}

fn step_button(
    commands: &mut Commands,
    skins: &Skins,
    row: Entity,
    part: AmountPart,
    up: bool,
) -> Entity {
    let button = commands
        .spawn((
            source::button(skins.buttons.clone(), 20.),
            crate::bevy_shell::local_art::controls::STEPS[usize::from(up)],
            AmountPart {
                up: Some(up),
                ..part
            },
            ChildOf(row),
        ))
        .observe(step)
        .id();
    commands.spawn((
        source::button_caption(if up { "+" } else { "−" }, skins.font.clone()),
        ChildOf(button),
    ));
    button
}

fn send(commands: &mut Commands, source: Entity, value: u32, is_final: bool) {
    commands.trigger(ValueChange {
        source,
        value,
        is_final,
    });
}

fn slide(
    event: On<ValueChange<f32>>,
    sliders: Query<(&AmountPart, &SliderDragState)>,
    mut amounts: Query<&mut Amount>,
    guard: ModalGuard,
    mut commands: Commands,
) {
    let Ok((part, drag)) = sliders.get(event.source) else {
        return;
    };
    let Ok(mut amount) = amounts.get_mut(part.amount) else {
        return;
    };
    if !event.value.is_finite() || !guard.allows(event.source) {
        return;
    }
    // A press beside the thumb that turns into no drag sends nothing further.
    let is_final = event.is_final || !drag.dragging;
    let changed = amount.set(event.value.round().max(0.) as u32);
    // The end of a drag settles the last amount even when it did not move again.
    if changed.is_some() || event.is_final {
        // Bevy starts the next drag and key press from this component.
        commands
            .entity(event.source)
            .try_insert(SliderValue(amount.value as f32));
        send(&mut commands, part.amount, amount.value, is_final);
    }
}

/// One step; Shift takes ten and Ctrl a hundred, as in the NPC trade window.
fn step(
    event: On<Activate>,
    buttons: Query<&AmountPart, Without<InteractionDisabled>>,
    mut amounts: Query<&mut Amount>,
    guard: ModalGuard,
    keys: Option<Res<ButtonInput<KeyCode>>>,
    mut commands: Commands,
) {
    let Ok(AmountPart {
        amount: entity,
        up: Some(up),
    }) = buttons.get(event.entity)
    else {
        return;
    };
    let Ok(mut amount) = amounts.get_mut(*entity) else {
        return;
    };
    if !guard.allows(event.entity) {
        return;
    }
    let held = |pair| keys.as_ref().is_some_and(|keys| keys.any_pressed(pair));
    let times = if held([KeyCode::ControlLeft, KeyCode::ControlRight]) {
        100
    } else if held([KeyCode::ShiftLeft, KeyCode::ShiftRight]) {
        10
    } else {
        1
    };
    let by = amount.step.saturating_mul(times);
    let next = moved(amount.value, by, *up);
    if let Some(value) = amount.set(next) {
        send(&mut commands, *entity, value, true);
    }
}

fn moved(value: u32, by: u32, up: bool) -> u32 {
    if up {
        value.saturating_add(by)
    } else {
        value.saturating_sub(by)
    }
}

/// The wheel over a horizontal bar of OTClient counts up when turned up.
fn wheel(
    mut event: On<PointerScroll>,
    sliders: Query<&AmountPart, Without<InteractionDisabled>>,
    mut amounts: Query<&mut Amount>,
    guard: ModalGuard,
    keys: Option<Res<ButtonInput<KeyCode>>>,
    mut commands: Commands,
) {
    let y = event.y;
    let slider = event.entity;
    let Ok(part) = sliders.get(slider) else {
        return;
    };
    let Ok(mut amount) = amounts.get_mut(part.amount) else {
        return;
    };
    event.propagate(false);
    if y == 0. || wheel_zooms(keys.as_deref()) || !guard.allows(slider) {
        return;
    }
    let next = moved(amount.value, amount.step, y > 0.);
    if let Some(value) = amount.set(next) {
        send(&mut commands, part.amount, value, true);
    }
}

/// Reads the typed number and draws the state on the slider, the field and the total.
pub fn project(
    mut commands: Commands,
    mut amounts: Query<(Entity, &mut Amount)>,
    mut fields: Query<&mut EditableText>,
    sliders: Query<(&SliderRange, &SliderValue, Has<InteractionDisabled>)>,
    mut nodes: Query<&mut Node>,
    mut texts: Query<&mut Text>,
    focus: Res<InputFocus>,
) {
    for (entity, mut amount) in &mut amounts {
        let parts = amount.parts;
        // Digits still on their way are read in the next frame, also after the field loses focus.
        if let Ok(mut field) = fields.get_mut(parts.field)
            && !crate::bevy_shell::pending_text::editing(&field)
        {
            let text = field.value().to_string();
            // At most ten digits, so only a value beyond any limit exceeds u32.
            let number = text
                .parse::<u64>()
                .ok()
                .map(|number| u32::try_from(number).unwrap_or(u32::MAX));
            // An emptied field means the minimum, as in OTClient's spin box, never the old amount.
            let number = number.or_else(|| text.is_empty().then_some(amount.min));
            if amount.typed != text {
                amount.typed = text;
                if let Some(value) = number.and_then(|number| amount.set(number)) {
                    send(&mut commands, entity, value, true);
                }
            }
            let stale = if focus.get() == Some(parts.field) {
                // The player may pause at an empty field or below the minimum; both mean the
                // minimum.
                number.is_some_and(|number| {
                    number > amount.max || number.clamp(amount.min, amount.max) != amount.value
                })
            } else {
                amount.typed != amount.value.to_string()
            };
            if stale {
                let text = amount.value.to_string();
                field.pending_edits.clear();
                field.pending_paste = None;
                field.editor_mut().set_text(&text);
                field.queue_edit(TextEdit::TextEnd(false));
                amount.typed = text;
            }
        }
        let fixed = amount.max <= amount.min;
        if let Ok((old, value, disabled)) = sliders.get(parts.slider) {
            let range = SliderRange::new(amount.min as f32, amount.max as f32);
            let now = amount.value as f32;
            if *old != range {
                commands.entity(parts.slider).try_insert(range);
            }
            if value.0 != now {
                commands.entity(parts.slider).try_insert(SliderValue(now));
            }
            if let Ok(mut thumb) = nodes.get_mut(parts.thumb) {
                let left = percent(range.thumb_position(now) * 100.);
                if thumb.left != left {
                    thumb.left = left;
                }
            }
            if disabled != fixed {
                for control in [parts.slider, parts.steps[0], parts.steps[1]] {
                    if fixed {
                        commands.entity(control).try_insert(InteractionDisabled);
                    } else {
                        commands.entity(control).try_remove::<InteractionDisabled>();
                    }
                }
            }
        }
        if let Ok(mut label) = texts.get_mut(parts.label) {
            let total = (amount.total)(amount.value);
            if label.0 != total {
                label.0 = total;
            }
        }
    }
}
