use super::*;
use bevy::ecs::system::SystemParam;
// These role filters keep the independently mutable ECS widget queries disjoint.
type FeedbackRole = (
    With<Feedback>,
    Without<NumberCaption>,
    Without<ChoiceCaption>,
    Without<OptionsDialog>,
    Without<ChoicePopup>,
    Without<Thumb>,
);
pub type DialogRole = (With<OptionsDialog>, Without<ChoicePopup>, Without<Thumb>);
pub type PopupRole = (Without<OptionsDialog>, Without<Thumb>);
pub type ThumbRole = (Without<OptionsDialog>, Without<ChoicePopup>);
/// A control with what it shows now, so an unchanged one is not written each frame.
type ControlState = (
    Entity,
    &'static Control,
    Option<&'static SliderValue>,
    Option<&'static SliderRange>,
    Has<Checked>,
    Has<InteractionDisabled>,
);
#[derive(SystemParam)]
pub struct Captions<'w, 's> {
    monitors: Query<'w, 's, (), With<bevy::window::Monitor>>,
    numbers: Query<'w, 's, (&'static NumberCaption, &'static mut Text)>,
    choices: Query<'w, 's, (&'static ChoiceCaption, &'static mut Text), Without<NumberCaption>>,
    feedback: Query<'w, 's, (&'static mut Text, &'static mut Node), FeedbackRole>,
}
use bevy::ui::{Checked, InteractionDisabled};
use bevy::ui_widgets::{SliderRange, SliderValue};

