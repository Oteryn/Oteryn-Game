//! The four parts of the open window. An answer draws only the parts again that show something
//! else; the others keep their places, their hover texts and their scroll positions.
use super::{
    super::shared::says_waiting,
    drafts::stamp,
    state::{SIDES, busy},
    widgets::{catalogue, details, footer, label, line, separator, spaced, term},
    *,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// The categories, the filters and the items.
    Catalogue,
    /// The offers, the details or the own offers.
    Page,
    /// What the server said last.
    Answers,
    /// The gold, the coins and the pages.
    Footer,
}
const PARTS: [Part; 4] = [Part::Catalogue, Part::Page, Part::Answers, Part::Footer];

/// What each part shows, as a number that differs for other content.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Look {
    /// The own offers and the history take the whole width.
    browse: bool,
    stamps: [u64; 4],
}
/// The places of the parts in the body, and what each one shows.
pub struct Sections {
    look: Look,
    places: [Option<Entity>; 4],
}
impl Sections {
    /// Whether the body has the places that this content needs.
    pub(super) fn holds(&self, next: &Look) -> bool {
        self.look.browse == next.browse
    }
}

impl Look {
    pub(super) fn of(state: &State, panel: &MarketPanel) -> Self {
        let browse = panel.view == MarketView::Browse;
        Self {
            browse,
            stamps: [
                if browse { items(state, panel) } else { 0 },
                page(state, panel),
                stamp(&(panel.selected, &state.said)),
                stamp(&(
                    panel.view,
                    state.details_tab,
                    panel.funds,
                    state.purse,
                    panel.book_definition().is_some(),
                )),
            ],
        }
    }
}
fn items(state: &State, panel: &MarketPanel) -> u64 {
    let listed: Vec<_> = state
        .listed
        .iter()
        .filter_map(|index| state.wares.get(*index))
        .map(|ware| (ware.definition, ware.depot_units))
        .collect();
    let open = panel.book_definition();
    stamp(&(
        state.want.as_ref().unwrap_or(&panel.details.filter),
        (panel.hand_filter, panel.details.presentation_selected),
        &state.categories,
        (listed, state.nothing),
        (state.items_epoch, state.search_epoch),
        (&state.selected, open, open.map(|open| state.name(open))),
    ))
}
fn page(state: &State, panel: &MarketPanel) -> u64 {
    let definition = panel.book_definition();
    if panel.view == MarketView::Browse && state.details_tab && definition.is_some() {
        return stamp(&(
            panel.definition,
            panel.described.get(&panel.definition),
            &state.selected,
            &panel.details.statistics,
        ));
    }
    let sides: Vec<_> = (0..SIDES.len())
        .map(|side| {
            let rows = state.rows(panel, side);
            // The own offers name their items.
            let names: Vec<_> = rows
                .iter()
                .filter(|_| panel.view != MarketView::Browse)
                .map(|row| state.name(row.definition).to_owned())
                .collect();
            (state.chosen(panel, side), rows, names)
        })
        .collect();
    stamp(&(
        (panel.view, panel.definition, definition),
        sides,
        panel.funds,
        panel.details.depot_count(panel.definition),
        (state.form_epoch, state.sell),
    ))
}

/// The parts that have to be drawn again.
pub(super) fn changes(state: &State, next: &Look, rebuild: bool) -> Vec<Part> {
    PARTS
        .into_iter()
        .filter(|part| {
            let index = *part as usize;
            rebuild
                || state
                    .sections
                    .as_ref()
                    .is_none_or(|drawn| drawn.look.stamps[index] != next.stamps[index])
        })
        .collect()
}

/// The lines above the bottom row. While the server is asked about a window with content, the
/// last ones stay.
pub(super) fn said(state: &State, panel: &MarketPanel) -> Vec<&'static str> {
    let listed =
        panel.book_definition().is_some() || !state.wares.is_empty() || !state.personal.is_empty();
    let next = answers(panel, listed);
    let same_page = state
        .shown
        .as_ref()
        .is_some_and(|shown| (shown.view, shown.scope) == (panel.view, panel.scope));
    if next.is_empty() && listed && same_page && (busy(panel) || panel.funds_pending) {
        let last = state.said.iter().copied();
        return last.filter(|line| !says_waiting(line)).collect();
    }
    next
}

