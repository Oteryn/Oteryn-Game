//! The Fragment Workshop tab: the four grades of the chosen mod at the left, all mods with
//! their grade at the right.
use super::{
    parts::{Cells, FillCell, HoverText, ListSpec, SearchSpec, combo, list, search},
    shell::{DIM, SHORT, boxed, button, group, label, scrolling},
    *,
};
use crate::bevy_shell::ui::sheet;
use bevy::ui_widgets::ValueChange;

/// Five columns and six rows of mods, beside the scroll bar.
const CELL: Vec2 = Vec2::new(119., 82.);

const FILTERS: [&str; 8] = [
    "All Mods",
    "Basic Mods",
    "Supreme Mods",
    "In-Vessel Mods",
    "Grade I",
    "Grade II",
    "Grade III",
    "Grade IV",
];

#[derive(Clone, PartialEq)]
struct Entry {
    modifier: Modifier,
    name: String,
    grade: u8,
    /// The revealed gems that hold the mod.
    gems: usize,
}
#[derive(PartialEq)]
struct Cost {
    /// The grade that is paid for.
    grade: u8,
    gold: u64,
    fragments: u32,
    short: [bool; 2],
}
#[derive(PartialEq)]
struct Details {
    modifier: Modifier,
    name: String,
    grade: u8,
    /// What the mod gives at each grade.
    effects: [Vec<String>; 4],
    cost: Option<Cost>,
    ready: bool,
}

pub struct View {
    details: Region<Option<Details>>,
    list: Entity,
    entries: Vec<Entry>,
}

/// The mods that pass the search and the filter: the supreme ones, then the basic ones.
fn shown(panel: &WheelPanel, filter: &ShopFilter) -> Vec<Modifier> {
    let mut all = panel.modifiers();
    if let Some(reply) = gems::current(panel) {
        all.extend(
            reply
                .modifiers
                .iter()
                .map(|modifier| (modifier.kind, modifier.id)),
        );
    }
    all.sort_unstable_by_key(|(kind, id)| (std::cmp::Reverse(*kind), *id));
    all.dedup();
    let words = filter.search.trim().to_lowercase();
    all.retain(|modifier| {
        let kept = match filter.filter {
            0 => true,
            1 => modifier.0 == 0,
            2 => modifier.0 == 1,
            3 => holding(panel, *modifier).any(|gem| gem.vessel),
            grade => usize::from(wording::active_grade(panel, *modifier)) + 4 == grade,
        };
        kept && (words.is_empty()
            || wording::modifier_name(panel, *modifier)
                .to_lowercase()
                .contains(&words)
            || wording::effects(panel, *modifier, 0)
                .iter()
                .any(|line| line.to_lowercase().contains(&words)))
    });
    all
}
fn holding(
    panel: &WheelPanel,
    modifier: Modifier,
) -> impl Iterator<Item = &model::atelier::GemView> {
    panel
        .confirmed_atelier
        .iter()
        .flat_map(|atelier| &atelier.gems)
        .filter(move |gem| wording::modifiers(gem).contains(&modifier))
}

/// Keeps the chosen mod; when it is filtered away, the first one shown is chosen.
pub(super) fn settle(state: &mut State, panel: &WheelPanel) {
    if state.tab != WORKSHOP {
        return;
    }
    let all = shown(panel, &state.shop);
    if state
        .shop
        .modifier
        .is_none_or(|modifier| !all.contains(&modifier))
    {
        state.shop.modifier = all.first().copied();
    }
}

fn entries(draw: &Draw) -> Vec<Entry> {
    shown(draw.panel, &draw.state.shop)
        .into_iter()
        .map(|modifier| Entry {
            modifier,
            name: wording::modifier_name(draw.panel, modifier),
            grade: wording::active_grade(draw.panel, modifier),
            gems: holding(draw.panel, modifier).count(),
        })
        .collect()
}
fn position(entries: &[Entry], modifier: Option<Modifier>) -> Option<usize> {
    entries
        .iter()
        .position(|entry| Some(entry.modifier) == modifier)
}

