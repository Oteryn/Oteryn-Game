//! The Gem Atelier tab: the vessels in a row on top; below it the chosen gem with everything it
//! can do at the left, the revealed gems in the middle and the unrevealed ones at the right.
use super::{
    parts::{
        Cells, FillCell, HoverText, ListSpec, SearchSpec, check_box, combo, grid, picture, search,
    },
    shell::{DIM, button, explained_box, group, label, pager, scrolling},
    *,
};
use crate::bevy_shell::{gameplay_dialogs::popup::context_caption as words, ui::sheet};
use bevy::{input_focus::tab_navigation::TabIndex, ui_widgets::ValueChange};

/// One gem of the grid.
#[derive(Clone, PartialEq)]
struct Entry {
    id: Gem,
    quality: u8,
    locked: bool,
    vessel: bool,
    /// The names of its mods with their grades and values.
    modifiers: Vec<String>,
}
/// The height of the boxes below the vessels and the width of the two at the sides.
const LOWER: f32 = 369.;
const SIDE: f32 = 146.;
/// Four columns and three rows of gems are a page.
const CELL: Vec2 = Vec2::new(165., 113.);
const PAGE: usize = 12;
/// The room of a full-width button in a box at the side, and of one beside a scroll bar.
const WIDE: f32 = 132.;
const NARROW: f32 = 120.;
/// The gems of one quality at hand, their price, and what keeps the player from revealing one.
type ShownKind = (Option<u64>, Option<u64>, bool, Vec<String>);
#[derive(PartialEq)]
struct Unrevealed {
    names: [String; 3],
    kinds: Vec<ShownKind>,
    ready: bool,
    /// Whether the last answer of the server found the player outside a temple.
    outside: bool,
}
#[derive(PartialEq)]
struct Line {
    modifier: Modifier,
    name: String,
    grade: u8,
    effects: Vec<String>,
    cost: String,
}
#[derive(PartialEq)]
struct Details {
    id: Gem,
    quality: u8,
    name: String,
    locked: bool,
    /// The vessel that holds the gem, and the one it can go to.
    held: Option<u8>,
    target: Option<u8>,
    lines: Vec<Line>,
    /// The kept and the offered mod of a paid reshape.
    offer: Option<[String; 2]>,
    returned: String,
    ready: bool,
}

pub struct View {
    vessels: Region<Vec<vessels::Shown>>,
    unrevealed: Region<Unrevealed>,
    details: Region<Option<Details>>,
    list: Entity,
    entries: Vec<Entry>,
    page: usize,
    empty: Region<bool>,
    /// The page, the number of pages and how many gems they hold.
    count: Region<(usize, usize, usize)>,
}

/// The gems that pass the search and the filters, in the server's order.
pub fn shown<'a>(
    panel: &'a WheelPanel,
    filter: &GemFilter,
) -> impl Iterator<Item = &'a model::atelier::GemView> {
    let words = filter.search.trim().to_lowercase();
    let (quality, locked) = (filter.quality, filter.locked);
    panel
        .confirmed_atelier
        .iter()
        .flat_map(|atelier| &atelier.gems)
        .filter(move |gem| {
            quality.is_none_or(|quality| gem.quality == quality)
                && (!locked || gem.locked)
                && (words.is_empty() || matches(panel, gem, &words))
        })
}
/// A word is found in the names of the mods and in what they do.
fn matches(panel: &WheelPanel, gem: &model::atelier::GemView, words: &str) -> bool {
    wording::modifiers(gem).into_iter().any(|modifier| {
        wording::modifier_name(panel, modifier)
            .to_lowercase()
            .contains(words)
            || wording::effects(panel, modifier, wording::active_grade(panel, modifier))
                .iter()
                .any(|line| line.to_lowercase().contains(words))
    })
}

