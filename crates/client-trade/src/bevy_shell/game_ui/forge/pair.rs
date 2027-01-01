//! The tabs Fusion and Transfer: the items to choose from above, what the attempt needs and its
//! button below, and the description box.
use super::{
    parts::{Cells, FillCell, ListSpec, Tile, check_box, list, tile},
    shell::{
        GOOD, MAIN, QUESTION, SHORT, THREE, amount, boxed, button, described, description,
        draw_arrow, group, hint, hover, label, place, plate, pointer, tier, valued,
    },
    wording::{CORE, DUST, GOLD, Slot, grouped},
    *,
};
use crate::bevy_shell::{gameplay_dialogs::popup::context_caption as words, ui::sheet};
use bevy::{ui::Checked, ui_widgets::ValueChange};
use std::{cmp::Reverse, collections::BTreeMap};

/// What a click on an item of a grid means.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// The item that is fused.
    Fuse,
    /// The second item of a convergence fusion.
    Partner,
    /// The item whose tier is moved.
    Donor,
    /// The item that gets the tier.
    Receiver,
}
/// Equal items of one tier.
#[derive(Clone, Debug, PartialEq)]
pub struct Stack {
    pub slot: Slot,
    pub handles: Vec<u64>,
}
/// The items of a list.
#[derive(Component, Debug)]
pub struct Grid {
    pub role: Role,
    pub stacks: Vec<Stack>,
}

/// OTClient sorts by tier, the highest first, and then by the item.
fn stacks<'a>(items: impl Iterator<Item = &'a wire::Item>) -> Vec<Stack> {
    let mut found = BTreeMap::<_, Stack>::new();
    let mut items: Vec<_> = items.filter(|item| !item.container).collect();
    items.sort_unstable_by_key(|item| item.handle);
    for item in items {
        found
            .entry((Reverse(item.tier), item.definition_ref))
            .or_insert_with(|| Stack {
                slot: Slot::of(item, item.tier),
                handles: Vec::new(),
            })
            .handles
            .push(item.handle.get());
    }
    found.into_values().collect()
}

/// What an exalted core adds to the chance of a fusion.
const CORE_CHANCE: u8 = 15;

/// The items the operation can use in this place. The server decides again.
fn offered(state: &State, panel: &Panel, role: Role) -> Vec<Stack> {
    let converging = convergence(panel.operation);
    let class = |item: &wire::Item| !converging || item.classification == 4;
    let items = state.items.iter();
    match role {
        Role::Fuse => {
            let mut all = stacks(items.filter(|item| class(item) && item.tier < item.maximum_tier));
            if converging {
                // Any other class 4 item of the tier and the same place can be the second one.
                let worn: Vec<(u8, u64)> = all
                    .iter()
                    .flat_map(|stack| stack.handles.iter().map(|item| (stack.slot.tier, *item)))
                    .collect();
                all.retain(|stack| {
                    stack.handles.first().is_some_and(|item| {
                        worn.iter().any(|(tier, other)| {
                            *tier == stack.slot.tier
                                && other != item
                                && panel.preview.same_place(*item, *other)
                        })
                    })
                });
            } else {
                all.retain(|stack| stack.handles.len() > 1);
            }
            all
        }
        Role::Partner => state
            .item(panel.first_item)
            .map(|first| {
                stacks(items.filter(|item| {
                    item.classification == 4
                        && item.tier == first.tier
                        && item.handle != first.handle
                        && (panel.preview).same_place(first.handle.get(), item.handle.get())
                }))
            })
            .unwrap_or_default(),
        Role::Donor => {
            let lowest = if converging { 1 } else { 2 };
            stacks(items.filter(|item| class(item) && item.tier >= lowest))
        }
        Role::Receiver => state
            .item(panel.second_item)
            .map(|donor| {
                stacks(items.filter(|item| {
                    item.tier == 0
                        && item.maximum_tier > 0
                        && item.classification == donor.classification
                        && item.handle != donor.handle
                        && (converging
                            || (panel.preview).same_place(donor.handle.get(), item.handle.get()))
                }))
            })
            .unwrap_or_default(),
    }
}
fn chosen(stacks: &[Stack], panel: &Panel, role: Role) -> Option<usize> {
    let handle = match role {
        Role::Fuse | Role::Receiver => panel.first_item,
        Role::Partner | Role::Donor => panel.second_item,
    };
    stacks
        .iter()
        .position(|stack| stack.handles.contains(&handle))
}

