//! The tab Conversion: dust to slivers, slivers to a core and the dust limit, each paid at the
//! click.
use super::{
    shell::{MAIN, amount, boxed, described, description, group, hint, label, place, plate},
    wording::{CORE, DUST, SLIVER, Slot},
    *,
};
use crate::bevy_shell::ui::sheet;

/// Dust for `SLIVERS` slivers, and slivers for one core.
const DUST_COST: u64 = 60;
const SLIVERS: u64 = 3;
const SLIVER_COST: u64 = 50;
/// The dust limit starts at the first value, grows by the step and ends at the last one.
const LIMIT_FIRST: u64 = 100;
const LIMIT_STEP: u64 = 20;
const LIMIT_LAST: u64 = 4_600;

/// The dust of the next raise and the limit it gives, while there is one.
fn raise(limit: u64) -> Option<(u64, u64)> {
    let grown = limit.checked_sub(LIMIT_FIRST)?;
    (limit < LIMIT_LAST && grown.is_multiple_of(LIMIT_STEP))
        .then_some((25 + grown / LIMIT_STEP, limit + LIMIT_STEP))
}

#[derive(Clone, PartialEq)]
struct Offer {
    operation: Operation,
    /// What is paid, once the server told it, and whether the character has too little of it.
    cost: Option<u64>,
    short: bool,
    /// Nothing is left to buy.
    ended: bool,
    result: String,
    about: String,
    /// What the button does, or why it does not.
    act: String,
}
impl Offer {
    fn possible(&self) -> bool {
        !self.short && !self.ended && self.cost.is_some()
    }
}

fn offer(balance: &Balance, operation: Operation) -> Offer {
    let short = |owned: Option<u64>, cost| owned.is_some_and(|owned| owned < cost);
    match operation {
        Operation::SliversToCores => {
            let short = short(balance.slivers, SLIVER_COST);
            Offer {
                operation,
                cost: Some(SLIVER_COST),
                short,
                ended: false,
                result: tr!("Generate 1").into(),
                about: tr!("Convert slivers into exalted cores. Exalted cores are useful for fusions and transfers.").into(),
                act: if short {
                    tr!("You do not have enough slivers to generate an exalted core.").into()
                } else {
                    lfmt!("Click here to convert {SLIVER_COST} slivers into 1 exalted core.", SLIVER_COST = SLIVER_COST)
                },
            }
        }
        Operation::DustLimit => {
            let next = balance.limit.and_then(raise);
            let short = next.is_some_and(|(cost, _)| short(balance.dust, cost));
            Offer {
                operation,
                cost: next.map(|(cost, _)| cost),
                short,
                ended: next.is_none() && balance.limit.is_some(),
                result: match (next, balance.limit) {
                    (Some((_, to)), Some(from)) => lfmt!("Raise limit from\n{from} to {to}", from = from, to = to),
                    (None, Some(_)) => tr!("Maximum Reached").into(),
                    _ => tr!("Raise limit").into(),
                },
                about: balance.limit.map_or_else(
                    || tr!("Use dust to increase permanently the amount of dust you can gather.").into(),
                    |limit| lfmt!("Use dust to increase permanently the amount of dust you can gather (currently {limit}).", limit = limit),
                ),
                act: match (next, balance.limit) {
                    (Some(_), _) if short => tr!("You do not have enough dust to raise the limit.").into(),
                    (Some((cost, to)), Some(from)) => lfmt!("Click here to spend {cost} dust to increase your limit from {from} to {to}.", cost = cost, from = from, to = to),
                    (None, None) => tr!("Waiting for the server").into(),
                    _ => tr!("Your dust limit cannot be raised further.").into(),
                },
            }
        }
        _ => {
            let short = short(balance.dust, DUST_COST);
            Offer {
                operation,
                cost: Some(DUST_COST),
                short,
                ended: false,
                result: lfmt!("Generate {SLIVERS}", SLIVERS = SLIVERS),
                about: tr!("Convert your dust into slivers. Slivers are used to create exalted cores which are useful for fusions and transfers.").into(),
                act: if short {
                    tr!("You do not have enough dust to generate slivers.").into()
                } else {
                    lfmt!("Click here to convert {DUST_COST} dust into {SLIVERS} slivers.", DUST_COST = DUST_COST, SLIVERS = SLIVERS)
                },
            }
        }
    }
}
/// Whether the character has what the conversion costs, as far as the client knows.
pub(super) fn possible(state: &State, operation: Operation) -> bool {
    offer(&state.balance, operation).possible()
}

#[derive(PartialEq)]
struct Shown {
    offer: Offer,
    /// No other request is on its way.
    ready: bool,
}
pub(super) struct View {
    columns: Entity,
    offers: Option<[Region<Shown>; 3]>,
    page: Entity,
    about: Option<Region<String>>,
}