/// Keeps the chosen gem; when it is gone or filtered away, the first one shown is chosen.
pub(super) fn settle(state: &mut State, panel: &WheelPanel) {
    if state.tab != GEMS {
        return;
    }
    if let Some(offer) = panel.reshape_offer {
        // The choice the player paid for comes first.
        if state.gems.gem != Some(offer.gem) {
            state.gems = GemFilter {
                gem: Some(offer.gem),
                ..default()
            };
            state.rebuild();
        }
        return;
    }
    let vessels = wording::vessels(panel);
    let vessel = state
        .gems
        .vessel
        .and_then(|slot| vessels.get(usize::from(slot)));
    let mut first = None;
    for gem in shown(panel, &state.gems) {
        if Some(gem.id) == state.gems.gem {
            return;
        }
        if first.is_none() && vessel.is_none_or(|vessel| vessel.takes(gem.quality)) {
            first = Some(gem.id);
        }
    }
    let first = first.or_else(|| shown(panel, &state.gems).next().map(|gem| gem.id));
    state.gems.gem = first;
}

/// A click on a vessel chooses its gem; an empty one chooses the first gem that fits.
pub(super) fn choose_vessel(state: &mut State, slot: u8) {
    let held = state.seen.as_ref().and_then(|panel| {
        wording::vessels(panel)
            .get(usize::from(slot))
            .and_then(|vessel| vessel.gem)
    });
    state.gems = GemFilter {
        gem: held,
        vessel: Some(slot),
        ..default()
    };
    state.rebuild();
}

fn entries(draw: &Draw) -> Vec<Entry> {
    shown(draw.panel, &draw.state.gems)
        .map(|gem| Entry {
            id: gem.id,
            quality: gem.quality,
            locked: gem.locked,
            vessel: gem.vessel,
            modifiers: wording::modifiers(gem)
                .into_iter()
                .map(|modifier| wording::told(draw.panel, modifier))
                .collect(),
        })
        .collect()
}
fn position(entries: &[Entry], gem: Option<Gem>) -> Option<usize> {
    entries.iter().position(|entry| Some(entry.id) == gem)
}

/// The page of `entries` that is shown, and how many there are.
fn turned(entries: &[Entry], filter: &GemFilter) -> (usize, usize) {
    page(
        entries.len(),
        PAGE,
        filter.page,
        position(entries, filter.gem),
    )
}
/// The gem in a cell of the page that is shown.
fn on_page<'a>(
    panel: &'a WheelPanel,
    filter: &GemFilter,
    index: usize,
) -> Option<&'a model::atelier::GemView> {
    let all: Vec<_> = shown(panel, filter).collect();
    let selected = all.iter().position(|gem| Some(gem.id) == filter.gem);
    let (page, _) = page(all.len(), PAGE, filter.page, selected);
    all.get(page * PAGE + index).copied()
}
/// How many of `count` cells stand on `page`, and which of them is `selected`.
pub(super) fn cells(
    count: usize,
    selected: Option<usize>,
    (page, size): (usize, usize),
) -> (usize, Option<usize>) {
    let first = page * size;
    let selected = selected
        .and_then(|index| index.checked_sub(first))
        .filter(|index| *index < size);
    (count.saturating_sub(first).min(size), selected)
}