pub fn build(commands: &mut Commands, draw: &Draw, page: Entity) -> View {
    let skins = draw.skins;
    let details = boxed(
        commands,
        skins,
        page,
        tr!("Enhance Mod Grade"),
        Vec2::new(352., 522.),
    );
    let right = group(
        commands,
        page,
        sheet::styled(
            "wheel.workshop",
            Node {
                height: percent(100.),
                flex_shrink: 0.,
                flex_direction: FlexDirection::Column,
                ..default()
            },
        ),
    );
    let bar = group(
        commands,
        right,
        sheet::styled(
            "wheel.workshop.bar",
            Node {
                width: percent(100.),
                flex_shrink: 0.,
                align_items: AlignItems::Center,
                ..default()
            },
        ),
    );
    let filter = &draw.state.shop;
    label(commands, skins, bar, tr!("Type to search"), Some(DIM));
    let spec = SearchSpec {
        text: &filter.search,
        width: px(155.),
        max: 50,
        ..default()
    };
    let field = search(commands, skins, bar, spec);
    commands.entity(field).observe(searched);
    let options = FILTERS
        .map(|caption| oteryn_client_ui::localization::tr(caption).to_owned())
        .to_vec();
    let field = combo(commands, skins, bar, options, filter.filter, 155.);
    commands.entity(field).observe(filtered);
    let holder = commands
        .spawn((
            oteryn_client_ui_bevy::frame(skins.inset.clone(), [1.; 4]),
            sheet::styled(
                "wheel.mods",
                Node {
                    width: percent(100.),
                    flex_grow: 1.,
                    min_height: px(0.),
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
            ),
            ChildOf(right),
        ))
        .id();
    let entries = entries(draw);
    let list = list(
        commands,
        holder,
        ListSpec {
            cells: Cells::Tiles(CELL),
            count: entries.len(),
            selected: position(&entries, filter.modifier),
            remember: None,
        },
    );
    commands.entity(list).observe(fill).observe(chosen);
    View {
        details: Region::new(details),
        list,
        entries,
    }
}

fn details(panel: &WheelPanel, state: &State) -> Option<Details> {
    let modifier = state.shop.modifier?;
    let grade = wording::active_grade(panel, modifier);
    let cost = panel.confirmed_atelier.as_ref().and_then(|atelier| {
        let next = panel.grade(modifier.0, modifier.1) + 1;
        let quote = atelier
            .grade_quotes
            .iter()
            .find(|quote| quote.kind == modifier.0 && quote.grade == next)?;
        Some(Cost {
            grade: next,
            gold: quote.gold,
            fragments: quote.fragments,
            short: [
                wording::gold(panel).is_some_and(|gold| gold < quote.gold),
                wording::fragments(panel, modifier.0)
                    .is_some_and(|owned| owned < u64::from(quote.fragments)),
            ],
        })
    });
    Some(Details {
        modifier,
        name: wording::modifier_name(panel, modifier),
        grade,
        effects: [0, 1, 2, 3].map(|grade| wording::effects(panel, modifier, grade)),
        cost,
        ready: gems_changeable(panel, state) && panel.reshape_offer.is_none(),
    })
}

impl View {
    pub fn show(&mut self, commands: &mut Commands, draw: &Draw, lists: &mut Query<&mut List>) {
        let holder = self.details.entity;
        let next = details(draw.panel, draw.state);
        self.details.show(commands, next, |commands, details| {
            if let Some(details) = details {
                show_details(commands, draw.skins, holder, details);
            } else {
                let text = tr!("There are no mods that match your filters.");
                label(commands, draw.skins, holder, text, Some(DIM));
            }
        });
        let entries = entries(draw);
        let selected = position(&entries, draw.state.shop.modifier);
        if let Ok(mut list) = lists.get_mut(self.list) {
            if entries != self.entries {
                list.show(entries.len(), selected);
                self.entries = entries;
            } else if list.selected() != selected {
                list.select(selected);
            }
        }
    }
}

/// A circle of a grade and the line below it.
const CIRCLE: f32 = 54.;
const LINE: f32 = 49.;

/// Puts a wrapped text in the middle of its column.
fn centre(commands: &mut Commands, text: Entity) {
    commands
        .entity(text)
        .try_insert(TextLayout::justify(Justify::Center))
        .entry::<Node>()
        .and_modify(|mut node| {
            node.max_width = percent(100.);
            node.align_self = AlignSelf::Center;
        });
}

fn show_details(commands: &mut Commands, skins: &Skins, holder: Entity, details: &Details) {
    let name = label(commands, skins, holder, details.name.clone(), None);
    centre(commands, name);
    let area = scrolling(commands, holder);
    // The best grade is on top; a line leads from each circle to the one below it.
    for grade in (0_u8..4).rev() {
        let index = usize::from(grade);
        let active = grade == details.grade;
        let color = (!active).then_some(DIM);
        let row = group(
            commands,
            area,
            sheet::styled(
                "wheel.workshop.grade",
                Node {
                    width: percent(100.),
                    min_height: px(if grade == 0 { CIRCLE } else { CIRCLE + LINE }),
                    flex_shrink: 0.,
                    padding: UiRect::left(px(18.)),
                    align_items: AlignItems::FlexStart,
                    ..default()
                },
            ),
        );
        if grade > 0 {
            commands.spawn((
                sheet::styled(
                    "wheel.workshop.grade.line",
                    Node {
                        position_type: PositionType::Absolute,
                        left: px(18. + CIRCLE / 2. - 1.),
                        top: px(CIRCLE),
                        bottom: px(0.),
                        ..default()
                    },
                ),
                BackgroundColor(DIM),
                ChildOf(row),
            ));
        }
        // Without the picture of the circle the number of the grade stands in its place.
        let number = Picture::Letters(
            wording::GRADES[index].into(),
            if active { Color::WHITE } else { DIM },
        );
        let circle = parts::picture(
            commands,
            skins,
            row,
            &Picture::Local(art::CIRCLES[index], Box::new(number)),
            CIRCLE,
        );
        if let Some(icon) = art::modifier(details.modifier) {
            let [_, _, side, _] = icon.cell.unwrap_or_default();
            let side = side as f32;
            let at = ((CIRCLE - side) / 2.).floor();
            art::put(commands, skins, circle, icon, [at, at, side]);
        }
        let text = group(
            commands,
            row,
            sheet::styled(
                "wheel.workshop.grade.text",
                Node {
                    flex_grow: 1.,
                    flex_basis: px(0.),
                    min_width: px(0.),
                    min_height: px(CIRCLE),
                    flex_direction: FlexDirection::Column,
                    justify_content: JustifyContent::Center,
                    ..default()
                },
            ),
        );
        let mut lines = vec![lfmt!("Grade {}", wording::GRADES[index])];
        lines.extend(details.effects[index].iter().cloned());
        for line in lines {
            let line = label(commands, skins, text, line, color);
            centre(commands, line);
        }
    }
    let Some(cost) = &details.cost else {
        return;
    };
    let row = group(
        commands,
        holder,
        sheet::styled(
            "wheel.workshop.cost",
            Node {
                width: percent(100.),
                flex_shrink: 0.,
                align_items: AlignItems::Center,
                ..default()
            },
        ),
    );
    let short = cost.short.contains(&true);
    let entity = button(
        commands,
        skins,
        row,
        Kind::Enhance(details.modifier, cost.grade),
        tr!("Enhance"),
        64.,
        details.ready && !short,
    );
    let mut hint = Vec::new();
    if cost.short[0] {
        hint.push(lfmt!(
            "You need at least {} gold to enhance mods of this quality.",
            wording::grouped(cost.gold)
        ));
    }
    if cost.short[1] {
        hint.push(if details.modifier.0 == 0 {
            lfmt!(
                "You need at least {} lesser fragments to enhance mods of this quality.",
                cost.fragments
            )
        } else {
            lfmt!(
                "You need at least {} greater fragments to enhance mods of this quality.",
                cost.fragments
            )
        });
    }
    if hint.is_empty() {
        hint.push(tr!("Raises the grade of this mod in all your gems.").into());
    }
    commands
        .entity(entity)
        .try_insert(HoverText(hint.join("\n")));
    let kind = if details.modifier.0 == 0 {
        tr!("lesser")
    } else {
        tr!("greater")
    };
    for (picture, text, short) in [
        (
            art::GOLD,
            lfmt!("{} gold", wording::price(cost.gold)),
            cost.short[0],
        ),
        (
            art::FRAGMENTS[usize::from(details.modifier.0 != 0)],
            lfmt!("{} {kind} fragments", cost.fragments, kind = kind),
            cost.short[1],
        ),
    ] {
        let line = art::priced(commands, skins, row, picture);
        label(commands, skins, line, text, short.then_some(SHORT));
    }
}

/// A cell of the grid: the mod, its grade and how many gems hold it.
fn fill(event: On<FillCell>, state: Res<State>, skins: Res<Skins>, mut commands: Commands) {
    let Some(panel) = &state.seen else {
        return;
    };
    let Some(modifier) = shown(panel, &state.shop).get(event.index).copied() else {
        return;
    };
    let frame = commands
        .spawn((
            oteryn_client_ui_bevy::frame(skins.inset.clone(), [1.; 4]),
            sheet::styled(
                "wheel.workshop.mod",
                Node {
                    width: px(CELL.x - 5.),
                    height: px(CELL.y - 5.),
                    margin: px(1.).all(),
                    flex_direction: FlexDirection::Column,
                    justify_content: JustifyContent::SpaceBetween,
                    align_items: AlignItems::Center,
                    flex_shrink: 0.,
                    overflow: Overflow::clip(),
                    ..default()
                },
            ),
            Pickable::IGNORE,
            ChildOf(event.cell),
        ))
        .id();
    let name = wording::modifier_name(panel, modifier);
    let grade = wording::GRADES[usize::from(wording::active_grade(panel, modifier))];
    let count = holding(panel, modifier).count();
    let foot = if count > 0 {
        lfmt!("Grade {grade}   x {count}", grade = grade, count = count)
    } else {
        lfmt!("Grade {grade}", grade = grade)
    };
    // The picture of the mod stands for its name in the middle of the cell.
    let icon = art::modifier(modifier).filter(|_| state.faces.is_some());
    let hint = if let Some(icon) = icon {
        let [_, _, side, _] = icon.cell.unwrap_or_default();
        let side = side as f32;
        let middle = ((CELL - 5. - side) / 2.).floor();
        art::put(
            &mut commands,
            &skins,
            frame,
            icon,
            [middle.x, middle.y, side],
        );
        // Keeps the line below at the bottom.
        group(&mut commands, frame, Node::default());
        name
    } else {
        let line = label(&mut commands, &skins, frame, name, None);
        centre(&mut commands, line);
        String::new()
    };
    let line = label(&mut commands, &skins, frame, foot, Some(DIM));
    centre(&mut commands, line);
    commands.entity(event.cell).try_insert(HoverText(hint));
}

fn chosen(event: On<ValueChange<usize>>, mut state: ResMut<State>) {
    let modifier = state
        .seen
        .as_ref()
        .and_then(|panel| shown(panel, &state.shop).get(event.value).copied());
    if modifier.is_some() {
        state.shop.modifier = modifier;
        state.touched = true;
    }
}
fn searched(event: On<ValueChange<String>>, mut state: ResMut<State>) {
    state.shop.search.clone_from(&event.value);
    state.touched = true;
}
fn filtered(event: On<ValueChange<usize>>, mut state: ResMut<State>) {
    state.shop.filter = event.value;
    state.touched = true;
}
