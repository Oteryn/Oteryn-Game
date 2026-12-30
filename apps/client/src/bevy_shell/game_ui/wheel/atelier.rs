//! The Gem Atelier tab: the vessels and the unrevealed gems at the left, the chosen gem with
//! everything it can do at the top, and all revealed gems below.
use super::{
    parts::{
        Cells, FillCell, HoverText, ListSpec, SearchSpec, check_box, combo, list, picture, search,
    },
    shell::{DIM, SHORT, boxed, button, group, label, scrolling},
    *,
};
use bevy::ui_widgets::ValueChange;

/// One gem of the grid.
#[derive(Clone, PartialEq)]
struct Entry {
    id: Gem,
    quality: u8,
    locked: bool,
    vessel: bool,
    modifiers: Vec<String>,
}
#[derive(PartialEq)]
struct Holders {
    vessels: Vec<(Option<u8>, bool, bool, String)>,
    gems: Vec<Option<u8>>,
}
#[derive(PartialEq)]
struct Unrevealed {
    /// The gems at hand, their price, and whether that gold is short.
    kinds: Vec<(Option<u64>, Option<u64>, bool)>,
    ready: bool,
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

pub(super) struct View {
    vessels: Region<Holders>,
    unrevealed: Region<Unrevealed>,
    details: Region<Option<Details>>,
    list: Entity,
    entries: Vec<Entry>,
    empty: Region<bool>,
}

/// The gems that pass the search and the filters, in the server's order.
pub(super) fn shown<'a>(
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
            || wording::effects(panel, modifier, 0)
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
                .map(|modifier| wording::modifier_name(draw.panel, modifier))
                .collect(),
        })
        .collect()
}
fn position(entries: &[Entry], gem: Option<Gem>) -> Option<usize> {
    entries.iter().position(|entry| Some(entry.id) == gem)
}