pub fn build(commands: &mut Commands, draw: &Draw, page: Entity) -> View {
    let skins = draw.skins;
    let column = group(commands, page, sheet::named("wheel.atelier"));
    let head = group(commands, column, sheet::named("wheel.atelier.title"));
    let title = words(
        "Select a Vessel to Modify Gems",
        "Wybierz naczynie, aby zmienić klejnoty",
    );
    label(commands, skins, head, title, None);
    let vessels = group(commands, column, sheet::named("wheel.vessels"));
    commands
        .entity(vessels)
        .try_insert(Name::new("wheel.vessels"));
    let lower = group(
        commands,
        column,
        sheet::styled(
            "wheel.atelier.lower",
            Node {
                height: px(LOWER),
                ..default()
            },
        ),
    );
    let size = Vec2::new(SIDE, LOWER);
    let help = words(
        "The chosen gem. Put it into a vessel, give it other mods or dismantle it for fragments.",
        "Wybrany klejnot. Umieść go w naczyniu, zmień jego modyfikacje albo rozbij na fragmenty.",
    );
    let title = words("Modify Gem", "Zmiana klejnotu");
    let details = explained_box(commands, skins, lower, title, size, (help, true));
    let middle = group(commands, lower, sheet::named("wheel.atelier.middle"));
    let help = words(
        "Your gems that are not revealed yet. Reveal one in a temple to learn its mods.",
        "Twoje nieodkryte klejnoty. Odkryj je w świątyni, aby poznać ich modyfikacje.",
    );
    let title = tr!("Gem Revelation");
    let unrevealed = explained_box(commands, skins, lower, title, size, (help, true));
    let bar = group(commands, middle, sheet::named("wheel.atelier.bar"));
    let filter = &draw.state.gems;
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
    let qualities = vec![
        tr!("All Qualities").to_owned(),
        tr!("Lesser Gems").into(),
        tr!("Regular Gems").into(),
        tr!("Greater Gems").into(),
    ];
    let picked = filter.quality.map_or(0, |quality| usize::from(quality) + 1);
    let field = combo(commands, skins, bar, qualities, picked, 155.);
    commands.entity(field).observe(quality);
    let field = check_box(commands, skins, bar, tr!("Locked only"), filter.locked);
    commands.entity(field).observe(locked);
    let pages = group(commands, bar, sheet::named("wheel.atelier.count"));
    let holder = commands
        .spawn((
            oteryn_client_ui_bevy::frame(skins.inset.clone(), [1.; 4]),
            sheet::named("wheel.gems"),
            ChildOf(middle),
        ))
        .id();
    let empty = group(commands, holder, Node::default());
    let entries = entries(draw);
    let (page, _) = turned(&entries, filter);
    let selected = position(&entries, filter.gem);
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
        vessels: Region::new(vessels),
        unrevealed: Region::new(unrevealed),
        details: Region::new(details),
        list,
        entries,
        page,
        empty: Region::new(empty),
        count: Region::new(pages),
    }
}

fn details(panel: &WheelPanel, state: &State) -> Option<Details> {
    let gem = wording::gem(panel, state.gems.gem?)?;
    let vessels = wording::vessels(panel);
    let slot = |found: Option<usize>| found.and_then(|slot| u8::try_from(slot).ok());
    let held = slot(vessels.iter().position(|vessel| vessel.gem == Some(gem.id)));
    // Only the vessel the player chose; without one an empty vessel, else the first that takes
    // the gem.
    // The four vessels of an older server belong to the gem's domain.
    let fits = |index: usize| {
        vessels.get(index).is_some_and(|vessel| {
            vessel.takes(gem.quality) && (panel.atelier_v2 || usize::from(gem.domain) == index)
        })
    };
    let target = if let Some(chosen) = state.gems.vessel.map(usize::from) {
        Some(chosen).filter(|index| fits(*index))
    } else {
        (0..vessels.len())
            .find(|index| fits(*index) && vessels[*index].gem.is_none())
            .or_else(|| (0..vessels.len()).find(|index| fits(*index)))
    };
    let offer = panel
        .reshape_offer
        .filter(|offer| offer.gem == gem.id)
        .map(|offer| {
            let kind = u8::from(offer.position == 3);
            [offer.current, offer.draw].map(|id| wording::modifier_name(panel, (kind, id)))
        });
    let quote = panel.confirmed_atelier.as_ref().and_then(|atelier| {
        atelier
            .quality_quotes
            .iter()
            .find(|quote| quote.quality == gem.quality)
    });
    Some(Details {
        id: gem.id,
        quality: gem.quality,
        name: wording::gem_name(panel, gem.quality),
        locked: gem.locked,
        held,
        target: slot(target),
        lines: wording::modifiers(gem)
            .into_iter()
            .enumerate()
            .map(|(index, modifier)| {
                let grade = wording::active_grade(panel, modifier);
                let (gold, count, kind) = model::reshape_cost(index + 1);
                Line {
                    modifier,
                    name: wording::modifier_name(panel, modifier),
                    grade,
                    effects: wording::effects(panel, modifier, grade),
                    cost: lfmt!(
                        "Replace this mod for {} gold and {count} {kind} {}.",
                        wording::grouped(gold),
                        if count == 1 {
                            tr!("fragment")
                        } else {
                            tr!("fragments")
                        },
                        count = count,
                        kind = kind
                    ),
                }
            })
            .collect(),
        offer,
        returned: quote.map_or_else(String::new, |quote| {
            lfmt!(
                "Gives {} to {} {} fragments.",
                quote.fragment_min,
                quote.fragment_max,
                if quote.fragment_kind == 0 {
                    tr!("lesser")
                } else {
                    tr!("greater")
                }
            )
        }),
        ready: gems_changeable(panel, state),
    })
}

