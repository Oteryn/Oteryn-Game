//! The lines of the list and what stands beside the chosen house, from the catalogue of the town
//! and the server's list of the player's own and offered houses.
use super::{captions::*, *};
use oteryn_client_runtime::house::{Row, house_sale::HouseSaleRow};

const DAY: i64 = 86_400_000;

/// `Cyclopedia.CityList`, after "Own Houses", with the keys of the towns.
pub const TOWNS: [(&str, &str); 19] = [
    ("Ab'Dendriel", "ab_dendriel"),
    ("Ankrahmun", "ankrahmun"),
    ("Candia", "candia"),
    ("Carlin", "carlin"),
    ("Darashia", "darashia"),
    ("Edron", "edron"),
    ("Farmine", "farmine"),
    ("Gray Beach", "gray_beach"),
    ("Issavi", "issavi"),
    ("Kazordoon", "kazordoon"),
    ("Liberty Bay", "liberty_bay"),
    ("Moonfall", "moonfall"),
    ("Port Hope", "port_hope"),
    ("Rathleton", "rathleton"),
    ("Silvertides", "silvertides"),
    ("Svargrond", "svargrond"),
    ("Thais", "thais"),
    ("Venore", "venore"),
    ("Yalahar", "yalahar"),
];
pub const STATES: [&str; 3] = ["All States", "Auctioned", "Rented"];
pub const SORTS: [&str; 5] = [
    "Sort by name",
    "Sort by size",
    "Sort by rent",
    "Sort by bid",
    "Sort by auction end",
];
pub const GUILDHALL: u64 = 3;
const SHOP: u64 = 2;

/// What the player chose above the list.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Filter {
    /// 0 is the player's own houses.
    pub town: usize,
    pub state: usize,
    pub sort: usize,
    pub guildhalls: bool,
}
impl Filter {
    pub fn town_key(self) -> Option<String> {
        let (_, key) = TOWNS.get(self.town.checked_sub(1)?)?;
        Some(format!("oteryn:content.area.city.{key}"))
    }
}

/// The place of a town in the box above the list; 0 is no town.
pub fn town_number(key: &str) -> usize {
    let name = key.strip_prefix("oteryn:content.area.city.");
    (TOWNS.iter().position(|(_, town)| name == Some(*town))).map_or(0, |index| index + 1)
}

/// A house as far as the server described it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct House {
    pub id: String,
    pub name: String,
    pub size: Option<u32>,
    pub beds: Option<u16>,
    pub rent: u64,
    pub kind: Option<u64>,
    pub auction: bool,
    /// The highest bid and the end of the auction, once somebody bid.
    pub bid: Option<(u64, i64)>,
    pub limit: Option<u64>,
    pub mine: bool,
    /// The catalogue has this rented house, so its access lists can be read. The catalogue does
    /// not name the subowners, who may edit the guest list: the server refuses anybody else.
    pub listed: bool,
    pub sale: Option<HouseSaleRow>,
}
impl House {
    fn of_town(row: &Row, sale: Option<&HouseSaleRow>) -> Self {
        let described = row.entrance.is_some();
        Self {
            id: row.house.clone(),
            name: if row.name.is_empty() {
                readable(&row.house)
            } else {
                row.name.clone()
            },
            size: described.then_some(row.size),
            beds: described.then_some(row.beds),
            rent: row.rent,
            kind: Some(row.kind),
            auction: matches!(row.state, 1 | 2),
            bid: row
                .ends
                .filter(|_| row.state == 2)
                .and_then(|ends| i64::try_from(ends).ok())
                .map(|ends| (row.price, ends)),
            limit: row.maximum,
            mine: row.owned,
            listed: row.owned || matches!(row.state, 3 | 4),
            sale: sale.cloned(),
        }
    }
    fn of_player(sale: &HouseSaleRow, row: Option<&Row>) -> Self {
        let known = row.map(|row| Self::of_town(row, None));
        Self {
            id: sale.house.clone(),
            name: sale.name.clone(),
            size: known.as_ref().and_then(|house| house.size),
            beds: known.as_ref().and_then(|house| house.beds),
            rent: sale.rent,
            kind: known.as_ref().and_then(|house| house.kind),
            auction: false,
            bid: None,
            limit: None,
            mine: !offered(sale),
            listed: known.is_some_and(|house| house.listed),
            sale: Some(sale.clone()),
        }
    }
    fn shown(&self, filter: Filter) -> bool {
        self.kind
            .is_none_or(|kind| (kind == GUILDHALL) == filter.guildhalls)
            && match filter.state {
                1 => self.auction,
                2 => !self.auction,
                _ => true,
            }
    }
    fn allows(&self, action: u8) -> bool {
        self.sale
            .as_ref()
            .is_some_and(|sale| sale.allowed & (1 << action) != 0)
    }
    pub fn guildhall(&self) -> bool {
        self.kind == Some(GUILDHALL)
    }
    pub fn shop(&self) -> bool {
        self.kind == Some(SHOP)
    }
    pub fn transferred(&self) -> bool {
        self.sale
            .as_ref()
            .is_some_and(|sale| sale.transfer_state != 0)
    }
    /// The line "Status:" of the list.
    pub fn status(&self, now: i64) -> String {
        if let Some((bid, ends)) = self.bid {
            return format!(
                "{} ({} {} {} {})",
                caption("auctioned"),
                caption("Bid:"),
                comma(bid),
                caption("Ends in:"),
                remaining(ends - now)
            );
        }
        if self.auction {
            return format!("{} ({})", caption("auctioned"), caption("no bid yet"));
        }
        match self.tenant() {
            Some(name) => format!("{} {name}", caption("rented by")),
            None => caption("rented").into(),
        }
    }
    fn tenant(&self) -> Option<&str> {
        match &self.sale {
            Some(sale) if !sale.owner.is_empty() => Some(&sale.owner),
            _ => self.mine.then(|| caption("you")),
        }
    }
}