#[derive(PartialEq)]
struct Needs {
    /// The item that is consumed, and how many of it there are.
    consumed: Option<(Slot, usize)>,
    dust: u32,
    dust_short: bool,
    /// The cores of a transfer; unknown until the price is.
    cores: Option<u8>,
    cores_short: bool,
    /// The character has nothing whose tier can be moved.
    nothing: bool,
}
#[derive(PartialEq)]
struct Options {
    success: u8,
    /// The chance without and with a core.
    chances: [u8; 2],
    loss: u8,
    boost: bool,
    protect: bool,
    /// Whether the cores pay for each of the two.
    possible: [bool; 2],
}
#[derive(PartialEq)]
struct Attempted {
    from: Option<Slot>,
    to: Option<Slot>,
    enabled: bool,
    /// Both items are chosen, and the server has not said their price yet.
    chosen: bool,
    waiting: bool,
    gold: Option<u64>,
    short: bool,
}

pub(super) struct View {
    fusion: bool,
    source: (Entity, Role),
    other: Option<(Entity, Role)>,
    top: Option<Region<Option<Slot>>>,
    needs: Region<Needs>,
    options: Option<Region<Options>>,
    action: Region<Attempted>,
    about: Region<String>,
}

/// What the open page is for, while the pointer has not been over a part of it.
pub(super) fn purpose(draw: &Draw) -> &'static str {
    let converging = convergence(draw.panel.operation);
    match draw.state.tab {
        Tab::Fusion => about(Role::Fuse, converging),
        Tab::Transfer if without_donor(draw) => no_donor(),
        Tab::Transfer => about(Role::Donor, converging),
        Tab::Conversion | Tab::History => "",
    }
}
/// The server has listed the items and none of them can give its tier.
fn without_donor(draw: &Draw) -> bool {
    draw.panel.preview.page.is_some() && offered(draw.state, draw.panel, Role::Donor).is_empty()
}
fn no_donor() -> &'static str {
    words(
        "You do not carry an item whose tier can be transferred. Note that imbued items cannot be used for a transfer.",
        "Nie masz przy sobie przedmiotu, którego poziom można przenieść. Przedmiotów z nasączeniem nie można użyć do transferu.",
    )
}
/// What a place says before an item is chosen.
fn choose_first() -> &'static str {
    words(
        "Please select an item above to continue.",
        "Aby kontynuować, wybierz przedmiot powyżej.",
    )
}
/// What the large button does, or what it still needs.
fn submitted(fusion: bool, shown: &Attempted) -> &'static str {
    if shown.enabled {
        return if fusion {
            words(
                "Click here to start a fusion attempt. This will consume or alter the required ingredients.",
                "Kliknij, aby rozpocząć próbę fuzji. Potrzebne składniki zostaną zużyte lub zmienione.",
            )
        } else {
            words(
                "Click here to carry out the transfer. This will consume all required ingredients.",
                "Kliknij, aby wykonać transfer. Wszystkie potrzebne składniki zostaną zużyte.",
            )
        };
    }
    if shown.chosen && shown.waiting {
        tr!("Waiting for the server…")
    } else if shown.chosen {
        words(
            "You do not have all the ingredients you need.",
            "Nie masz wszystkich potrzebnych składników.",
        )
    } else if fusion {
        words(
            "Please select all required ingredients.",
            "Wybierz wszystkie potrzebne składniki.",
        )
    } else {
        words(
            "Please select both the item whose tier you wish to transfer and the item you want to transfer the tier to.",
            "Wybierz przedmiot, którego poziom chcesz przenieść, oraz przedmiot, który ma go otrzymać.",
        )
    }
}
/// What a click on the core of the chance does.
fn boosting([base, improved]: [u8; 2], on: bool) -> String {
    let text = if on {
        words(
            "Click here if you do not want to use the exalted core. This will reduce your chance from {improved}% to {base}%.",
            "Kliknij, jeśli nie chcesz użyć wywyższonego rdzenia. Zmniejszy to twoją szansę z {improved}% do {base}%.",
        )
    } else {
        words(
            "Improve your chances! Click here to raise your chance for a successful fusion from {base}% to {improved}% at the cost of one exalted core.",
            "Zwiększ swoje szanse! Kliknij, aby za jeden wywyższony rdzeń podnieść szansę na udaną fuzję z {base}% do {improved}%.",
        )
    };
    text.replace("{base}", &base.to_string())
        .replace("{improved}", &improved.to_string())
}
/// What a click on the core of the tier does.
fn protecting(on: bool) -> &'static str {
    if on {
        words(
            "Click here if you do not want to use the exalted core. Note that you will lose the chance to keep the tier on the second item in case the fusion fails.",
            "Kliknij, jeśli nie chcesz użyć wywyższonego rdzenia. Stracisz wtedy szansę na zachowanie poziomu drugiego przedmiotu, gdy fuzja się nie uda.",
        )
    } else {
        words(
            "Reduce your losses! Click here to pay one exalted core and with that get a 50% chance of keeping the tier of the second item in case the fusion fails.",
            "Zmniejsz straty! Kliknij, aby za jeden wywyższony rdzeń mieć 50% szansy na zachowanie poziomu drugiego przedmiotu, gdy fuzja się nie uda.",
        )
    }
}
/// What a failed fusion does to the second item.
fn failing(tier: u8) -> &'static str {
    if tier == 0 {
        words(
            " Be warned! The item will be consumed even if the fusion fails.",
            " Uwaga! Przedmiot zostanie zużyty, nawet jeśli fuzja się nie uda.",
        )
    } else {
        words(
            " Be warned! If the fusion fails, the item loses one tier.",
            " Uwaga! Jeśli fuzja się nie uda, przedmiot straci jeden poziom.",
        )
    }
}
fn about(role: Role, converging: bool) -> &'static str {
    match (role, converging) {
        (Role::Fuse, false) => {
            tr!(
                "Select an item to fuse. You need a second item of the same kind and tier, which will be consumed."
            )
        }
        (Role::Fuse, true) => {
            tr!(
                "Select a classification 4 item to fuse. The second item can be another classification 4 item of the same tier."
            )
        }
        (Role::Partner, _) => {
            tr!(
                "Select the second item. It is worn in the same place as the first one and will be consumed."
            )
        }
        (Role::Donor, true) => {
            tr!(
                "You can transfer the tier of a classification 4 item to another item of the same classification. To do this, you must have at least one tier 1 item that will be consumed during the transfer and additional resources. The other item will receive the tier of the consumed item."
            )
        }
        (Role::Donor, false) => {
            tr!(
                "You can transfer the tier of an item to another item of the same classification. To do so, you need at least a tier 2 item that will be consumed during the transfer and additional resources. The other item will receive the consumed item's tier reduced by one."
            )
        }
        (Role::Receiver, _) => tr!("Select the item to which you want to transfer the tier."),
    }
}