impl View {
    pub fn show(&mut self, commands: &mut Commands, draw: &Draw, lists: &mut Query<&mut List>) {
        let (skins, panel, state) = (draw.skins, draw.panel, draw.state);
        let next = wording::vessels(panel)
            .iter()
            .enumerate()
            .map(|(slot, vessel)| vessels::Shown {
                quality: vessel.quality,
                open: vessel.open,
                selected: state.gems.vessel.map(usize::from) == Some(slot),
                hint: vessel.hint(panel),
                gem: vessel
                    .gem
                    .and_then(|id| wording::gem(panel, id))
                    .map(|gem| (gem.quality, wording::modifiers(gem))),
            })
            .collect();
        let holder = self.vessels.entity;
        self.vessels.show(commands, next, |commands, next| {
            vessels::frames(commands, draw, holder, next);
        });
        let owned = panel.confirmed_resources;
        let next = Unrevealed {
            names: [0, 1, 2].map(|quality| wording::gem_name(panel, quality)),
            kinds: (0..3)
                .map(|quality| {
                    let count = owned.map(|owned| match quality {
                        0 => owned.lesser_gems,
                        1 => owned.regular_gems,
                        _ => owned.greater_gems,
                    });
                    let price = panel.confirmed_atelier.as_ref().and_then(|atelier| {
                        let mut quotes = atelier.quality_quotes.iter();
                        Some(quotes.find(|quote| quote.quality == quality)?.reveal_gold)
                    });
                    let short = wording::gold(panel)
                        .zip(price)
                        .is_some_and(|(gold, price)| gold < price);
                    (count, price, short, obstacles(panel, count, price, short))
                })
                .collect(),
            ready: gems_changeable(panel, state) && panel.reshape_offer.is_none(),
            outside: panel.in_temple == Some(false),
        };
        let holder = self.unrevealed.entity;
        self.unrevealed.show(commands, next, |commands, next| {
            for (quality, kind) in (0_u8..).zip(&next.kinds) {
                reveal(
                    commands,
                    draw,
                    holder,
                    quality,
                    kind,
                    (next.ready, next.outside),
                );
            }
        });
        let holder = self.details.entity;
        self.details
            .show(commands, details(panel, state), |commands, details| {
                if let Some(details) = details {
                    show_details(commands, draw, holder, details);
                }
            });
        let entries = entries(draw);
        let (page, pages) = turned(&entries, &state.gems);
        let selected = position(&entries, state.gems.gem);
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
                let text = words("Page {} / {} ({} Gems)", "Strona {} / {} (klejnoty: {})")
                    .replacen("{}", &(page + 1).to_string(), 1)
                    .replacen("{}", &pages.to_string(), 1)
                    .replacen("{}", &count.to_string(), 1);
                let hint = words(
                    "The number of your revealed gems. You can carry a maximum of 225.",
                    "Liczba twoich odkrytych klejnotów. Możesz mieć ich najwyżej 225.",
                );
                pager(commands, skins, holder, (*page, *pages), text, hint);
            });
        let holder = self.empty.entity;
        self.empty
            .show(commands, self.entries.is_empty(), |commands, empty| {
                if *empty {
                    let text = tr!("There are no gems that match your filters.");
                    label(commands, skins, holder, text, Some(DIM));
                }
            });
    }
}

/// The server keeps at most this many revealed gems.
const MOST_GEMS: usize = 225;