/// A house somebody offers to the player: only the recipient may accept or reject.
fn offered(sale: &HouseSaleRow) -> bool {
    sale.allowed & (1 << 5 | 1 << 6) != 0
}

/// A name for a house the server sent without one; keys are not shown.
fn readable(house: &str) -> String {
    let name = house.rsplit('.').next().unwrap_or_default();
    let mut text = String::with_capacity(name.len());
    for word in name.split('_').filter(|word| !word.is_empty()) {
        if !text.is_empty() {
            text.push(' ');
        }
        let mut letters = word.chars();
        text.extend(letters.next().map(|first| first.to_ascii_uppercase()));
        text.push_str(letters.as_str());
    }
    text
}

/// A line of the list. Pages of the player's own houses are turned by their own lines.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Line {
    House(Box<House>),
    Page(i8),
}

pub fn lines(panel: &Panel, filter: Filter) -> Vec<Line> {
    let rows = &panel.model.page.rows;
    let ownership = &panel.ownership;
    let sales: &[HouseSaleRow] = ownership.model.data().map_or(&[], |data| &data.rows);
    let mut houses: Vec<House> = match filter.town_key() {
        None => sales
            .iter()
            .map(|sale| House::of_player(sale, rows.iter().find(|row| row.house == sale.house)))
            .collect(),
        Some(town) if town == panel.model.town => rows
            .iter()
            .map(|row| House::of_town(row, sales.iter().find(|sale| sale.house == row.house)))
            .collect(),
        Some(_) => Vec::new(),
    };
    houses.retain(|house| house.shown(filter));
    houses.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.id.cmp(&b.id)));
    match filter.sort {
        1 => houses.sort_by_key(|house| house.size),
        2 => houses.sort_by_key(|house| house.rent),
        3 => houses.sort_by_key(|house| (house.bid.is_none(), house.bid.map(|bid| bid.0))),
        4 => houses.sort_by_key(|house| (house.bid.is_none(), house.bid.map(|bid| bid.1))),
        _ => {}
    }
    let mut lines: Vec<Line> = houses
        .into_iter()
        .map(|house| Line::House(Box::new(house)))
        .collect();
    if filter.town == 0 && ownership.model.data().is_some() {
        if ownership.page_cursor(-1).is_some() {
            lines.insert(0, Line::Page(-1));
        }
        if ownership.page_cursor(1).is_some() {
            lines.push(Line::Page(1));
        }
    }
    lines
}

/// A button of the tab.
#[derive(Clone, Copy, Component, Debug, PartialEq, Eq)]
pub enum Act {
    Bid,
    MoveOut,
    KeepHouse,
    Transfer,
    Cancel,
    Accept,
    Reject,
    Lists,
    /// The buttons of an open form.
    Submit,
    RemovePlayers,
    Back,
}
impl Act {
    /// The number of the action in the ownership request.
    pub fn sale(self) -> Option<u8> {
        match self {
            Self::MoveOut => Some(1),
            Self::KeepHouse => Some(2),
            Self::Transfer => Some(3),
            Self::Cancel => Some(4),
            Self::Accept => Some(5),
            Self::Reject => Some(6),
            _ => None,
        }
    }
    /// The caption and the width of the button that opens the action.
    pub fn button(self) -> (&'static str, f32) {
        match self {
            Self::Bid => ("Bid", 64.),
            Self::MoveOut => ("Move Out", 64.),
            Self::KeepHouse => ("Cancel Move Out", 105.),
            Self::Transfer => ("Transfer", 64.),
            Self::Cancel => ("Cancel Transfer", 100.),
            Self::Accept => ("Accept Transfer", 100.),
            Self::Reject => ("Reject Transfer", 100.),
            Self::Lists => ("Edit Lists", 72.),
            Self::Submit => ("Save", 64.),
            Self::RemovePlayers => ("Remove Players", 100.),
            Self::Back => ("Cancel", 48.),
        }
    }
}