/// The item an attempt gives, or a question mark without a frame.
fn faced(commands: &mut Commands, skins: &Skins, parent: Entity, slot: Option<&Slot>, size: f32) {
    if slot.is_some() {
        place(commands, skins, parent, slot, size, None);
    } else {
        unknown(commands, skins, parent, size);
    }
}
fn unknown(commands: &mut Commands, skins: &Skins, parent: Entity, size: f32) -> Entity {
    let holder = group(
        commands,
        parent,
        sheet::styled(
            "forge.unknown",
            Node {
                width: px(size + 2.),
                height: px(size + 2.),
                ..default()
            },
        ),
    );
    let picture = Picture::Local(QUESTION, Box::new(Picture::Unknown));
    parts::picture(commands, skins, holder, &picture, size);
    holder
}
/// The pictures of a button that cannot be pressed are faint.
pub(super) fn faint(commands: &mut Commands, button: Entity) {
    commands.spawn((
        sheet::named("forge.faint"),
        sheet::background("forge.faint"),
        bevy::picking::Pickable::IGNORE,
        ZIndex(4),
        ChildOf(button),
    ));
}

fn grid(commands: &mut Commands, draw: &Draw, parent: Entity, role: Role) -> (Entity, Role) {
    let holder = group(commands, parent, sheet::named("forge.grid"));
    let stacks = offered(draw.state, draw.panel, role);
    let spec = ListSpec {
        cells: Cells::Tiles(Vec2::splat(37.)),
        count: stacks.len(),
        selected: chosen(&stacks, draw.panel, role),
        remember: None,
    };
    let entity = list(commands, holder, spec);
    commands
        .entity(entity)
        .try_insert(Grid { role, stacks })
        .observe(fill)
        .observe(choose);
    let text = about(role, convergence(draw.panel.operation));
    hint(commands, entity, text);
    (entity, role)
}

