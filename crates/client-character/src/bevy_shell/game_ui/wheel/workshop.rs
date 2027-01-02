//! The Fragment Workshop tab: the four grades of the chosen mod at the left, all mods with
//! their grade at the right.
use super::{
    atelier::cells,
    parts::{Cells, FillCell, HoverText, ListSpec, SearchSpec, combo, grid, search},
    shell::{DIM, button, explained_box, group, label, pager, scrolling},
    *,
};
use crate::bevy_shell::{gameplay_dialogs::popup::context_caption as words, ui::sheet};
use bevy::ui_widgets::ValueChange;

/// Five columns and six rows of mods are a page.
const CELL: Vec2 = Vec2::new(121., 82.);
const PAGE: usize = 30;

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
    /// The revealed gems that hold the mod, and whether one of them is in a vessel.
    gems: usize,
    vessel: bool,
    /// What it gives at its grade.
    told: String,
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
    page: usize,
    /// The page, the number of pages and how many mods they hold.
    count: Region<(usize, usize, usize)>,
    /// The promotion points that the mods of grade IV give, once the server told them.
    bonus: Region<Option<u32>>,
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
            || wording::effects(panel, *modifier, wording::active_grade(panel, *modifier))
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
            vessel: holding(draw.panel, modifier).any(|gem| gem.vessel),
            told: wording::told(draw.panel, modifier),
        })
        .collect()
}
fn position(entries: &[Entry], modifier: Option<Modifier>) -> Option<usize> {
    entries
        .iter()
        .position(|entry| Some(entry.modifier) == modifier)
}

/// The mod in a cell of the page that is shown.
fn on_page(panel: &WheelPanel, filter: &ShopFilter, index: usize) -> Option<Modifier> {
    let all = shown(panel, filter);
    let selected = all
        .iter()
        .position(|modifier| Some(*modifier) == filter.modifier);
    let (page, _) = page(all.len(), PAGE, filter.page, selected);
    all.get(page * PAGE + index).copied()
}