/// What the question before an action names.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Terms {
    pub house: String,
    /// The new owner, or the old one for the player a house is offered to.
    pub person: String,
    pub due: i64,
    pub price: u64,
    pub rent: u64,
}

/// A line of a form or of the left column: its label, its value and whether that is gold.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fact(pub &'static str, pub String, pub bool);

/// The left column below the map.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Card {
    pub title: &'static str,
    /// A text in place of the facts.
    pub text: &'static str,
    pub facts: Vec<Fact>,
    pub pending: &'static str,
    pub pending_facts: Vec<Fact>,
    /// From the right edge.
    pub acts: Vec<Act>,
    /// Why the Bid button is grey.
    pub refusal: &'static str,
    pub icons: [bool; 3],
}

impl House {
    pub fn icons(&self) -> [bool; 3] {
        [self.mine, self.transferred(), self.shop()]
    }
    /// What the server knows about the auction.
    pub fn auction_facts(&self) -> Vec<Fact> {
        let mut facts = Vec::new();
        if let Some((bid, ends)) = self.bid {
            facts.push(Fact("End Time:", moment(ends), false));
            facts.push(Fact("Highest Bid:", comma(bid), true));
        }
        if let Some(limit) = self.limit {
            facts.push(Fact("Your Limit:", comma(limit), true));
        }
        facts
    }
    pub fn transfer_facts(&self) -> Vec<Fact> {
        let Some(sale) = self.sale.as_ref().filter(|sale| sale.transfer_state != 0) else {
            return Vec::new();
        };
        vec![
            Fact("New Owner:", sale.recipient.clone(), false),
            Fact("Date:", moment(sale.due_at_unix_ms), false),
            Fact("Price:", comma(sale.price), true),
        ]
    }
    pub fn terms(&self) -> Terms {
        let sale = self.sale.as_ref();
        Terms {
            house: self.name.clone(),
            person: sale.map_or_else(String::new, |sale| {
                if offered(sale) {
                    sale.owner.clone()
                } else {
                    sale.recipient.clone()
                }
            }),
            due: sale.map_or(0, |sale| sale.due_at_unix_ms),
            price: sale.map_or(0, |sale| sale.price),
            rent: self.rent,
        }
    }
    /// The left column of `Cyclopedia.selectHouse`.
    pub fn card(&self) -> Card {
        let mut acts = Vec::new();
        let mut card = Card {
            icons: self.icons(),
            ..Card::default()
        };
        if self.auction {
            card.title = "Auction";
            card.facts = self.auction_facts();
            if self.bid.is_none() {
                card.text = "There is no bid so far.\nBe the first to bid on this house.";
            }
            acts.push(Act::Bid);
        } else {
            card.title = "Rental Details";
            card.facts.extend(
                self.tenant()
                    .map(|name| Fact("Tenant:", name.into(), false)),
            );
        }
        card.pending_facts = self.transfer_facts();
        if !card.pending_facts.is_empty() {
            card.pending = "Pending Transfer";
        } else if let Some(sale) = self
            .sale
            .as_ref()
            .filter(|sale| sale.move_out_state != 0 && sale.due_at_unix_ms > 0)
        {
            card.pending = "Pending Move Out";
            card.pending_facts = vec![Fact("Date:", moment(sale.due_at_unix_ms), false)];
        }
        for act in [
            Act::Transfer,
            Act::MoveOut,
            Act::Cancel,
            Act::KeepHouse,
            Act::Reject,
            Act::Accept,
        ] {
            if act.sale().is_some_and(|action| self.allows(action)) {
                acts.push(act);
            }
        }
        if self.listed {
            acts.push(Act::Lists);
        }
        card.acts = acts;
        card
    }
}

/// A date of the three combo boxes: the offset of the year from this one, the month and the day.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Date {
    pub base: i64,
    pub year: usize,
    pub month: usize,
    pub day: usize,
}
impl Date {
    /// The day after `now`, which the forms offer first.
    pub fn tomorrow(now: i64) -> Self {
        let number = |ms: i64, range: std::ops::Range<usize>| {
            format_ownership_date(ms)
                .get(range)
                .and_then(|part| part.parse::<i64>().ok())
                .unwrap_or(1)
        };
        let base = number(now, 0..4);
        let day = now + DAY;
        let index = |value: i64| usize::try_from(value - 1).unwrap_or(0);
        Self {
            base,
            year: usize::from(number(day, 0..4) > base),
            month: index(number(day, 5..7)),
            day: index(number(day, 8..10)),
        }
    }
    /// The end of that day in the server's time, or nothing for a day the month does not have.
    /// The server wants a full day of notice, which leaves tomorrow as the first possible day.
    pub fn text(self) -> String {
        format!(
            "{:04}-{:02}-{:02} 23:59:59 UTC",
            self.base + i64::from(self.year > 0),
            self.month + 1,
            self.day + 1
        )
    }
    pub fn due(self, now: i64) -> Option<i64> {
        parse_ownership_date(&self.text())
            .ok()
            .filter(|due| due - now >= DAY)
    }
}