fn column(commands: &mut Commands, parent: Entity, width: f32) -> Entity {
    group(
        commands,
        parent,
        sheet::styled(
            "forge.pair.column",
            Node {
                width: px(width),
                ..default()
            },
        ),
    )
}

pub(super) fn build(commands: &mut Commands, draw: &Draw, page: Entity, converging: bool) -> View {
    let skins = draw.skins;
    let fusion = draw.state.tab == Tab::Fusion;
    let title = if fusion {
        tr!("Select Item For Fusion")
    } else {
        tr!("Select Items for the Transfer")
    };
    let upper = boxed(commands, skins, page, title, Vec2::new(MAIN.x, 111.));
    commands.entity(upper).try_insert(Name::new("forge.upper"));
    let role = if fusion { Role::Fuse } else { Role::Donor };
    let source = grid(commands, draw, upper, role);
    let centre = column(commands, upper, 124.);
    let arrows = group(commands, centre, sheet::named("forge.arrows"));
    for _ in 0..3 {
        pointer(commands, arrows);
    }
    let check = check_box(commands, skins, centre, tr!("Convergence"), converging);
    commands
        .entity(check)
        .observe(converge)
        .entry::<Node>()
        .and_modify(|mut node| {
            node.align_self = AlignSelf::Start;
            node.margin.left = px(10.);
        });
    hint(
        commands,
        check,
        if fusion {
            tr!(
                "A convergence fusion always succeeds and fuses two different classification 4 items of the same tier."
            )
        } else {
            tr!("A convergence transfer does not reduce the tier of the consumed item.")
        },
    );
    let mut other = None;
    let mut top = None;
    if fusion {
        top = Some(Region::new(column(commands, upper, 165.)));
    } else {
        other = Some(grid(commands, draw, upper, Role::Receiver));
    }
    let title = match (fusion, converging) {
        (true, false) => tr!("Further Items Needed For Fusion"),
        (true, true) => tr!("Further Items Needed For Convergence Fusion"),
        (false, false) => tr!("Transfer Requirements"),
        (false, true) => tr!("Convergence Transfer Requirements"),
    };
    let lower = boxed(commands, skins, page, title, Vec2::new(MAIN.x, 117.));
    commands
        .entity(lower)
        .try_insert(Name::new("forge.lower"))
        .entry::<Node>()
        .and_modify(|mut node| node.column_gap = px(5.));
    if fusion && converging {
        other = Some(grid(commands, draw, lower, Role::Partner));
    }
    let needs = group(commands, lower, sheet::named("forge.needs"));
    let options = (fusion && !converging).then(|| {
        let options = column(commands, lower, 136.);
        commands
            .entity(options)
            .entry::<Node>()
            .and_modify(|mut node| node.justify_content = JustifyContent::SpaceBetween);
        Region::new(options)
    });
    // The arrow stands in the middle of the free room before the button.
    let way = group(commands, lower, sheet::named("forge.way"));
    pointer(commands, way);
    let action = column(commands, lower, 128.);
    let about = description(commands, skins, page, 75.);
    View {
        fusion,
        source,
        other,
        top,
        needs: Region::new(needs),
        options,
        action: Region::new(action),
        about: Region::new(about),
    }
}

