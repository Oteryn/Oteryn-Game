use super::super::super::amount_slider;
use super::super::super::{GameModal, ItemIcon};
use super::*;
use crate::bevy_shell::game_ui::modal::ModalGuard;
use crate::bevy_shell::ui::sheet;
use bevy::ui_widgets::{SliderRange, SliderValue, ValueChange};
use bevy::{
    input_focus::{
        FocusCause, InputFocus,
        tab_navigation::{TabGroup, TabIndex},
    },
    text::TextCursorStyle,
    ui_widgets::{SelectAllOnFocus, TextInput},
};
use oteryn_client_ui_bevy as source;
type AmountLabelRole = Or<(With<Feedback>, With<Range>)>;

/// The slider of the amount window and the prompt it belongs to.
#[derive(Component)]
pub(super) struct Amounts(Prompt);
/// The picture shows the chosen count of the stack.
#[derive(Component)]
pub(super) struct Picture;

#[allow(clippy::too_many_arguments)] // Separate editing and label queries preserve the live editor through model refreshes.
pub(super) fn project(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    skins: Res<Skins>,
    mut ui: ResMut<InventoryUi>,
    mut previous: Local<Option<(Prompt, Entity)>>,
    mut fields: Query<(Entity, &Field, &mut EditableText)>,
    mut labels: Query<(&mut Text, Has<Feedback>, Has<Range>), AmountLabelRole>,
    mut focus: ResMut<InputFocus>,
) {
    if previous.as_ref().map(|(prompt, _)| *prompt) != ui.prompt {
        if let Some((_, root)) = previous.take() {
            if focus.get().is_some_and(|entity| fields.contains(entity)) {
                focus.clear();
            }
            commands.entity(root).despawn();
        }
        if let Some(prompt) = ui.prompt {
            let root = build(&mut commands, &skins, prompt, &ui);
            *previous = Some((prompt, root));
        }
    }
    let Some(prompt) = ui.prompt else {
        return;
    };
    refresh(&owner, &mut ui, prompt);
    let raw = value(&ui);
    for (_, field, mut editor) in &mut fields {
        // A held back amount would undo the click: `edited` writes the old field value back.
        if field.0 == prompt && !crate::bevy_shell::pending_text::editing(&editor) {
            set_editor(&mut editor, &raw);
        }
    }
    let maximum = maximum(&owner, &ui, prompt);
    for (mut text, feedback, range) in &mut labels {
        let value = if feedback {
            ui.split_feedback.clone()
        } else if range {
            maximum.map_or_else(
                || "Item unavailable".into(),
                |maximum| format!("of {maximum}"),
            )
        } else {
            continue;
        };
        if text.0 != value {
            text.0 = value;
        }
    }
}
/// The slider and the picture follow the chosen amount.
pub(super) fn follow(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    ui: Res<InventoryUi>,
    sliders: Query<(Entity, &Amounts, &SliderRange, &SliderValue)>,
    mut pictures: Query<&mut ItemIcon, With<Picture>>,
) {
    let Some(prompt) = ui.prompt else { return };
    if let Some(maximum) = maximum(&owner, &ui, prompt) {
        for (slider, amounts, range, value) in &sliders {
            if amounts.0 == prompt {
                amount_slider::show(
                    &mut commands,
                    slider,
                    (range, value),
                    maximum,
                    ui.split_count,
                );
            }
        }
    }
    let Ok(count) = std::num::NonZeroU32::try_from(ui.split_count) else {
        return;
    };
    for mut icon in &mut pictures {
        if icon.0.count != count {
            icon.0.count = count;
        }
    }
}

fn slide(
    event: On<ValueChange<f32>>,
    sliders: Query<&Amounts>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    mut ui: ResMut<InventoryUi>,
) {
    let Ok(prompt) = sliders.get(event.source).map(|amounts| amounts.0) else {
        return;
    };
    if guard.allows(event.source)
        && let Some(maximum) = maximum(&owner, &ui, prompt)
        && let Some(count) = amount_slider::chosen(event.value, maximum)
    {
        set_draft(&owner, &mut ui, prompt, count.to_string());
    }
}

/// The field takes the focus back from the slider, so the keys, Enter and Escape keep working.
fn focus_field(focus: Option<ResMut<InputFocus>>, fields: &Query<Entity, With<Field>>) {
    if let (Some(mut focus), Ok(field)) = (focus, fields.single()) {
        focus.set(field, FocusCause::Navigated);
    }
}