// Each query owns a distinct widget role, with explicit exclusions for mutable UI components.
#[allow(clippy::too_many_arguments)]
pub fn project(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    mut state: ResMut<OptionsState>,
    skins: Res<Skins>,
    checks: Res<CheckSkins>,
    mut focus: ResMut<InputFocus>,
    navigation: Query<Entity, With<Navigation>>,
    bodies: Query<Entity, With<PageBody>>,
    controls: Query<ControlState>,
    mut dialogs: Query<(&mut Node, &mut GlobalZIndex), DialogRole>,
    mut popups: Query<(&ChoicePopup, &mut Node), PopupRole>,
    mut thumbs: Query<(&Thumb, &mut Node), ThumbRole>,
    mut indicators: Query<(&Indicator, &mut ImageNode)>,
    mut captions: Captions<'_, '_>,
    mut held: Local<Option<(u64, Page, bool, u64)>>,
    mut hotkey_options: Local<u64>,
) {
    if *hotkey_options != owner.hotkey_options {
        *hotkey_options = owner.hotkey_options;
        state.advanced = true;
        state.page = Page::GeneralHotkeys;
        state.binding = None;
        state.removing = None;
    }
    let draft = owner.preferences_draft();
    let visible = draft.is_some();
    for (mut dialog, mut layer) in &mut dialogs {
        // Entry chrome sits at 201–202. Keep the in-game modal order unchanged.
        let entry = owner.login.visible
            || owner.selection.pending().is_some()
            || owner.selection.topology_pending().is_some();
        let target = if visible && entry { 205 } else { 100 };
        if layer.0 != target {
            layer.0 = target;
        }
        let display = if visible {
            Display::Flex
        } else {
            Display::None
        };
        if dialog.display != display {
            dialog.display = display;
        }
    }
    let Some(draft) = draft else {
        state.generation = None;
        state.choice = None;
        state.removing = None;
        // A key that was waited for is not waited for when the window opens again.
        state.binding = None;
        *held = None;
        if focus
            .get()
            .is_some_and(|entity| controls.get(entity).is_ok())
        {
            focus.clear();
        }
        return;
    };
    let generation = owner.generation();
    let target = (generation, state.page, state.advanced, state.revision);
    let rebuild = held.as_ref() != Some(&target);
    if rebuild {
        if focus
            .get()
            .is_some_and(|entity| controls.get(entity).is_ok())
        {
            focus.clear();
        }
        state.choice = None;
        state.chord = None;
        state.generation = Some(generation);
        for parent in &navigation {
            commands.entity(parent).despawn_children();
            if state.advanced {
                for pages in Page::CATEGORIES {
                    widgets::category(&mut commands, &skins, parent, pages, state.page, true);
                }
            } else {
                for page in Page::BASIC_NAV {
                    widgets::category(&mut commands, &skins, parent, &[page], state.page, false);
                }
            }
        }
        let help = state
            .help_topic
            .map(|topic| (topic, owner.settings.help_text(topic)));
        for parent in &bodies {
            commands.entity(parent).despawn_children();
            widgets::page(
                &mut commands,
                parent,
                (
                    state.page,
                    state.binding,
                    state.search.as_str(),
                    help.as_ref(),
                    state.removing.as_deref(),
                ),
                &skins,
                &checks,
                draft,
            );
        }
        *held = Some(target);
    }
    let blocked = top_server_dialog(&owner);
    for (entity, control, slider, _, checked, disabled) in &controls {
        // Dynamic page/navigation controls are already queued for despawn on a rebuild.
        if rebuild
            && !matches!(
                control,
                Control::Advanced | Control::Reset | Control::Apply | Control::Ok | Control::Cancel
            )
        {
            continue;
        }
        let value = match *control {
            Control::Advanced => Some(Value::Check(state.advanced)),
            Control::Page(page) => Some(Value::Check(page == state.page)),
            Control::Check(id) | Control::Number(id) | Control::Choice(id) => {
                metadata::find(state.page, id).map(|row| row.value(draft))
            }
            Control::Select(id, index) => metadata::find(state.page, id)
                .map(|row| Value::Check(row.value(draft) == Value::Choice(index))),
            _ => None,
        };
        match value {
            Some(Value::Check(true)) if !checked => {
                commands.entity(entity).try_insert(Checked);
            }
            Some(Value::Check(false)) if checked => {
                commands.entity(entity).remove::<Checked>();
            }
            Some(Value::Number(value)) if slider.is_some_and(|old| old.0 != f32::from(value)) => {
                commands
                    .entity(entity)
                    .try_insert(SliderValue(f32::from(value)));
            }
            _ => {}
        }
        if blocked
            || matches!(*control, Control::Check(id) if metadata::find(state.page,id).is_some_and(|row| !row.enabled(draft)))
        {
            if !disabled {
                commands.entity(entity).try_insert(InteractionDisabled);
            }
        } else if disabled {
            commands.entity(entity).remove::<InteractionDisabled>();
        }
    }
    for (indicator, mut image) in &mut indicators {
        let Ok((_, control, ..)) = controls.get(indicator.0) else {
            continue;
        };
        let checked = match *control {
            Control::Advanced => state.advanced,
            Control::Check(id) => metadata::find(state.page, id)
                .is_some_and(|row| row.value(draft) == Value::Check(true)),
            _ => false,
        };
        let next = if checked {
            &checks.checked
        } else {
            &checks.unchecked
        };
        if image.image != *next {
            image.image = next.clone();
        }
    }
    for (caption, mut text) in &mut captions.numbers {
        if let Some(row) = metadata::find(state.page, caption.0)
            && let Value::Number(value) = row.value(draft)
        {
            let next = value.to_string();
            if text.0 != next {
                text.0 = next;
            }
        }
    }
    for (caption, mut text) in &mut captions.choices {
        if let Some(row) = metadata::find(state.page, caption.0)
            && let Editor::Choice { read, values, .. } = row.editor
        {
            let next = widgets::localized(values.get(read(draft)).copied().unwrap_or(""));
            if text.0 != next {
                text.0 = next.into();
            }
        }
    }
    for (popup, mut node) in &mut popups {
        let display = if state.choice == Some(popup.0) && !blocked {
            Display::Flex
        } else {
            Display::None
        };
        if node.display != display {
            node.display = display;
        }
    }
    for (thumb, mut node) in &mut thumbs {
        let Ok((_, Control::Number(id), _, old, ..)) = controls.get(thumb.0) else {
            continue;
        };
        let Some(row) = metadata::find(state.page, id) else {
            continue;
        };
        let Editor::Number { read, min, max, .. } = row.editor else {
            continue;
        };
        let range = if *id == "graphics.monitor" {
            let count = captions.monitors.iter().count().clamp(1, usize::from(max));
            let range = SliderRange::new(0., count as f32);
            if old != Some(&range) {
                commands.entity(thumb.0).try_insert(range);
            }
            range
        } else {
            SliderRange::new(f32::from(min), f32::from(max))
        };
        let left = percent(range.thumb_position(f32::from(read(draft))).clamp(0., 1.) * 100.);
        if node.left != left {
            node.left = left;
        }
    }
    for (mut text, mut node) in &mut captions.feedback {
        if text.0 != owner.settings.feedback {
            text.0.clone_from(&owner.settings.feedback);
        }
        let height = if text.0.is_empty() { px(0.) } else { Val::Auto };
        if node.height != height {
            node.height = height;
        }
    }
}