pub(super) fn build(commands: &mut Commands, draw: &Draw, page: Entity) -> View {
    let skins = draw.skins;
    let column = |commands: &mut Commands, width: f32| {
        group(
            commands,
            page,
            Node {
                width: px(width),
                height: percent(100.),
                margin: UiRect::right(px(5.)),
                flex_shrink: 0.,
                flex_direction: FlexDirection::Column,
                row_gap: px(5.),
                ..default()
            },
        )
    };
    let left = column(commands, 146.);
    let vessels = boxed(commands, skins, left, tr!("Vessels"), Vec2::new(146., 154.));
    let unrevealed = boxed(
        commands,
        skins,
        left,
        tr!("Gem Revelation"),
        Vec2::new(146., 363.),
    );
    let right = column(commands, 812.);
    let details = boxed(commands, skins, right, tr!("Gem"), Vec2::new(812., 170.));
    let bar = group(
        commands,
        right,
        Node {
            width: percent(100.),
            height: px(20.),
            flex_shrink: 0.,
            column_gap: px(10.),
            align_items: AlignItems::Center,
            ..default()
        },
    );
    let filter = &draw.state.gems;
    label(commands, skins, bar, tr!("Type to search"), Some(DIM));
    let spec = SearchSpec {
        text: &filter.search,
        width: px(155.),
        max: 50,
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
    let holder = commands
        .spawn((
            oteryn_client_ui_bevy::frame(skins.inset.clone(), [1.; 4]),
            Node {
                width: percent(100.),
                flex_grow: 1.,
                min_height: px(0.),
                padding: px(2.).all(),
                flex_direction: FlexDirection::Column,
                ..default()
            },
            ChildOf(right),
        ))
        .id();
    let empty = group(commands, holder, Node::default());
    let entries = entries(draw);
    let list = list(
        commands,
        holder,
        ListSpec {
            cells: Cells::Tiles(Vec2::new(158., 106.)),
            count: entries.len(),
            selected: position(&entries, filter.gem),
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
        empty: Region::new(empty),
    }
}

fn details(panel: &WheelPanel, state: &State) -> Option<Details> {
    let gem = wording::gem(panel, state.gems.gem?)?;
    let vessels = wording::vessels(panel);
    let slot = |found: Option<usize>| found.and_then(|slot| u8::try_from(slot).ok());
    let held = slot(vessels.iter().position(|vessel| vessel.gem == Some(gem.id)));
    // The vessel the player chose, else an empty one, else the first one that takes the gem.
    // The four vessels of an older server belong to the gem's domain.
    let fits = |index: usize| {
        vessels.get(index).is_some_and(|vessel| {
            vessel.takes(gem.quality) && (panel.atelier_v2 || usize::from(gem.domain) == index)
        })
    };
    let target = state
        .gems
        .vessel
        .map(usize::from)
        .filter(|index| fits(*index))
        .or_else(|| (0..vessels.len()).find(|index| fits(*index) && vessels[*index].gem.is_none()))
        .or_else(|| (0..vessels.len()).find(|index| fits(*index)));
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
        let vessels = wording::vessels(panel);
        let next = Holders {
            vessels: vessels
                .iter()
                .enumerate()
                .map(|(slot, vessel)| {
                    (
                        vessel.quality,
                        vessel.open,
                        state.gems.vessel.map(usize::from) == Some(slot),
                        vessel.hint(panel),
                    )
                })
                .collect(),
            gems: vessels
                .iter()
                .map(|vessel| wording::gem(panel, vessel.gem?).map(|gem| gem.quality))
                .collect(),
        };
        let holder = self.vessels.entity;
        self.vessels.show(commands, next, |commands, next| {
            perks::vessel_tiles(commands, draw, holder, &next.vessels, &next.gems);
        });
        let owned = panel.confirmed_resources;
        let next = Unrevealed {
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
                    (count, price, short)
                })
                .collect(),
            ready: gems_changeable(panel, state) && panel.reshape_offer.is_none(),
        };
        let holder = self.unrevealed.entity;
        self.unrevealed.show(commands, next, |commands, next| {
            for (quality, kind) in (0_u8..).zip(&next.kinds) {
                reveal(commands, draw, holder, quality, *kind, next.ready);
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
        let selected = position(&entries, state.gems.gem);
        if let Ok(mut list) = lists.get_mut(self.list) {
            if entries != self.entries {
                list.show(entries.len(), selected);
                self.entries = entries;
            } else if list.selected() != selected {
                list.select(selected);
            }
        }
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

/// One quality of unrevealed gems with its button and price.
fn reveal(
    commands: &mut Commands,
    draw: &Draw,
    parent: Entity,
    quality: u8,
    (count, price, short): (Option<u64>, Option<u64>, bool),
    ready: bool,
) {
    let skins = draw.skins;
    let block = group(
        commands,
        parent,
        Node {
            width: percent(100.),
            height: px(106.),
            flex_shrink: 0.,
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::Center,
            row_gap: px(4.),
            ..default()
        },
    );
    picture(commands, skins, block, &draw.gem(quality), 32.);
    let count_text = count.map_or("?".to_owned(), wording::grouped);
    label(
        commands,
        skins,
        block,
        format!("{} (x {count_text})", wording::gem_name(quality)),
        None,
    );
    let entity = button(
        commands,
        skins,
        block,
        Kind::Reveal(quality),
        tr!("Reveal"),
        64.,
        ready && price.is_some() && !short && count != Some(0),
    );
    let hint = if count == Some(0) {
        tr!("You do not have a gem of this quality.").to_owned()
    } else if short {
        tr!("You do not have enough gold.").into()
    } else {
        tr!("Reveal one gem. Its mods are drawn at random.").into()
    };
    commands.entity(entity).try_insert(HoverText(hint));
    let line = art::priced(commands, skins, block, art::GOLD);
    label(
        commands,
        skins,
        line,
        price.map_or("-".to_owned(), |price| {
            lfmt!("{} gold", wording::price(price))
        }),
        short.then_some(SHORT),
    );
}

fn show_details(commands: &mut Commands, draw: &Draw, holder: Entity, gem: &Details) {
    let skins = draw.skins;
    let row = group(
        commands,
        holder,
        Node {
            width: percent(100.),
            height: percent(100.),
            column_gap: px(8.),
            ..default()
        },
    );
    let side = |commands: &mut Commands, width: f32| {
        group(
            commands,
            row,
            Node {
                width: px(width),
                height: percent(100.),
                flex_shrink: 0.,
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Center,
                row_gap: px(4.),
                ..default()
            },
        )
    };
    let left = side(commands, 110.);
    picture(commands, skins, left, &draw.gem(gem.quality), 64.);
    label(commands, skins, left, wording::gem_name(gem.quality), None);
    if let Some(slot) = gem.held {
        let text = lfmt!("In vessel {}", slot + 1);
        label(commands, skins, left, text, Some(DIM));
    }
    let middle = group(
        commands,
        row,
        Node {
            flex_grow: 1.,
            flex_basis: px(0.),
            min_width: px(0.),
            height: percent(100.),
            flex_direction: FlexDirection::Column,
            ..default()
        },
    );
    let area = scrolling(commands, middle);
    for line in &gem.lines {
        let row = group(
            commands,
            area,
            Node {
                width: percent(100.),
                align_items: AlignItems::Center,
                column_gap: px(5.),
                flex_shrink: 0.,
                ..default()
            },
        );
        if let Some(icon) = art::modifier(line.modifier) {
            parts::icon(commands, skins, row, icon, 35.);
        }
        // The mod leads to its place in the workshop.
        let name = button(
            commands,
            skins,
            row,
            Kind::Workshop(line.modifier),
            &format!(
                "{} ({})",
                line.name,
                wording::GRADES[usize::from(line.grade)]
            ),
            230.,
            true,
        );
        commands.entity(name).try_insert(HoverText(
            tr!("Show this mod in the Fragment Workshop").into(),
        ));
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
        label(commands, skins, row, line.effects.join(", "), None);
    }
    let right = side(commands, 150.);
    if let Some([current, draw]) = &gem.offer {
        label(commands, skins, right, tr!("Your reshape is paid."), None);
        for (keep, name) in [(true, current), (false, draw)] {
            let word = if keep { tr!("Keep") } else { tr!("Take") };
            label(commands, skins, right, name.clone(), None);
            button(
                commands,
                skins,
                right,
                Kind::KeepReshape(keep),
                word,
                86.,
                gem.ready,
            );
        }
        return;
    }
    if let Some(slot) = gem.held {
        button(
            commands,
            skins,
            right,
            Kind::Remove(slot),
            tr!("Remove from Vessel"),
            130.,
            gem.ready,
        );
    } else {
        let entity = button(
            commands,
            skins,
            right,
            Kind::Place(gem.id, gem.target.unwrap_or_default()),
            tr!("Place in Vessel"),
            130.,
            gem.ready && gem.target.is_some(),
        );
        let hint = gem.target.map_or_else(
            || tr!("No open vessel takes this gem.").to_owned(),
            |slot| lfmt!("Puts the gem into vessel {}.", slot + 1),
        );
        commands.entity(entity).try_insert(HoverText(hint));
    }
    button(
        commands,
        skins,
        right,
        Kind::Lock(gem.id, !gem.locked),
        if gem.locked {
            tr!("Unlock")
        } else {
            tr!("Lock")
        },
        86.,
        gem.ready,
    );
    let entity = button(
        commands,
        skins,
        right,
        Kind::Destroy(gem.id),
        tr!("Destroy"),
        86.,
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

/// A cell of the grid: the gem, its lock and its mods.
fn fill(event: On<FillCell>, state: Res<State>, skins: Res<Skins>, mut commands: Commands) {
    let Some(panel) = &state.seen else {
        return;
    };
    let Some(gem) = shown(panel, &state.gems).nth(event.index) else {
        return;
    };
    let draw = Draw {
        skins: &skins,
        panel,
        state: &state,
    };
    let row = group(
        &mut commands,
        event.cell,
        Node {
            width: percent(100.),
            height: percent(100.),
            padding: px(4.).all(),
            column_gap: px(5.),
            overflow: Overflow::clip(),
            ..default()
        },
    );
    commands.entity(row).try_insert(Pickable::IGNORE);
    let icon = group(
        &mut commands,
        row,
        Node {
            width: px(46.),
            flex_shrink: 0.,
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::Center,
            row_gap: px(4.),
            ..default()
        },
    );
    commands.entity(icon).try_insert(Pickable::IGNORE);
    picture(&mut commands, &skins, icon, &draw.gem(gem.quality), 32.);
    let lock = button(
        &mut commands,
        &skins,
        icon,
        Kind::Lock(gem.id, !gem.locked),
        if gem.locked {
            tr!("Unlock")
        } else {
            tr!("Lock")
        },
        44.,
        true,
    );
    commands.entity(lock).try_insert(HoverText(if gem.locked {
        tr!("Locked. Click to unlock the gem.").into()
    } else {
        tr!("Click to lock the gem.").into()
    }));
    let text = group(
        &mut commands,
        row,
        Node {
            flex_grow: 1.,
            flex_basis: px(0.),
            min_width: px(0.),
            flex_direction: FlexDirection::Column,
            row_gap: px(2.),
            ..default()
        },
    );
    commands.entity(text).try_insert(Pickable::IGNORE);
    for modifier in wording::modifiers(gem) {
        let name = wording::modifier_name(panel, modifier);
        let line = label(&mut commands, &skins, text, name, None);
        commands.entity(line).try_insert(Pickable::IGNORE);
    }
    if gem.vessel {
        let line = label(&mut commands, &skins, text, tr!("In vessel"), Some(DIM));
        commands.entity(line).try_insert(Pickable::IGNORE);
    }
}

fn chosen(event: On<ValueChange<usize>>, mut state: ResMut<State>) {
    let gem = state
        .seen
        .as_ref()
        .and_then(|panel| shown(panel, &state.gems).nth(event.value).map(|gem| gem.id));
    if gem.is_some() {
        state.gems.gem = gem;
        state.touched = true;
    }
}
fn searched(event: On<ValueChange<String>>, mut state: ResMut<State>) {
    state.gems.search.clone_from(&event.value);
    state.touched = true;
}
fn quality(event: On<ValueChange<usize>>, mut state: ResMut<State>) {
    state.gems.quality = event
        .value
        .checked_sub(1)
        .and_then(|quality| u8::try_from(quality).ok());
    state.touched = true;
}
fn locked(event: On<ValueChange<bool>>, mut state: ResMut<State>) {
    state.gems.locked = event.value;
    state.touched = true;
}