impl View {
    pub fn show(
        &mut self,
        commands: &mut Commands,
        draw: &Draw,
        lists: &mut Query<(&mut List, &mut Grid)>,
    ) {
        let (skins, panel, state) = (draw.skins, draw.panel, draw.state);
        for (entity, role) in std::iter::once(self.source).chain(self.other) {
            // A list of this frame already shows the current items.
            if let Ok((mut list, mut grid)) = lists.get_mut(entity) {
                let stacks = offered(state, panel, role);
                let selected = chosen(&stacks, panel, role);
                if grid.stacks != stacks {
                    list.show(stacks.len(), selected);
                    grid.stacks = stacks;
                } else if list.selected() != selected {
                    list.select(selected);
                }
            }
        }
        let quote = state.price(panel);
        let kept = state.item(panel.first_item);
        let lost = state.item(panel.second_item);
        let converging = convergence(panel.operation);
        let target = quote.map_or_else(
            || match (self.fusion, converging) {
                (true, _) => kept.map(|item| item.tier.saturating_add(1)),
                (false, true) => lost.map(|item| item.tier),
                (false, false) => lost.map(|item| item.tier.saturating_sub(1)),
            },
            |quote| Some(quote.target_tier),
        );
        let forged = kept
            .zip(target)
            .map(|(item, target)| Slot::of(item, target));
        if let Some(region) = &mut self.top {
            let holder = region.entity;
            region.show(commands, forged.clone(), |commands, slot| {
                let kind = slot.is_some().then_some(Kind::Effects);
                let entity = if slot.is_some() {
                    place(commands, skins, holder, slot.as_ref(), 64., kind)
                } else {
                    unknown(commands, skins, holder, 64.)
                };
                hint(
                    commands,
                    entity,
                    match slot {
                        Some(slot) => lfmt!(
                            "{} after the fusion. Click it to see what each tier gives.",
                            slot.name
                        ),
                        None => tr!("Select an item to fuse.").into(),
                    },
                );
            });
        }
        self.show_needs(commands, draw, lost, quote.map(|quote| quote.cost));
        self.show_options(commands, draw, quote);
        let gold = quote.map(|quote| quote.cost.gold);
        let given = if self.fusion { kept } else { lost };
        let next = Attempted {
            from: given.map(|item| Slot::of(item, item.tier)),
            to: forged,
            chosen: kept.is_some() && lost.is_some(),
            waiting: panel.pending || panel.preview.pending.is_some(),
            enabled: state.tab.forges(panel.operation)
                && !panel.forged()
                && forge_action_enabled(panel),
            short: gold
                .zip(state.balance.gold)
                .is_some_and(|(cost, owned)| cost > owned),
            gold,
        };
        let holder = self.action.entity;
        let fusion = self.fusion;
        self.action.show(commands, next, |commands, shown| {
            let size = Vec2::new(128., 66.);
            let entity = plate(commands, skins, holder, Kind::Submit, size, shown.enabled);
            commands
                .entity(entity)
                .entry::<Node>()
                .and_modify(|mut node| node.column_gap = px(8.));
            faced(commands, skins, entity, shown.from.as_ref(), 34.);
            draw_arrow(commands, entity, true, THREE);
            faced(commands, skins, entity, shown.to.as_ref(), 34.);
            if !shown.enabled {
                faint(commands, entity);
            }
            hint(commands, entity, submitted(fusion, shown));
            let text = shown.gold.map_or("???".into(), grouped);
            amount(
                commands,
                skins,
                holder,
                Some(GOLD),
                text,
                128.,
                shown.short,
                None,
            );
        });
        let about = self.about.entity;
        self.about
            .show(commands, described(draw), |commands, text| {
                label(commands, skins, about, text.clone(), None);
            });
    }

