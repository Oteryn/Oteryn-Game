//! Writes the client's state into the widgets of the open tab.
use super::{
    super::{
        cyclopedia_frame::comma,
        parts::{Combo, HoverText},
        shared::says_waiting,
    },
    captions::feedback,
    *,
};
use bevy::{
    ecs::system::SystemParam,
    ui::{Checked, InteractionDisabled},
    ui_widgets::SliderValue,
};
use oteryn_client_ui::cyclopedia_map::discovery_speed_tooltip;

/// The picture of a floor in the strip of all sixteen.
pub(super) fn floor_clip(floor: i8) -> Rect {
    let left = f32::from(floor.clamp(0, 15)) * 14.;
    Rect::new(left, 0., left + 14., 67.)
}

#[derive(SystemParam)]
pub(super) struct Widgets<'w, 's> {
    commands: Commands<'w, 's>,
    controls: Query<'w, 's, (Entity, &'static Control, Has<Checked>)>,
    disabled: Query<'w, 's, Has<InteractionDisabled>>,
    nodes: Query<'w, 's, &'static mut Node>,
    images: Query<'w, 's, &'static mut ImageNode>,
    texts: Query<'w, 's, (&'static mut Text, &'static mut TextColor)>,
    combos: Query<'w, 's, &'static mut Combo>,
    sliders: Query<'w, 's, &'static SliderValue>,
    hints: Query<'w, 's, &'static HoverText>,
}
impl Widgets<'_, '_> {
    /// Shows a text, or takes its line away when there is none.
    fn text(&mut self, entity: Entity, value: &str) {
        if let Ok((mut text, _)) = self.texts.get_mut(entity)
            && text.0 != value
        {
            value.clone_into(&mut text.0);
        }
        let display = if value.is_empty() {
            Display::None
        } else {
            Display::Flex
        };
        if let Ok(mut node) = self.nodes.get_mut(entity)
            && node.display != display
        {
            node.display = display;
        }
    }
    fn enable(&mut self, entity: Entity, enabled: bool) {
        if self
            .disabled
            .get(entity)
            .is_ok_and(|disabled| disabled == enabled)
        {
            if enabled {
                self.commands
                    .entity(entity)
                    .try_remove::<InteractionDisabled>();
            } else {
                self.commands.entity(entity).try_insert(InteractionDisabled);
            }
        }
    }
    fn options(&mut self, entity: Entity, first: &'static str, areas: &[Area], id: Option<u32>) {
        let Ok(mut combo) = self.combos.get_mut(entity) else {
            return;
        };
        let options =
            std::iter::once(caption(first)).chain(areas.iter().map(|area| area.name.as_str()));
        if !options.clone().eq(combo.options.iter().map(String::as_str)) {
            combo.options = options.map(str::to_owned).collect();
        }
        let selected = id
            .and_then(|id| areas.iter().position(|area| area.id == id))
            .map_or(0, |index| index + 1);
        if combo.selected != selected {
            combo.selected = selected;
        }
        self.enable(entity, !areas.is_empty());
    }
}

pub(super) fn show(state: Res<State>, cache: Res<terrain::Cache>, mut widgets: Widgets) {
    let Some(view) = state.view else {
        return;
    };
    let panel = &state.panel;
    let satellite = cache.satellite(state.floor) == Some(true);
    let separable = state.surface == Some(true) && state.floor < SEA;
    let idle = panel.selected && !panel.pending && !panel.speed_pending;
    let controls: Vec<_> = widgets
        .controls
        .iter()
        .map(|row| (row.0, *row.1, row.2))
        .collect();
    for (entity, control, was_checked) in controls {
        let (checked, enabled) = match control {
            Control::Mark(mark) => (state.marks & (1 << mark) != 0, true),
            Control::ShowAll => (state.show_all, true),
            Control::Surface => (state.surface == Some(true), satellite),
            Control::Map => (state.surface == Some(false), true),
            Control::Areas => (state.areas, panel.selected),
            Control::Explore(Intent::Donate) => (false, panel.selected && !state.walked_on()),
            Control::Explore(Intent::Query) => (false, idle),
            Control::Explore(_) => (false, idle && !state.walked_on()),
            Control::Raids => (
                false,
                idle && panel.raid_warnings.selected && !panel.raid_warnings.pending,
            ),
            Control::Rose(..) | Control::Zoom(_) | Control::Floor(_) => (false, true),
        };
        if checked != was_checked {
            if checked {
                widgets.commands.entity(entity).try_insert(Checked);
            } else {
                widgets.commands.entity(entity).try_remove::<Checked>();
            }
        }
        widgets.enable(entity, enabled);
        if control == Control::Raids
            && let Ok(mut node) = widgets.nodes.get_mut(entity)
        {
            let display = if panel.raid_warnings.selected {
                Display::Flex
            } else {
                Display::None
            };
            if node.display != display {
                node.display = display;
            }
        }
    }
    widgets.enable(view.slider, separable);
    if let Ok((_, mut color)) = widgets.texts.get_mut(view.separator) {
        let ink = if separable { 223 } else { 118 };
        color.set_if_neq(TextColor(Color::srgb_u8(ink, ink, ink)));
    }
    let value = f32::from(state.separator);
    if widgets
        .sliders
        .get(view.slider)
        .is_ok_and(|slider| slider.0 != value)
    {
        widgets
            .commands
            .entity(view.slider)
            .try_insert(SliderValue(value));
    }
    if let Ok(mut thumb) = widgets.nodes.get_mut(view.thumb)
        && thumb.left != percent(value)
    {
        thumb.left = percent(value);
    }
    if let Ok(mut strip) = widgets.images.get_mut(view.strip)
        && strip.rect != Some(floor_clip(state.floor))
    {
        strip.rect = Some(floor_clip(state.floor));
    }
    let top = px(f32::from(state.floor + 1) * 4. - 3.);
    if let Ok(mut mark) = widgets.nodes.get_mut(view.floor)
        && mark.top != top
    {
        mark.top = top;
    }
    widgets.text(view.empty, caption(cache.notice()));
    widgets.options(view.region, "All regions", &state.regions, state.region);
    widgets.options(view.subarea, "All subareas", &state.subareas, state.subarea);
    widgets.text(view.status, &status(panel));
    let speed = panel.speed_bonus.map_or(String::new(), |bonus| {
        format!("{}: +{bonus}", caption("Discovery speed"))
    });
    widgets.text(view.speed, &speed);
    let hint = discovery_speed_tooltip(panel);
    if !widgets
        .hints
        .get(view.speed)
        .is_ok_and(|shown| shown.0 == hint)
    {
        widgets
            .commands
            .entity(view.speed)
            .try_insert(HoverText(hint));
    }
    widgets.text(view.notice, &notice(&state));
}

/// The exploration of the subarea the player is in.
fn status(panel: &Panel) -> String {
    let Some(map) = &panel.map else {
        return String::new();
    };
    let answer = |yes| caption(if yes { "yes" } else { "no" });
    format!(
        "{}: {}/7\n{}: {}%\n{}: {}\n{}: {}\n{}: {}",
        caption("Points of interest"),
        map.found,
        caption("Area explored"),
        map.area_percent,
        caption("Gold pool"),
        comma(map.pool),
        caption("Discovered"),
        answer(map.discovered),
        caption("Improved"),
        answer(map.improved),
    )
}

/// What the tab and the server have to say, and the regions with a raid.
fn notice(state: &State) -> String {
    let panel = &state.panel;
    let mut lines = Vec::new();
    if !state.notice.is_empty() {
        lines.push(caption(state.notice).to_owned());
    }
    let updated = oteryn_client_ui::localization::translate(current(), "Cyclopedia map updated");
    // An answer that changed the values above needs no words.
    if !["Atlas updated", updated].contains(&panel.feedback.as_str())
        && !panel.feedback.is_empty()
        && panel.feedback != state.notice
        && !says_waiting(&panel.feedback)
    {
        lines.push(feedback(&panel.feedback).to_owned());
    }
    let raids = &panel.raid_warnings;
    if let Some(refusal) = raids.feedback {
        lines.push(caption(refusal).to_owned());
    } else if let Some(warnings) = &raids.confirmed {
        let mut names: Vec<&str> = state
            .regions
            .iter()
            .filter(|region| warnings.iter().any(|warning| warning.area == region.id))
            .map(|region| region.name.as_str())
            .collect();
        names.dedup();
        if warnings.is_empty() {
            lines.push(caption("No active raid warnings").to_owned());
        } else {
            lines.push(format!("{}: {}", caption("Raids"), names.join(", ")));
        }
    }
    lines.join("\n")
}

#[cfg(test)]
#[test]
fn a_question_on_its_way_adds_no_line_to_the_map_notice() {
    let mut state = State::default();
    state.panel.feedback = oteryn_client_ui::tr!("Waiting for the server").into();
    assert_eq!(notice(&state), "");
    state.panel.feedback = "Invalid atlas reply".into();
    assert!(!notice(&state).is_empty(), "a refusal stays");
}