/// Draws the changed parts and returns the search field when it is among them. A new `key` takes
/// the whole body away first; the `kept` controls of the changed parts go on in the new content.
pub(super) fn draw(
    commands: &mut Commands,
    skin: &Skins,
    overlay: Entity,
    state: &mut State,
    (panel, look): (&MarketPanel, Look),
    rebuilt: Option<Key>,
    (changes, kept): (&[Part], Vec<(Entity, &Draft)>),
) -> Option<Entity> {
    // Retain live editors while the old scroll areas publish their final offsets.
    for (control, _) in &kept {
        commands.entity(*control).remove::<ChildOf>();
    }
    if let Some(key) = rebuilt {
        state.key = Some(key);
        state.pending = None;
        let root = match state.root {
            Some(root) => root,
            None => {
                let (root, caption) = widgets::build(commands, skin, overlay);
                state.caption = Some(caption);
                state.root = Some(root);
                root
            }
        };
        if let Some(body) = state.body.take() {
            commands.entity(body).despawn();
        }
        let (body, places) = body(commands, root, look.browse);
        state.body = Some(body);
        state.sections = Some(Sections { look, places });
    }
    let key = state.key?;
    let places = {
        let drawn = state.sections.as_mut()?;
        drawn.look = look;
        drawn.places
    };
    let mut drafts = Drafts {
        kept,
        part: Part::Catalogue,
    };
    let mut search = None;
    for part in changes {
        let Some(place) = places[*part as usize] else {
            continue;
        };
        if rebuilt.is_none() {
            commands.entity(place).despawn_children();
        }
        drafts.part = *part;
        match part {
            Part::Catalogue => {
                search = Some(catalogue(
                    commands,
                    skin,
                    place,
                    key,
                    panel,
                    state,
                    &mut drafts,
                ));
            }
            Part::Page if !look.browse => {
                offers::personal(commands, skin, place, panel, state, &mut drafts);
            }
            Part::Page if state.details_tab && panel.book_definition().is_some() => {
                details(commands, skin, place, panel, state);
            }
            Part::Page => offers::browse(commands, skin, place, panel, state, &mut drafts),
            Part::Answers => messages(commands, skin, place, panel, state),
            Part::Footer => {
                if let Some(caption) = state.caption {
                    title(commands, caption, panel.view);
                }
                footer(commands, skin, place, key, panel, state, &mut drafts);
            }
        }
    }
    for (obsolete, _) in drafts.kept {
        commands.entity(obsolete).despawn();
    }
    search
}

/// The empty body with the places of its parts.
fn body(commands: &mut Commands, frame: Entity, browse: bool) -> (Entity, [Option<Entity>; 4]) {
    let root = spaced(commands, "market.body", frame, percent(100.), 10.);
    let (left, right) = if browse {
        let content = commands
            .spawn((
                sheet::styled(
                    "market.content",
                    Node {
                        width: percent(100.),
                        flex_grow: 1.,
                        flex_basis: px(0.),
                        min_height: px(0.),
                        ..default()
                    },
                ),
                ChildOf(root),
            ))
            .id();
        let left = spaced(commands, "market.catalogue", content, px(160.), 5.);
        let right = spaced(commands, "market.page", content, Val::Auto, 10.);
        (Some(left), right)
    } else {
        let content = spaced(commands, "market.personal", root, percent(100.), 10.);
        (None, content)
    };
    let answers = commands
        .spawn((
            Node {
                width: percent(100.),
                flex_direction: FlexDirection::Column,
                flex_shrink: 0.,
                row_gap: px(10.),
                ..default()
            },
            ChildOf(root),
        ))
        .id();
    separator(commands, root, 0.);
    let footer = line(commands, root);
    commands
        .entity(footer)
        .try_insert(Name::new("market.footer"));
    (root, [left, Some(right), Some(answers), Some(footer)])
}

/// The own offers and the history have titles of their own.
fn title(commands: &mut Commands, caption: Entity, view: MarketView) {
    let title = term(match view {
        MarketView::Browse => "Market",
        MarketView::Own => "My Offers",
        MarketView::History => "Offer History",
    })
    .to_owned();
    commands.queue(move |world: &mut World| {
        let text = world
            .get::<Children>(caption)
            .and_then(|children| children.first().copied());
        if let Some(mut text) = text.and_then(|text| world.get_mut::<Text>(text)) {
            text.0 = title;
        }
    });
}

fn messages(
    commands: &mut Commands,
    skin: &Skins,
    place: Entity,
    panel: &MarketPanel,
    state: &State,
) {
    // Without a line the place takes no gap either.
    let display = if panel.selected && state.said.is_empty() {
        Display::None
    } else {
        Display::Flex
    };
    commands
        .entity(place)
        .entry::<Node>()
        .and_modify(move |mut node| node.display = display);
    if !panel.selected {
        label(
            commands,
            skin,
            place,
            "Market is unavailable in this session",
        );
    }
    for answer in &state.said {
        label(commands, skin, place, answer);
    }
}

/// What the server said last. The offers that are already `listed` stay as tall while it is
/// asked, so only an empty page says that it waits.
fn answers(panel: &MarketPanel, listed: bool) -> Vec<&'static str> {
    let mut shown = Vec::new();
    for feedback in [panel.details.feedback, panel.feedback, panel.funds_feedback]
        .into_iter()
        .flatten()
        .filter(|feedback| !listed || !says_waiting(feedback))
    {
        if !shown.contains(&feedback) {
            shown.push(feedback);
        }
    }
    if panel.trade_pending() && shown.is_empty() && !listed {
        shown.push("Waiting for the server…");
    }
    shown
}

#[cfg(test)]
#[test]
fn a_question_adds_no_line_below_the_listed_offers() {
    let waiting = oteryn_client_ui::tr!("Waiting for the server");
    let mut panel = MarketPanel {
        feedback: Some(waiting),
        ..Default::default()
    };
    assert_eq!(answers(&panel, false), [waiting]);
    assert!(answers(&panel, true).is_empty());
    panel.feedback = Some("Refused");
    assert_eq!(answers(&panel, true), ["Refused"]);
}