pub(super) fn focus_new(
    fields: Query<(Entity, &Field)>,
    guard: ModalGuard,
    mut focus: ResMut<InputFocus>,
    mut previous: Local<Option<Entity>>,
) {
    let Ok((entity, _)) = fields.single() else {
        *previous = None;
        return;
    };
    if *previous != Some(entity) && guard.allows(entity) {
        focus.set(entity, FocusCause::Navigated);
        *previous = Some(entity);
    }
}
fn build(commands: &mut Commands, skins: &Skins, prompt: Prompt, ui: &InventoryUi) -> Entity {
    let stowing = ui.stow == Some(prompt);
    let root = commands
        .spawn((
            Root,
            GameModal,
            GlobalZIndex(150),
            sheet::styled(
                "item_amount.overlay",
                Node {
                    position_type: PositionType::Absolute,
                    width: percent(100.),
                    height: percent(100.),
                    justify_content: JustifyContent::Center,
                    align_items: AlignItems::Center,
                    ..default()
                },
            ),
            BackgroundColor(Color::srgba(0., 0., 0., 0.3)),
        ))
        .id();
    let panel = commands
        .spawn((
            crate::bevy_shell::window_drag::DraggableDialog,
            crate::bevy_shell::game_ui::dialog::dialog_frame(skins.frame.clone()),
            TabGroup {
                order: 4,
                modal: true,
            },
            sheet::styled(
                "item_amount.panel",
                Node {
                    max_width: percent(95.),
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
            ),
        ))
        .id();
    commands.entity(root).add_child(panel);
    source::dialog_caption(
        commands,
        panel,
        if stowing { "Stow Items" } else { "Move stack" },
        skins.font.clone(),
    );
    let row = commands
        .spawn(sheet::styled(
            "item_amount.row",
            Node {
                align_items: AlignItems::Center,
                ..default()
            },
        ))
        .id();
    commands.entity(panel).add_child(row);
    let slot = commands
        .spawn((
            crate::bevy_shell::local_art::skin::slot_frame(&skins.inset),
            sheet::styled("item_amount.slot", Node::default()),
            Pickable::IGNORE,
        ))
        .id();
    commands.entity(row).add_child(slot);
    if let Some(item) = ui.split_entry {
        let icon = commands
            .spawn((
                Picture,
                ItemIcon(item),
                ImageNode {
                    color: Color::NONE,
                    ..default()
                },
                sheet::styled("item_amount.picture", Node::default()),
                Pickable::IGNORE,
            ))
            .id();
        commands.entity(slot).add_child(icon);
    }
    let frame = commands
        .spawn((
            source::frame(skins.inset.clone(), [1.; 4]),
            sheet::styled("item_amount.field_frame", Node::default()),
        ))
        .id();
    let input = commands
        .spawn((
            Field(prompt),
            TextInput,
            SelectAllOnFocus,
            EditableText {
                max_characters: Some(20),
                ..EditableText::new(value(ui))
            },
            source::font(skins.font.clone(), false),
            TextColor(source::TEXT_COLOR),
            TextLayout::no_wrap(),
            TextCursorStyle::default(),
            TabIndex(0),
            sheet::styled(
                "item_amount.field",
                Node {
                    width: percent(100.),
                    ..default()
                },
            ),
        ))
        .observe(super::input::changed)
        .observe(super::input::mark)
        .id();
    commands.entity(frame).add_child(input);
    let range = commands
        .spawn((
            Range,
            source::text(
                format!("of {}", prompt.item.count.min(100)),
                source::font(skins.font.clone(), false),
            ),
        ))
        .id();
    commands.entity(row).add_children(&[frame, range]);
    let slider = amount_slider::spawn(
        commands,
        skins,
        "inventory.amount-slider",
        prompt.item.count.min(100),
        ui.split_count,
    );
    commands
        .entity(slider)
        .try_insert(Amounts(prompt))
        .observe(slide)
        .observe(
            |_: On<bevy::picking::events::PointerRelease>,
             focus: Option<ResMut<InputFocus>>,
             fields: Query<Entity, With<Field>>| focus_field(focus, &fields),
        )
        .observe(
            |_: On<bevy::picking::events::PointerDragEnd>,
             focus: Option<ResMut<InputFocus>>,
             fields: Query<Entity, With<Field>>| focus_field(focus, &fields),
        );
    commands.entity(panel).add_child(slider);
    let feedback = commands
        .spawn((
            Feedback,
            source::text("", source::font(skins.font.clone(), false)),
            sheet::styled(
                "item_amount.feedback",
                Node {
                    width: percent(100.),
                    ..default()
                },
            ),
        ))
        .try_insert(TextLayout::default())
        .id();
    commands.entity(panel).add_child(feedback);
    let buttons = commands
        .spawn(sheet::styled(
            "item_amount.buttons",
            Node {
                justify_content: JustifyContent::End,
                ..default()
            },
        ))
        .id();
    commands.entity(panel).add_child(buttons);
    for (caption, control, width) in [
        ("All", Control::All(prompt), 30.),
        ("−", Control::Count(prompt, -1), 22.),
        ("+", Control::Count(prompt, 1), 22.),
        (
            if stowing { "Stow" } else { "Move" },
            Control::Confirm(prompt),
            50.,
        ),
        (
            "Cancel",
            Control::Cancel {
                generation: prompt.generation,
                prompt: Some(prompt),
            },
            50.,
        ),
    ] {
        super::super::dialogs::button(commands, skins, buttons, caption, control, width);
    }
    root
}