/// Every reason why a gem cannot be revealed, as in OTClient's `showGemRevelation`.
fn obstacles(
    panel: &WheelPanel,
    count: Option<u64>,
    price: Option<u64>,
    short: bool,
) -> Vec<String> {
    let mut reasons = Vec::new();
    if let Some(price) = price.filter(|_| short) {
        reasons.push(lfmt!(
            "You need at least {} gold to reveal gems of this quality.",
            wording::grouped(price)
        ));
    }
    if count == Some(0) {
        reasons.push(tr!("You have no unrevealed gems of this quality.").into());
    }
    if panel
        .confirmed_atelier
        .as_ref()
        .is_some_and(|atelier| atelier.gems.len() >= MOST_GEMS)
    {
        reasons.push(
            tr!("You can carry a maximum of 225 revealed gems. Destroy some to reveal more.")
                .into(),
        );
    }
    reasons
}

/// One quality of unrevealed gems with its button and price.
fn reveal(
    commands: &mut Commands,
    draw: &Draw,
    parent: Entity,
    quality: u8,
    (count, price, short, obstacles): &(Option<u64>, Option<u64>, bool, Vec<String>),
    (ready, outside): (bool, bool),
) {
    let skins = draw.skins;
    let block = group(commands, parent, sheet::named("wheel.atelier.reveal"));
    picture(commands, skins, block, &draw.gem(quality), 32.);
    let count_text = count.map_or("?".to_owned(), wording::grouped);
    let name = label(
        commands,
        skins,
        block,
        format!(
            "{} (x {count_text})",
            wording::gem_name(draw.panel, quality)
        ),
        None,
    );
    commands
        .entity(name)
        .try_insert(TextLayout::justify(Justify::Center));
    let row = group(commands, block, sheet::named("wheel.atelier.reveal.row"));
    let entity = button(
        commands,
        skins,
        row,
        Kind::Reveal(quality),
        tr!("Reveal"),
        60.,
        ready && price.is_some() && obstacles.is_empty(),
    );
    let mods = match quality {
        0 => tr!("A lesser gem has one random basic mod."),
        1 => tr!("A regular gem has two random basic mods."),
        _ => tr!("A greater gem has two random basic mods and one supreme mod."),
    };
    let mut hint = obstacles.clone();
    if outside {
        // The player may have walked since, so this alone keeps no button off.
        hint.push(tr!("You must be inside a temple to reveal gems.").into());
    }
    hint.push(mods.into());
    let hint = hint.join("\n");
    commands.entity(entity).try_insert(HoverText(hint));
    let price = price.map_or("-".to_owned(), wording::price);
    art::priced(commands, skins, row, art::GOLD, (price, *short, 69.));
}

/// A text in the middle of its line.
fn centred(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    text: String,
    color: Option<Color>,
) {
    let entity = label(commands, skins, parent, text, color);
    commands
        .entity(entity)
        .try_insert(TextLayout::justify(Justify::Center))
        .entry::<Node>()
        .and_modify(|mut node| {
            node.max_width = percent(100.);
            node.align_self = AlignSelf::Center;
        });
}

