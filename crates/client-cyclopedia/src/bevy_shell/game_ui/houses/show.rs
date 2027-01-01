//! Writes the state into the widgets of the open tab.
use super::{
    captions::caption,
    rows::Fact,
    widgets::{Build, HEADING, LABEL, TEXT},
    *,
};
use crate::bevy_shell::game_ui::parts::{Combo, FillCell, HoverText, List, Picture, picture};
use crate::bevy_shell::ui::sheet;
use bevy::{
    ecs::system::SystemParam,
    ui::{Checked, InteractionDisabled},
};

/// What the widgets show now; only a difference is drawn again.
#[derive(Default)]
pub struct Shown {
    card: Option<(String, Card)>,
    map: Option<Vec<MapHouse>>,
    /// The form on the screen, by its number.
    form: Option<u32>,
    pub parts: forms::Parts,
}

#[derive(SystemParam)]
pub(super) struct Widgets<'w, 's> {
    commands: Commands<'w, 's>,
    skins: Res<'w, Skins>,
    acts: Query<'w, 's, (Entity, &'static Act, Has<InteractionDisabled>)>,
    kinds: Query<'w, 's, (&'static Kind, Has<Checked>)>,
    nodes: Query<'w, 's, &'static mut Node>,
    texts: Query<'w, 's, &'static mut Text>,
    combos: Query<'w, 's, &'static mut Combo>,
    lists: Query<'w, 's, &'static mut List>,
}
impl Widgets<'_, '_> {
    fn display(&mut self, entity: Entity, shown: bool) {
        let display = if shown { Display::Flex } else { Display::None };
        if let Ok(mut node) = self.nodes.get_mut(entity)
            && node.display != display
        {
            node.display = display;
        }
    }
    /// Shows a text, or takes its line away when there is none.
    fn text(&mut self, entity: Entity, value: &str) {
        if let Ok(mut text) = self.texts.get_mut(entity)
            && text.0 != value
        {
            value.clone_into(&mut text.0);
        }
        self.display(entity, !value.is_empty());
    }
}

pub(super) fn show(mut state: ResMut<HouseWindow>, mut widgets: Widgets) {
    let Some(view) = state.view else {
        return;
    };
    let state = &mut *state;
    let Filter {
        town,
        state: s,
        sort,
        ..
    } = state.filter;
    for (entity, selected) in view.above.into_iter().zip([town, s, sort]) {
        if let Ok(mut combo) = widgets.combos.get_mut(entity)
            && combo.selected != selected
        {
            combo.selected = selected;
        }
    }
    for entity in view.kinds {
        let Ok((kind, checked)) = widgets.kinds.get(entity) else {
            continue;
        };
        let chosen = kind.guildhalls == state.filter.guildhalls;
        if chosen && !checked {
            widgets.commands.entity(entity).try_insert(Checked);
        } else if checked && !chosen {
            widgets.commands.entity(entity).try_remove::<Checked>();
        }
    }
    let selected = state.lines.iter().position(
        |line| matches!(line, Line::House(house) if Some(&house.id) == state.chosen.as_ref()),
    );
    if let Ok(mut list) = widgets.lists.get_mut(view.list) {
        if state.repaint {
            state.repaint = false;
            list.show(state.lines.len(), selected);
        } else if list.selected() != selected {
            list.select(selected);
        }
    }
    widgets.text(view.empty, state.empty());
    widgets.display(view.houses, state.form.is_none());
    widgets.display(view.form, state.form.is_some());

    let card = state
        .house()
        .map(|house| (house.name.clone(), house.card()));
    if state.shown.card != card {
        draw_card(&mut widgets, view, card.as_ref());
        state.shown.card = card;
    }
    if state.shown.map.as_ref() != Some(&state.map) {
        draw_map(&mut widgets, view, &state.map);
        state.shown.map = Some(state.map.clone());
    }
    let form = state.form.map(|_| state.drawing);
    if state.shown.form != form {
        widgets.commands.entity(view.form).despawn_children();
        state.shown.form = form;
        state.shown.parts = match (state.form, state.house()) {
            (Some(act), Some(house)) => {
                let mut build = Build {
                    commands: &mut widgets.commands,
                    skins: &widgets.skins,
                };
                forms::build(&mut build, view.form, act, house, state)
            }
            _ => forms::Parts::default(),
        };
    }
    let problems = state.problems();
    for (part, problem) in [
        (state.shown.parts.date, problems[0]),
        (state.shown.parts.owner, problems[1]),
    ] {
        if let Some(entity) = part {
            widgets.text(entity, problem);
        }
    }
    let changes: Vec<_> = widgets
        .acts
        .iter()
        .filter_map(|(entity, act, disabled)| {
            let enabled = state.enabled(*act);
            (enabled == disabled).then_some((entity, enabled))
        })
        .collect();
    for (entity, enabled) in changes {
        if enabled {
            widgets
                .commands
                .entity(entity)
                .try_remove::<InteractionDisabled>();
        } else {
            widgets
                .commands
                .entity(entity)
                .try_insert(InteractionDisabled);
        }
    }
    widgets.text(view.notice, &state.notice);
}

impl HouseWindow {
    /// What stands in place of an empty list.
    fn empty(&self) -> &'static str {
        if !self.lines.is_empty() {
            return "";
        }
        let model = &self.panel.model;
        let ownership = &self.panel.ownership.model;
        if self.query || model.collecting || matches!(self.sent, Some(Sent::Town)) {
            caption("Waiting for the server")
        } else if self.filter.town == 0 {
            if ownership.data().is_some_and(|data| !data.rows.is_empty()) {
                // The boxes above the list leave the houses out.
                caption("No houses found.")
            } else if ownership.data().is_some() {
                caption("You do not own a house.")
            } else if ownership.pending() || self.own {
                caption("Waiting for the server")
            } else if !ownership.feedback.is_empty() {
                caption("The server refused the action")
            } else {
                ""
            }
        } else if self.filter.town_key().as_deref() == Some(model.town.as_str()) {
            caption("No houses found.")
        } else {
            ""
        }
    }
    fn enabled(&self, act: Act) -> bool {
        let model = &self.panel.model;
        let catalogue = model.pending.is_none() && !model.collecting;
        let form = self.form;
        let ready = |act: Option<Act>| match act {
            Some(Act::Bid) => catalogue,
            Some(Act::Lists) => catalogue && model.selected,
            Some(_) => !self.panel.ownership.model.pending(),
            None => false,
        };
        match act {
            Act::Back => true,
            Act::Submit => {
                self.asked.is_none()
                    && ready(form)
                    && self.problems() == ["", ""]
                    && match form {
                        Some(Act::Bid) => self.draft.bid.parse::<u64>().is_ok_and(|bid| bid > 0),
                        Some(Act::Transfer) => self.draft.price.parse::<u64>().is_ok(),
                        Some(Act::Lists) => self.list_loaded,
                        _ => true,
                    }
            }
            Act::RemovePlayers => {
                self.asked.is_none()
                    && ready(form)
                    && self.list_loaded
                    && !self.panel.fields[4].trim().is_empty()
            }
            act => self.asked.is_none() && ready(Some(act)),
        }
    }
    /// What is wrong with the date and the new owner of the open form.
    fn problems(&self) -> [&'static str; 2] {
        let dated = matches!(self.form, Some(Act::MoveOut | Act::Transfer));
        [
            if dated && self.draft.date.due(self.now()).is_none() {
                caption("Select a date in the future!")
            } else {
                ""
            },
            if self.form == Some(Act::Transfer) && self.draft.owner.trim().is_empty() {
                caption("Field must be completed.")
            } else {
                ""
            },
        ]
    }
}

/// The icons of `house.lua` with their hints: own, to be transferred, a shop.
fn icons(build: &mut Build, parent: Entity, shown: [bool; 3]) {
    let row = build.node(
        parent,
        sheet::styled(
            "cyclopedia.houses.icons",
            Node {
                margin: UiRect::left(auto()),
                flex_shrink: 0.,
                ..default()
            },
        ),
    );
    for (shown, key, hint) in [
        (
            shown[1],
            "control-party",
            "This house is going to be transferred.",
        ),
        (shown[2], "control-store", "This house is a shop."),
        (shown[0], "cyclo-houses", "You own this house."),
    ] {
        if shown {
            let icon = build
                .commands
                .spawn((
                    Node::default(),
                    bevy::picking::hover::Hovered::default(),
                    HoverText(caption(hint).into()),
                    ChildOf(row),
                ))
                .id();
            picture(
                build.commands,
                build.skins,
                icon,
                &Picture::Art(key, ""),
                12.,
            );
        }
    }
}

fn draw_card(widgets: &mut Widgets, view: View, card: Option<&(String, Card)>) {
    widgets.commands.entity(view.card).despawn_children();
    widgets.commands.entity(view.acts).despawn_children();
    let Some((name, card)) = card else {
        return;
    };
    let mut build = Build {
        commands: &mut widgets.commands,
        skins: &widgets.skins,
    };
    let below = |top: f32| Node {
        margin: UiRect::top(px(top)),
        flex_shrink: 0.,
        ..default()
    };
    build.text(view.card, name, HEADING, below(4.));
    let head = build.row(view.card, 5.);
    build.text(head, caption(card.title), HEADING, below(2.));
    icons(&mut build, head, card.icons);
    if !card.text.is_empty() {
        build.text(view.card, caption(card.text), TEXT, below(3.));
    }
    for fact in &card.facts {
        build.fact(view.card, fact, 90.);
    }
    if !card.pending.is_empty() {
        build.text(view.card, caption(card.pending), HEADING, below(5.));
    }
    for fact in &card.pending_facts {
        build.fact(view.card, fact, 90.);
    }
    for act in &card.acts {
        build.button(view.acts, *act, act.button());
    }
}

/// The entrances on the floor of the chosen house, north up.
fn draw_map(widgets: &mut Widgets, view: View, houses: &[MapHouse]) {
    widgets.commands.entity(view.map).despawn_children();
    let mut build = Build {
        commands: &mut widgets.commands,
        skins: &widgets.skins,
    };
    if houses.is_empty() {
        build.text(
            view.map,
            caption("No house selected"),
            TEXT,
            sheet::styled(
                "cyclopedia.houses.map.empty",
                Node {
                    margin: auto().all(),
                    ..default()
                },
            ),
        );
    }
    // The chosen house lies over the others.
    let (chosen, others): (Vec<_>, Vec<_>) = houses.iter().partition(|house| house.selected);
    for house in others.into_iter().chain(chosen) {
        let place = |pixel: i32, first: i32, span: f32, room: f32| {
            f32::from(i16::try_from(pixel - first).unwrap_or(0)) / span * room + 8.
        };
        let (size, color) = if house.selected {
            (7., Color::WHITE)
        } else {
            (5., Color::srgb_u8(146, 146, 146))
        };
        let name = house
            .label
            .split_once(": ")
            .map_or(house.label.as_str(), |label| label.1);
        build.commands.spawn((
            Name::new(format!("cyclopedia.houses.entrance.{name}")),
            sheet::styled_as(
                "cyclopedia.houses.entrance",
                Node {
                    position_type: PositionType::Absolute,
                    left: px(place(house.pixel.0, 20, 400., 165.)),
                    top: px(place(house.pixel.1, 50, 300., 189.)),
                    width: px(size),
                    height: px(size),
                    ..default()
                },
            ),
            BackgroundColor(color),
            bevy::picking::hover::Hovered::default(),
            HoverText(name.to_owned()),
            ChildOf(view.map),
        ));
    }
}

/// A house of the list (`HouseWidget`), or the line that turns the page.
pub(super) fn fill(
    event: On<FillCell>,
    state: Res<HouseWindow>,
    skins: Res<Skins>,
    mut commands: Commands,
) {
    let mut build = Build {
        commands: &mut commands,
        skins: &skins,
    };
    let house = match state.lines.get(event.index) {
        Some(Line::House(house)) => house,
        Some(Line::Page(direction)) => {
            let text = if *direction < 0 {
                "Previous houses"
            } else {
                "Next houses"
            };
            build.text(
                event.cell,
                caption(text),
                HEADING,
                sheet::styled(
                    "cyclopedia.houses.turn",
                    Node {
                        margin: auto().all(),
                        ..default()
                    },
                ),
            );
            return;
        }
        None => return,
    };
    let column = build.node(
        event.cell,
        sheet::styled(
            "cyclopedia.houses.house",
            Node {
                width: percent(100.),
                height: percent(100.),
                flex_direction: FlexDirection::Column,
                ..default()
            },
        ),
    );
    build.text(
        column,
        &house.name,
        HEADING,
        sheet::styled(
            "cyclopedia.houses.house.name",
            Node {
                align_self: AlignSelf::Center,
                flex_shrink: 0.,
                ..default()
            },
        ),
    );
    let facts = build.row(column, 4.);
    let size = house.size.map(|size| format!("{size} sqm"));
    let beds = house.beds.map(|beds| beds.to_string());
    let sized = [
        ("Size:", size, 100., false),
        ("Max. Beds:", beds, 95., false),
    ]
    .into_iter()
    .filter_map(|(label, value, width, gold)| Some((label, value?, width, gold)));
    let rent = [("Rent:", comma(house.rent), 110., true)];
    for (label, value, width, gold) in sized.chain(rent) {
        let place = build.node(
            facts,
            sheet::styled(
                "cyclopedia.houses.fact",
                Node {
                    width: px(width),
                    flex_shrink: 0.,
                    align_items: AlignItems::Center,
                    ..default()
                },
            ),
        );
        build.text(place, caption(label), LABEL, Node::default());
        build.text(place, &value, TEXT, Node::default());
        if gold {
            build.gold(place);
        }
    }
    icons(&mut build, facts, house.icons());
    let line = build.row(column, 4.);
    build.text(line, caption("Status:"), LABEL, Node::default());
    build.text(line, &house.status(state.now()), TEXT, Node::default());
}

/// The part every form begins with.
pub(super) fn information(build: &mut Build, parent: Entity, house: &House) {
    let heading = |top: f32| Node {
        margin: UiRect::top(px(top)),
        flex_shrink: 0.,
        ..default()
    };
    build.text(parent, caption("House Information"), HEADING, heading(10.));
    let mut facts = vec![Fact("Name:", house.name.clone(), false)];
    facts.extend(
        house
            .size
            .map(|size| Fact("Size:", format!("{size} sqm"), false)),
    );
    facts.extend(
        house
            .beds
            .map(|beds| Fact("Max. Beds:", beds.to_string(), false)),
    );
    facts.push(Fact("Rent:", comma(house.rent), true));
    for fact in &facts {
        build.fact(parent, fact, 90.);
    }
}