pub(super) fn build(commands: &mut Commands, page: Entity) -> View {
    let columns = group(
        commands,
        page,
        sheet::styled(
            "forge.conversion",
            Node {
                width: percent(100.),
                flex_shrink: 0.,
                justify_content: JustifyContent::SpaceBetween,
                ..default()
            },
        ),
    );
    View {
        columns,
        offers: None,
        page,
        about: None,
    }
}

impl View {
    pub fn show(&mut self, commands: &mut Commands, draw: &Draw) {
        let skins = draw.skins;
        let columns = self.columns;
        let page = self.page;
        let offers = self.offers.get_or_insert_with(|| {
            [
                tr!("Convert Dust"),
                tr!("Convert Slivers"),
                tr!("Increase Dust Limit"),
            ]
            .map(|title| {
                let inner = boxed(
                    commands,
                    skins,
                    columns,
                    title,
                    Vec2::new((MAIN.x - 10.) / 3., 255.),
                );
                Region::new(group(
                    commands,
                    inner,
                    sheet::styled(
                        "forge.conversion.offers",
                        Node {
                            width: percent(100.),
                            height: percent(100.),
                            flex_direction: FlexDirection::Column,
                            align_items: AlignItems::Center,
                            ..default()
                        },
                    ),
                ))
            })
        });
        for (region, (operation, paid, given)) in offers.iter_mut().zip([
            (Operation::DustToSlivers, DUST, SLIVER),
            (Operation::SliversToCores, SLIVER, CORE),
            (Operation::DustLimit, DUST, DUST),
        ]) {
            let holder = region.entity;
            let next = Shown {
                offer: offer(&draw.state.balance, operation),
                ready: draw.panel.editing(),
            };
            region.show(commands, next, |commands, Shown { offer, ready }| {
                let paying = group(
                    commands,
                    holder,
                    sheet::styled(
                        "forge.conversion.payment",
                        Node {
                            flex_direction: FlexDirection::Column,
                            ..default()
                        },
                    ),
                );
                let slot = place(
                    commands,
                    skins,
                    paying,
                    Some(&Slot::resource(paid)),
                    64.,
                    None,
                );
                hint(commands, slot, offer.about.clone());
                amount(
                    commands,
                    skins,
                    paying,
                    Some(paid),
                    offer.cost.map_or("-".into(), |cost| cost.to_string()),
                    66.,
                    offer.short,
                    None,
                );
                super::shell::down(commands, holder);
                // The last button shows the dust before and after.
                let pictures = if offer.operation == Operation::DustLimit {
                    2
                } else {
                    1
                };
                let width = if pictures == 2 { 128. } else { 83. };
                let button = plate(
                    commands,
                    skins,
                    holder,
                    Kind::Convert(offer.operation),
                    Vec2::new(width, 66.),
                    *ready && offer.possible(),
                );
                hint(commands, button, offer.act.clone());
                for _ in 0..pictures {
                    let picture = Slot::resource(given).picture;
                    parts::picture(commands, skins, button, &picture, 48.);
                }
                if !(*ready && offer.possible()) {
                    super::pair::faint(commands, button);
                }
                let text = group(
                    commands,
                    holder,
                    sheet::styled(
                        "forge.conversion.text",
                        Node {
                            flex_direction: FlexDirection::Column,
                            align_items: AlignItems::Center,
                            ..default()
                        },
                    ),
                );
                for line in offer.result.lines() {
                    result(commands, skins, text, line, given);
                }
            });
        }
        let about = self
            .about
            .get_or_insert_with(|| Region::new(description(commands, skins, page, 53.)));
        let area = about.entity;
        about.show(commands, described(draw), |commands, text| {
            label(commands, skins, area, text.clone(), None);
        });
    }
}

/// A line of what a conversion gives, with the picture of the resource after each number.
fn result(commands: &mut Commands, skins: &Skins, parent: Entity, line: &str, given: u16) {
    let row = group(
        commands,
        parent,
        sheet::styled(
            "forge.conversion.result",
            Node {
                align_items: AlignItems::Center,
                ..default()
            },
        ),
    );
    let mut words = String::new();
    for word in line.split_whitespace() {
        if !words.is_empty() {
            words.push(' ');
        }
        words.push_str(word);
        if word.chars().all(|sign| sign.is_ascii_digit()) {
            label(commands, skins, row, std::mem::take(&mut words), None);
            let picture = Slot::resource(given).picture;
            parts::picture(commands, skins, row, &picture, 12.);
        }
    }
    if !words.is_empty() {
        label(commands, skins, row, words, None);
    }
}

#[cfg(test)]
#[test]
fn the_dust_limit_costs_more_with_each_raise_and_ends_at_its_maximum() {
    assert_eq!(raise(100), Some((25, 120)));
    assert_eq!(raise(120), Some((26, 140)));
    assert_eq!(raise(4_580), Some((249, 4_600)));
    assert_eq!(raise(4_600), None);
    assert_eq!(raise(110), None);
    assert_eq!(raise(0), None);
}