fn show_details(commands: &mut Commands, draw: &Draw, holder: Entity, gem: &Details) {
    let skins = draw.skins;
    if let Some(slot) = gem.held {
        button(
            commands,
            skins,
            holder,
            Kind::Remove(slot),
            tr!("Remove from Vessel"),
            WIDE,
            gem.ready && gem.offer.is_none(),
        );
    } else {
        let entity = button(
            commands,
            skins,
            holder,
            Kind::Place(gem.id, gem.target.unwrap_or_default()),
            tr!("Place in Vessel"),
            WIDE,
            gem.ready && gem.offer.is_none() && gem.target.is_some(),
        );
        let hint = gem.target.map_or_else(
            || {
                if draw.state.gems.vessel.is_some() {
                    tr!("The selected vessel does not take this gem.").to_owned()
                } else {
                    tr!("No open vessel takes this gem.").to_owned()
                }
            },
            |slot| lfmt!("Puts the gem into vessel {}.", slot + 1),
        );
        commands.entity(entity).try_insert(HoverText(hint));
    }
    let big = picture(commands, skins, holder, &draw.gem(gem.quality), 64.);
    commands.entity(big).entry::<Node>().and_modify(|mut node| {
        node.align_self = AlignSelf::Center;
        node.flex_shrink = 0.;
    });
    centred(commands, skins, holder, gem.name.clone(), None);
    if let Some(slot) = gem.held {
        let text = lfmt!("In vessel {}", slot + 1);
        centred(commands, skins, holder, text, Some(DIM));
    }
    if let Some([current, draw]) = &gem.offer {
        let paid = tr!("Your reshape is paid.").to_owned();
        centred(commands, skins, holder, paid, None);
        for (keep, name) in [(true, current), (false, draw)] {
            let word = if keep { tr!("Keep") } else { tr!("Take") };
            centred(commands, skins, holder, name.clone(), None);
            let kind = Kind::KeepReshape(keep);
            button(commands, skins, holder, kind, word, WIDE, gem.ready);
        }
    }
    let area = scrolling(commands, holder);
    for line in &gem.lines {
        show_mod(commands, skins, area, gem, line);
    }
    if gem.offer.is_some() {
        return;
    }
    let entity = button(
        commands,
        skins,
        holder,
        Kind::Destroy(gem.id),
        words("Dismantle", "Rozbij"),
        WIDE,
        gem.ready && !gem.locked && gem.held.is_none(),
    );
    let hint = if gem.locked {
        tr!("Unlock the gem before you destroy it.").into()
    } else if gem.held.is_some() {
        tr!("Remove the gem from its vessel before you destroy it.").into()
    } else {
        gem.returned.clone()
    };
    if !hint.is_empty() {
        commands.entity(entity).try_insert(HoverText(hint));
    }
}

/// A mod of the chosen gem: its way to the workshop, what it does, and its reshape.
fn show_mod(commands: &mut Commands, skins: &Skins, area: Entity, gem: &Details, line: &Line) {
    let block = group(commands, area, sheet::named("wheel.atelier.mod"));
    let grade = wording::GRADES[usize::from(line.grade)];
    let name = commands
        .spawn((
            oteryn_client_ui_bevy::button(skins.buttons.clone(), NARROW),
            Control(Kind::Workshop(line.modifier)),
            HoverText(tr!("Show this mod in the Fragment Workshop").into()),
            ChildOf(block),
        ))
        .observe(activate)
        .id();
    commands
        .entity(name)
        .try_remove::<TabIndex>()
        .entry::<Node>()
        .and_modify(|mut node| {
            // A long name takes a second line.
            node.height = auto();
            node.min_height = px(20.);
        });
    commands
        .spawn((
            oteryn_client_ui_bevy::button_caption(
                format!("{} ({grade})", line.name),
                skins.font.clone(),
            ),
            ChildOf(name),
        ))
        .try_insert((
            TextLayout::justify(Justify::Center),
            sheet::named("wheel.atelier.mod.name"),
        ));
    for effect in &line.effects {
        centred(commands, skins, block, effect.clone(), None);
    }
    let row = group(commands, block, sheet::named("wheel.atelier.mod.icons"));
    if let Some(icon) = art::modifier(line.modifier) {
        parts::icon(commands, skins, row, icon, 35.);
    }
    let reshape = button(
        commands,
        skins,
        row,
        Kind::Reshape(gem.id, line.modifier),
        tr!("Reshape"),
        64.,
        gem.ready && !gem.locked && gem.offer.is_none(),
    );
    commands
        .entity(reshape)
        .try_insert(HoverText(if gem.locked {
            tr!("The gem must be unlocked first.").into()
        } else {
            line.cost.clone()
        }));
}