    fn show_needs(
        &mut self,
        commands: &mut Commands,
        draw: &Draw,
        lost: Option<&wire::Item>,
        cost: Option<wire::Cost>,
    ) {
        let (skins, state) = (draw.skins, draw.state);
        let converging = convergence(draw.panel.operation);
        let fusion = self.fusion;
        // OTClient's defaults; the answered price replaces them.
        let dust = cost.map_or(
            match (fusion, converging) {
                (true, true) => 130,
                (false, true) => 160,
                _ => 100,
            },
            |cost| cost.dust,
        );
        let cores = cost.map(|cost| cost.cores).filter(|_| !fusion);
        let next = Needs {
            consumed: lost.map(|item| {
                let kept = draw.panel.first_item;
                let count = state.items.iter().filter(|other| {
                    other.definition_ref == item.definition_ref
                        && other.tier == item.tier
                        && other.handle.get() != kept
                });
                (Slot::of(item, item.tier), count.count())
            }),
            dust,
            dust_short: state
                .balance
                .dust
                .is_some_and(|owned| owned < u64::from(dust)),
            cores,
            cores_short: state
                .balance
                .cores
                .zip(cores)
                .is_some_and(|(owned, needed)| owned < u64::from(needed)),
            nothing: !fusion && without_donor(draw),
        };
        let holder = self.needs.entity;
        self.needs.show(commands, next, |commands, shown| {
            let need = |commands: &mut Commands,
                        slot: Option<&Slot>,
                        unit: Option<u16>,
                        text: String,
                        short: bool,
                        about: String| {
                let field = column(commands, holder, 66.);
                place(commands, skins, field, slot, 64., None);
                amount(commands, skins, field, unit, text, 66., short, None);
                hint(commands, field, about);
            };
            if !(fusion && converging) {
                let (count, about) = match &shown.consumed {
                    Some((slot, count)) => (
                        *count,
                        lfmt!(
                            "{} with tier {} will be consumed during the {}.",
                            slot.name,
                            slot.tier,
                            if fusion {
                                tr!("fusion")
                            } else {
                                tr!("transfer")
                            }
                        ) + if fusion { failing(slot.tier) } else { "" },
                    ),
                    None if shown.nothing => (0, no_donor().into()),
                    None => (0, choose_first().into()),
                };
                need(
                    commands,
                    shown.consumed.as_ref().map(|(slot, _)| slot),
                    None,
                    format!("{count}/1"),
                    count == 0,
                    about,
                );
            }
            let what = if fusion {
                tr!("fusion")
            } else {
                tr!("transfer")
            };
            need(
                commands,
                Some(&Slot::resource(DUST)),
                Some(DUST),
                shown.dust.to_string(),
                shown.dust_short,
                dust_need(what, shown.dust, shown.dust_short, fusion && !converging),
            );
            if !fusion {
                let cores = shown.cores.map_or("???".into(), |cores| cores.to_string());
                need(
                    commands,
                    Some(&Slot::resource(CORE)),
                    Some(CORE),
                    cores.clone(),
                    shown.cores_short,
                    if shown.cores.is_none() {
                        choose_first().into()
                    } else {
                        lfmt!(
                            "A transfer requires {cores} exalted cores.{}",
                            lacking(shown.cores_short),
                            cores = cores
                        )
                    },
                );
            }
        });
    }

    fn show_options(&mut self, commands: &mut Commands, draw: &Draw, quote: Option<&wire::Quote>) {
        let (skins, panel) = (draw.skins, draw.panel);
        let Some(region) = &mut self.options else {
            return;
        };
        let answered = quote.filter(|quote| {
            panel
                .selection()
                .is_some_and(|selection| selection == quote.selection)
        });
        let cores = draw.state.balance.cores.unwrap_or(0);
        let left = |taken: bool| cores > u64::from(taken);
        // An event can raise the chance; the core adds the same on top of it.
        let chances = quote.map_or([50, 50 + CORE_CHANCE], |quote| {
            let percent = quote.success_percent;
            match quote.selection {
                wire::Selection::Pair { boost: true, .. } => {
                    [percent.saturating_sub(CORE_CHANCE), percent]
                }
                _ => [percent, percent.saturating_add(CORE_CHANCE).min(100)],
            }
        });
        let next = Options {
            success: chances[usize::from(panel.boost)],
            chances,
            loss: answered
                .map(|quote| 100_u8.saturating_sub(quote.protection_percent))
                .unwrap_or(if panel.protect { 50 } else { 100 }),
            boost: panel.boost,
            protect: panel.protect,
            possible: [
                panel.boost || left(panel.protect),
                panel.protect || left(panel.boost),
            ],
        };
        let holder = region.entity;
        region.show(commands, next, |commands, shown| {
            let improve = words("Improve to {}%", "Zwiększ do {}%");
            for (kind, name, value, caption, on, possible, about) in [
                (
                    Kind::Boost,
                    tr!("Success Rate:"),
                    shown.success,
                    improve.replace("{}", &shown.chances[1].to_string()),
                    shown.boost,
                    shown.possible[0],
                    boosting(shown.chances, shown.boost),
                ),
                (
                    Kind::Protect,
                    tr!("Tier Loss:"),
                    shown.loss,
                    tr!("Reduce to 50%").to_owned(),
                    shown.protect,
                    shown.possible[1],
                    protecting(shown.protect).to_owned(),
                ),
            ] {
                let option = group(commands, holder, sheet::named("forge.option"));
                hint(commands, option, about);
                let line = |commands: &mut Commands| {
                    group(commands, option, sheet::named("forge.option.line"))
                };
                let text = line(commands);
                label(commands, skins, text, name, None);
                let color = if on { GOOD } else { SHORT };
                label(commands, skins, text, format!("{value}%"), Some(color));
                let row = line(commands);
                let entity = button(commands, skins, row, kind, &caption, 108., possible);
                if on {
                    commands.entity(entity).try_insert(Checked);
                }
                amount(
                    commands,
                    skins,
                    row,
                    Some(CORE),
                    "1".into(),
                    26.,
                    !possible,
                    None,
                );
            }
        });
    }
}

