pub use super::quick_loot::{DropRow, LOOT_HEADER, drop_rows};
use oteryn_client_runtime::charm_progression::catalogue::{Page, Request, decode_animus_xp_page};
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Catalogue {
    pub open: bool,
    pub detail_card: Option<oteryn_client_runtime::charm_progression::catalogue::Card>,
    pub names: std::collections::BTreeMap<u16, String>,
    pub page: Page,
    pub detail: String,
    pub quick_loot_selected: bool,
    pub drops: Vec<DropRow>,
    pub animus_xp_selected: bool,
    pub animus_pending: Option<Request>,
    pub animus_bonus_basis_points: Option<u16>,
    pub search: Option<CreatureSearch>,
    pub cursor: u16,
    pub previous: Vec<u16>,
    pub category: u8,
    pub next_loot: Option<u16>,
    pub pending: Option<Request>,
}
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CreatureSearch {
    pub name: String,
    pub previous_race: String,
    pub eligible: Option<std::collections::BTreeSet<u16>>,
    pub cards: Vec<oteryn_client_runtime::charm_progression::catalogue::Card>,
    pub next: Option<u16>,
    /// Refusals of the page at `next`; it is asked for at most twice.
    pub refusals: u8,
}
impl Catalogue {
    pub fn clear_detail(&mut self) {
        self.detail.clear();
        self.detail_card = None;
        self.next_loot = None;
        self.drops.clear();
        self.animus_bonus_basis_points = None;
    }

    pub fn visible_cards(&self) -> &[oteryn_client_runtime::charm_progression::catalogue::Card] {
        self.search
            .as_ref()
            .map_or(&self.page.cards, |search| &search.cards)
    }
}
pub fn text(panel: &super::Panel) -> String {
    use std::fmt::Write;
    let catalogue = &panel.catalogue;
    let category = catalogue
        .category
        .checked_sub(1)
        .and_then(|i| catalogue.page.categories.get(usize::from(i)))
        .map_or("All categories", String::as_str);
    let mut out = format!("Creature catalogue — {category}\r\n{}\r\n", panel.feedback);
    if panel.pending {
        out.push_str(tr!("Waiting for the server\r\n"));
    }
    if let Some(card) = catalogue
        .page
        .cards
        .iter()
        .find(|card| panel.fields[1] == card.race.to_string())
    {
        out.push_str(&super::illustration::illustration(card));
    }
    for (index, category) in catalogue.page.categories.iter().enumerate() {
        let _ = writeln!(out, "Category {}: {category}\r", index + 1);
    }
    if catalogue.page.cards.is_empty() {
        out.push_str("No creatures on this page. Browse or change category.\r\n");
    }
    for card in &catalogue.page.cards {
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
    if catalogue.page.next.is_some() {
        out.push_str("Next catalogue page available\r\n");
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

    pub fn selected_card(
        &self,
        race: &str,
    ) -> Option<&oteryn_client_runtime::charm_progression::catalogue::Card> {
        self.detail_card
            .as_ref()
            .filter(|c| c.race.to_string() == race)
            .or_else(|| {
                self.visible_cards()
                    .iter()
                    .find(|c| c.race.to_string() == race)
            })
    }
}