pub fn build(commands: &mut Commands, draw: &Draw, parent: Entity) -> View {
    let skins = draw.skins;
    let left = group(
        commands,
        parent,
        sheet::styled(
            "wheel.column",
            Node {
                width: px(352.),
                ..default()
            },
        ),
    );
    let help = words(
        "Each mod that you raise to grade IV gives one promotion point.",
        "Każda modyfikacja podniesiona do poziomu IV daje jeden punkt awansu.",
    );
    let bonus = explained_box(
        commands,
        skins,
        left,
        words("Bonus Summary", "Suma premii"),
        Vec2::new(352., 60.),
        (help, true),
    );
    let details = explained_box(
        commands,
        skins,
        left,
        tr!("Enhance Mod Grade"),
        Vec2::new(352., 457.),
        (tr!("Raises the grade of this mod in all your gems."), false),
    );
    let right = group(commands, parent, sheet::named("wheel.workshop"));
    let bar = group(commands, right, sheet::named("wheel.workshop.bar"));
    let filter = &draw.state.shop;
    let spec = SearchSpec {
        text: &filter.search,
        width: px(155.),
        max: 50,
        clear: true,
        hint: words("Type to search", "Szukaj"),
        ..default()
    };
    let field = search(commands, skins, bar, spec);
    commands.entity(field).observe(searched);
    let options = FILTERS
        .map(|caption| oteryn_client_ui::localization::tr(caption).to_owned())
        .to_vec();
    let field = combo(commands, skins, bar, options, filter.filter, 155.);
    commands.entity(field).observe(filtered);
    let pages = group(commands, bar, sheet::named("wheel.workshop.count"));
    let holder = commands
        .spawn((
            oteryn_client_ui_bevy::frame(skins.inset.clone(), [1.; 4]),
            sheet::named("wheel.mods"),
            ChildOf(right),
        ))
        .id();
    let entries = entries(draw);
    let selected = position(&entries, filter.modifier);
    let (page, _) = page(entries.len(), PAGE, filter.page, selected);
    let (count, selected) = cells(entries.len(), selected, (page, PAGE));
    let list = grid(
        commands,
        holder,
        ListSpec {
            cells: Cells::Tiles(CELL),
            count,
            selected,
            remember: None,
        },
    );
    commands.entity(list).observe(fill).observe(chosen);
    View {
        details: Region::new(details),
        list,
        entries,
        page,
        count: Region::new(pages),
        bonus: Region::new(bonus),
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
        // What is above the points of level, tasks and pilgrimage comes from the mods.
        let points = diagram::metadata(draw.panel)
            .map(|reply| reply.available.saturating_sub(reply.unlock_points));
        let holder = self.bonus.entity;
        self.bonus.show(commands, points, |commands, points| {
            if let Some(points) = points {
                let text = words("+{} Promotion Points", "Punkty awansu: +{}");
                let text = text.replace("{}", &points.to_string());
                label(commands, draw.skins, holder, text, None);
            }
        });
        let filter = &draw.state.shop;
        let entries = entries(draw);
        let selected = position(&entries, filter.modifier);
        let (page, pages) = page(entries.len(), PAGE, filter.page, selected);
        let (count, selected) = cells(entries.len(), selected, (page, PAGE));
        if let Ok(mut list) = lists.get_mut(self.list) {
            if entries != self.entries || page != self.page {
                list.show(count, selected);
                self.entries = entries;
                self.page = page;
            } else if list.selected() != selected {
                list.select(selected);
            }
        }
        let holder = self.count.entity;
        let next = (page, pages, self.entries.len());
        self.count
            .show(commands, next, |commands, (page, pages, count)| {
                let text = words("Page {} / {} ({} Mods)", "Strona {} / {} (modyfikacje: {})")
                    .replacen("{}", &(page + 1).to_string(), 1)
                    .replacen("{}", &pages.to_string(), 1)
                    .replacen("{}", &count.to_string(), 1);
                pager(commands, draw.skins, holder, (*page, *pages), text, "");
            });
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
        // What a lower grade gave counts as reached.
        let active = grade <= details.grade;
        let color = (!active).then_some(DIM);
        let row = group(
            commands,
            area,
            sheet::styled(
                "wheel.workshop.grade",
                Node {
                    min_height: px(if grade == 0 { CIRCLE } else { CIRCLE + LINE }),
                    ..default()
                },
            ),
        );
        if grade > 0 {
            let line = group(commands, row, sheet::named("wheel.workshop.grade.line"));
            let plain = commands
                .spawn((
                    sheet::named("wheel.workshop.grade.line.plain"),
                    BackgroundColor(DIM),
                    ChildOf(line),
                ))
                .id();
            let tint = if active { Color::WHITE } else { DIM };
            parts::local_over(commands, line, plain, art::GRADE_LINE, LINE, tint);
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
                    min_height: px(CIRCLE),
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
    let row = group(commands, holder, sheet::named("wheel.workshop.cost"));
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
    for (picture, text, short, width) in [
        (art::GOLD, wording::price(cost.gold), cost.short[0], 90.),
        (
            art::FRAGMENTS[usize::from(details.modifier.0 != 0)],
            cost.fragments.to_string(),
            cost.short[1],
            60.,
        ),
    ] {
        art::priced(commands, skins, row, picture, (text, short, width));
    }
}

/// A cell of the grid: the mod, its grade and how many gems hold it.
fn fill(event: On<FillCell>, state: Res<State>, skins: Res<Skins>, mut commands: Commands) {
    let Some(panel) = &state.seen else {
        return;
    };
    let Some(modifier) = on_page(panel, &state.shop, event.index) else {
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
                    ..default()
                },
            ),
            Pickable::IGNORE,
            ChildOf(event.cell),
        ))
        .id();
    let level = wording::active_grade(panel, modifier);
    let grade = wording::GRADES[usize::from(level)];
    let count = holding(panel, modifier).count();
    let held = holding(panel, modifier).any(|gem| gem.vessel);
    let foot = if count > 0 {
        lfmt!("Grade {grade}   x {count}", grade = grade, count = count)
    } else {
        lfmt!("Grade {grade}", grade = grade)
    };
    // The picture of the mod alone fills the cell; without one its name and grade do.
    let icon = art::modifier(modifier).filter(|_| state.faces.is_some());
    if let Some(icon) = icon {
        let ground = art::graded(&mut commands, &skins, frame, icon, level);
        let middle = ((CELL - 5. - art::GROUND) / 2.).floor();
        commands
            .entity(ground)
            .entry::<Node>()
            .and_modify(move |mut node| {
                node.position_type = PositionType::Absolute;
                node.left = px(middle.x);
                node.top = px(middle.y);
            });
        if held {
            let place = group(&mut commands, frame, sheet::named("wheel.atelier.held"));
            commands.entity(place).try_insert(Pickable::IGNORE);
            parts::picture(
                &mut commands,
                &skins,
                place,
                &art::optional(art::SOCKETED),
                12.,
            );
        }
    } else {
        let name = wording::modifier_name(panel, modifier);
        let line = label(&mut commands, &skins, frame, name, None);
        centre(&mut commands, line);
        if held {
            let line = label(&mut commands, &skins, frame, tr!("In vessel"), None);
            centre(&mut commands, line);
        }
        let line = label(&mut commands, &skins, frame, foot, Some(DIM));
        centre(&mut commands, line);
    }
    let mut hint = wording::told(panel, modifier);
    if count > 0 {
        let text = words(
            "This mod can be found {} time(s) on your gems.",
            "Ta modyfikacja jest na twoich klejnotach {} raz(y).",
        );
        hint.push('\n');
        hint.push_str(&text.replace("{}", &count.to_string()));
    }
    if held {
        hint.push('\n');
        hint.push_str(words(
            "One of these gems is in a vessel.",
            "Jeden z tych klejnotów jest w naczyniu.",
        ));
    }
    commands.entity(event.cell).try_insert(HoverText(hint));
}

fn chosen(event: On<ValueChange<usize>>, mut state: ResMut<State>) {
    let modifier = state
        .seen
        .as_ref()
        .and_then(|panel| on_page(panel, &state.shop, event.value));
    if modifier.is_some() {
        state.shop.modifier = modifier;
        state.touched = true;
    }
}
fn searched(event: On<ValueChange<String>>, mut state: ResMut<State>) {
    state.shop.search.clone_from(&event.value);
    state.shop.page = None;
    state.touched = true;
}
fn filtered(event: On<ValueChange<usize>>, mut state: ResMut<State>) {
    state.shop.filter = event.value;
    state.shop.page = None;
    state.touched = true;
}