fn fill(event: On<FillCell>, grids: Query<&Grid>, skins: Res<Skins>, mut commands: Commands) {
    let Some(stack) = grids
        .get(event.list)
        .ok()
        .and_then(|grid| grid.stacks.get(event.index))
    else {
        return;
    };
    let entity = tile(
        &mut commands,
        &skins,
        event.cell,
        Tile {
            picture: stack.slot.picture.clone(),
            size: 32.,
            count: u64::try_from(stack.handles.len()).unwrap_or(u64::MAX),
            hover: hover(&stack.slot),
            ..default()
        },
    );
    valued(&mut commands, entity, stack.slot.worth);
    tier(&mut commands, &skins, entity, stack.slot.tier);
}

fn choose(
    event: On<ValueChange<usize>>,
    grids: Query<&Grid>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
) {
    if !guard.allows(event.source) {
        return;
    }
    let Some((role, handles)) = grids
        .get(event.source)
        .ok()
        .and_then(|grid| Some((grid.role, &grid.stacks.get(event.value)?.handles)))
    else {
        return;
    };
    let Some(panel) = owner.play.as_ref().map(|play| play.link.item_forge_panel()) else {
        return;
    };
    let Some(item) = handles.first().copied() else {
        return;
    };
    let (first, second) = match role {
        Role::Fuse if convergence(panel.operation) => (item, 0),
        Role::Fuse => (item, handles.get(1).copied().unwrap_or_default()),
        Role::Partner => (panel.first_item, item),
        Role::Donor => (0, item),
        Role::Receiver => (item, panel.second_item),
    };
    perform(&owner, &mut state, Kind::Choose(first, second));
}

/// Convergence starts with an empty choice. The box is drawn anew when it cannot change now.
fn converge(
    event: On<ValueChange<bool>>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
) {
    if guard.allows(event.source)
        && !perform(&owner, &mut state, Kind::Convergence)
        && let Some(window) = &mut state.window
    {
        window.rebuild();
    }
}

fn lacking(short: bool) -> &'static str {
    if short {
        tr!(" Unfortunately you do not have the needed amount.")
    } else {
        ""
    }
}

/// `game_forge_helpers.lua`, `fusion-cost-dust`: a failed fusion takes the dust too.
fn dust_need(what: &str, dust: u32, short: bool, can_fail: bool) -> String {
    let note = if can_fail && !short {
        tr!(" Be warned! The dust will be consumed even if the fusion fails.")
    } else {
        lacking(short)
    };
    lfmt!("A {what} requires {} dust.{}", dust, note, what = what)
}

#[cfg(test)]
#[test]
fn the_dust_of_a_fusion_is_said_to_be_lost_on_a_failure() {
    let warning = "Be warned! The dust will be consumed even if the fusion fails.";
    let fusion = dust_need("fusion", 100, false, true);
    assert_eq!(fusion, format!("A fusion requires 100 dust. {warning}"));
    // What the player lacks comes first, and a transfer cannot fail.
    assert!(dust_need("fusion", 100, true, true).ends_with("the needed amount."));
    assert!(!dust_need("transfer", 100, false, false).contains(warning));
}
