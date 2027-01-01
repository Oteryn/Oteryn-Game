pub use super::quick_loot::{DropRow, LOOT_HEADER, Loot, drop_rows, text_rows};
use oteryn_client_runtime::charm_progression::catalogue::{Card, Request, decode_animus_xp_page};
/// The Animus Masteries of the creature list, read one category at a time.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AnimusList {
    /// The mastered creatures and their experience bonus in hundredths of a percent.
    pub marks: std::sync::Arc<std::collections::BTreeMap<u16, u16>>,
    /// The number of the category read last, from one, and where its next page starts.
    category: u8,
    next: Option<u16>,
    pub pending: Option<Request>,
}
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Catalogue {
    pub detail_card: Option<Card>,
    /// The identity of each creature opened in this session, by its race: a podium names a
    /// creature by it.
    pub tracker_keys: std::collections::BTreeMap<u16, String>,
    /// The creatures whose identity is asked for beside their loot, which comes without it.
    pub keys_pending: std::collections::BTreeSet<u16>,
    pub names: std::collections::BTreeMap<u16, String>,
    /// Every creature read so far, by its race; `complete` after the last page. Shared, because
    /// the windows copy the panel in every frame.
    pub cards: std::sync::Arc<Vec<Card>>,
    pub categories: Vec<String>,
    pub complete: bool,
    /// The race after which the page in flight starts.
    pub index_pending: Option<u16>,
    /// Refusals of the next page; it is asked for at most twice.
    pub index_refusals: u8,
    pub detail: String,
    pub quick_loot_selected: bool,
    /// The loot of the detail's creature, over all its pages.
    pub drops: Vec<DropRow>,
    pub animus_xp_selected: bool,
    pub animus_pending: Option<Request>,
    pub animus_bonus_basis_points: Option<u16>,
    pub animus_list: AnimusList,
    pub next_loot: Option<u16>,
    pub pending: Option<Request>,
    /// The name of the creature another window asked to show.
    pub target: Option<String>,
}
impl Catalogue {
    pub fn clear_detail(&mut self) {
        self.detail.clear();
        self.detail_card = None;
        self.next_loot = None;
        self.drops.clear();
        self.animus_bonus_basis_points = None;
    }

    pub fn name(&self, race: u16) -> Option<&str> {
        self.names
            .get(&race)
            .or_else(|| self.card(race).map(|card| &card.name))
            .map(String::as_str)
    }

    pub fn card(&self, race: u16) -> Option<&Card> {
        self.cards
            .binary_search_by_key(&race, |card| card.race)
            .ok()
            .and_then(|index| self.cards.get(index))
    }
}
pub fn text(panel: &super::Panel) -> String {
    use std::fmt::Write;
    let catalogue = &panel.catalogue;
    let mut out = format!("Creature catalogue\r\n{}\r\n", panel.feedback);
    if panel.pending {
        out.push_str(tr!("Waiting for the server\r\n"));
    }
    if let Some(card) = catalogue
        .cards
        .iter()
        .find(|card| panel.fields[1] == card.race.to_string())
    {
        out.push_str(&super::illustration::illustration(card));
    }
    for (index, category) in catalogue.categories.iter().enumerate() {
        let _ = writeln!(out, "Category {}: {category}\r", index + 1);
    }
    if catalogue.cards.is_empty() {
        out.push_str("No creatures loaded.\r\n");
    }
    for card in catalogue.cards.iter() {
        let _ = writeln!(
            out,
            "{}Race {}: {} [{}]\r",
            if panel.fields[1] == card.race.to_string() {
                "> "
            } else {
                ""
            },
            card.race,
            card.name,
            card.category
        );
    }
    out.push_str(&catalogue.detail);
    if let Some(bonus) = catalogue.animus_bonus(&panel.fields[1]) {
        let _ = write!(out, "\r\n{bonus}");
    }
    if let Some((current, goal)) = catalogue.echo_warden_progress(&panel.fields[1]) {
        let state = if current == goal {
            "complete"
        } else {
            "incomplete"
        };
        let _ = write!(
            out,
            "\r\nEcho Warden: {current}/{goal} first defeat ({state})"
        );
    }
    if catalogue.next_loot.is_some() {
        out.push_str("\r\nMore loot entries available");
    }
    out
}

impl Catalogue {
    pub fn apply_animus_bonus(&mut self, race: u16, payload: &[u8]) -> bool {
        let Ok((page, bonuses)) = decode_animus_xp_page(payload) else {
            return false;
        };
        let ([card], [bonus]) = (page.cards.as_slice(), bonuses.as_slice()) else {
            return false;
        };
        if card.race != race
            || self
                .detail_card
                .as_ref()
                .is_none_or(|detail| detail.race != race)
        {
            return false;
        }
        self.animus_bonus_basis_points = Some(*bonus);
        true
    }

    /// The next page of the masteries of this category; `None` while one is on its way and after
    /// the last. A category opened after another one is read again.
    pub fn animus_list_request(&mut self, category: &str) -> Option<Request> {
        if !self.animus_xp_selected || self.animus_list.pending.is_some() {
            return None;
        }
        let index = self.categories.iter().position(|name| name == category)?;
        let category = u8::try_from(index + 1).ok()?;
        let list = &mut self.animus_list;
        if list.category != category {
            list.category = category;
            list.next = Some(0);
        }
        list.pending = Some(Request {
            after: list.next.take()?,
            race: 0,
            category,
        });
        list.pending
    }

    /// Takes the answer to `animus_list_request`. A refused page ends the reading of its category.
    pub fn apply_animus_list(&mut self, request: Request, accepted: Option<&[u8]>) {
        let list = &mut self.animus_list;
        if list.pending != Some(request) {
            return;
        }
        list.pending = None;
        let Some((page, bonuses)) = accepted.and_then(|body| decode_animus_xp_page(body).ok())
        else {
            return;
        };
        let marks = std::sync::Arc::make_mut(&mut list.marks);
        for (card, bonus) in page.cards.iter().zip(bonuses) {
            if bonus == 0 {
                marks.remove(&card.race);
            } else {
                marks.insert(card.race, bonus);
            }
        }
        list.next = page.next.filter(|next| *next > request.after);
    }

    pub fn animus_bonus(&self, race: &str) -> Option<String> {
        self.detail_card
            .as_ref()
            .filter(|card| card.race.to_string() == race)?;
        let bonus = self.animus_bonus_basis_points?;
        Some(if bonus == 0 {
            tr!("Animus Mastery: Incomplete").into()
        } else {
            lfmt!("Animus Mastery: +{}.{:02}% XP", bonus / 100, bonus % 100)
        })
    }

    /// The server records the first Warden defeat per species, independently of normal kills.
    /// A legacy card without the optional observation is unknown, not zero progress.
    pub fn echo_warden_progress(&self, race: &str) -> Option<(u8, u8)> {
        self.selected_card(race)?
            .echo_warden_completed
            .map(|completed| (u8::from(completed), 1))
    }

    pub fn selected_card(&self, race: &str) -> Option<&Card> {
        self.detail_card
            .as_ref()
            .filter(|c| c.race.to_string() == race)
            .or_else(|| self.card(race.parse().ok()?))
    }
}