/// The small lock of a gem; a click opens or closes it.
fn lock(commands: &mut Commands, skins: &Skins, frame: Entity, gem: &model::atelier::GemView) {
    let hint = if gem.locked {
        tr!("Locked. Click to unlock the gem.")
    } else {
        tr!("Click to lock the gem.")
    };
    let entity = commands
        .spawn((
            bevy::ui_widgets::Button,
            Control(Kind::Lock(gem.id, !gem.locked)),
            HoverText(hint.into()),
            sheet::named("wheel.atelier.lock"),
            ChildOf(frame),
        ))
        .observe(activate)
        .id();
    // Without the pictures a letter tells the two apart.
    let (letter, color) = if gem.locked {
        ("L", Color::WHITE)
    } else {
        ("U", DIM)
    };
    let letter = Picture::Letters(letter.into(), color);
    let icon = Picture::Local(art::LOCKS[usize::from(gem.locked)], Box::new(letter));
    picture(commands, skins, entity, &icon, 12.);
}

/// A cell of the grid: the gem, its lock and its mods.
fn fill(event: On<FillCell>, state: Res<State>, skins: Res<Skins>, mut commands: Commands) {
    let Some(panel) = &state.seen else {
        return;
    };
    let Some(gem) = on_page(panel, &state.gems, event.index) else {
        return;
    };
    let draw = Draw {
        skins: &skins,
        panel,
        state: &state,
    };
    let frame = commands
        .spawn((
            oteryn_client_ui_bevy::frame(skins.inset.clone(), [1.; 4]),
            sheet::styled(
                "wheel.atelier.gem",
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
    picture(&mut commands, &skins, frame, &draw.gem(gem.quality), 32.);
    lock(&mut commands, &skins, frame, gem);
    if gem.vessel {
        let held = group(&mut commands, frame, sheet::named("wheel.atelier.held"));
        commands.entity(held).try_insert(Pickable::IGNORE);
        let line = label(&mut commands, &skins, held, tr!("In vessel"), Some(DIM));
        commands.entity(line).try_insert(Pickable::IGNORE);
        parts::local_over(&mut commands, held, line, art::SOCKETED, 12., Color::WHITE);
    }
    let row = group(&mut commands, frame, sheet::named("wheel.atelier.gem.mods"));
    commands.entity(row).try_insert(Pickable::IGNORE);
    let modifiers = wording::modifiers(gem);
    let names: Vec<String> = modifiers
        .iter()
        .map(|modifier| wording::modifier_name(panel, *modifier))
        .collect();
    // The pictures of the mods stand for their names where every mod has one.
    let icons: Option<Vec<_>> = modifiers
        .iter()
        .map(|modifier| art::modifier(*modifier))
        .collect::<Option<Vec<_>>>()
        .filter(|_| state.faces.is_some());
    if let Some(icons) = icons {
        for (icon, modifier) in icons.into_iter().zip(&modifiers) {
            let grade = wording::active_grade(panel, *modifier);
            art::graded(&mut commands, &skins, row, icon, grade);
        }
    } else {
        let line = label(&mut commands, &skins, row, names.join("\n"), None);
        commands
            .entity(line)
            .try_insert((Pickable::IGNORE, TextLayout::justify(Justify::Center)))
            .entry::<Node>()
            .and_modify(|mut node| node.max_width = percent(100.));
    }
    let hint: Vec<String> = modifiers
        .iter()
        .map(|modifier| wording::told(panel, *modifier))
        .collect();
    commands
        .entity(event.cell)
        .try_insert(HoverText(hint.join("\n")));
}

fn chosen(event: On<ValueChange<usize>>, mut state: ResMut<State>) {
    let gem = state
        .seen
        .as_ref()
        .and_then(|panel| on_page(panel, &state.gems, event.value).map(|gem| gem.id));
    if gem.is_some() {
        state.gems.gem = gem;
        state.touched = true;
    }
}
fn searched(event: On<ValueChange<String>>, mut state: ResMut<State>) {
    state.gems.search.clone_from(&event.value);
    state.gems.page = None;
    state.touched = true;
}
fn quality(event: On<ValueChange<usize>>, mut state: ResMut<State>) {
    state.gems.quality = event
        .value
        .checked_sub(1)
        .and_then(|quality| u8::try_from(quality).ok());
    state.gems.page = None;
    state.touched = true;
}
fn locked(event: On<ValueChange<bool>>, mut state: ResMut<State>) {
    state.gems.locked = event.value;
    state.gems.page = None;
    state.touched = true;
}
