//! What each tab asks for, where it stands and how its pages turn.
use super::{Group, Tab};
use oteryn_client_runtime::cyclopedia_character::{
    CharacterTab,
    gallery::{Kind, Page},
};
use oteryn_client_ui::cyclopedia_character::{
    AugmentIntent, CyclopediaCharacterPanel, FeedbackTab, Intent,
};
impl Tab {
    pub const ALL: [Self; 15] = [
        Self::General,
        Self::Character(CharacterTab::Offence),
        Self::Character(CharacterTab::Defence),
        Self::Character(CharacterTab::Misc),
        Self::Character(CharacterTab::RecentDeaths),
        Self::Character(CharacterTab::RecentPvpKills),
        Self::Character(CharacterTab::Achievements),
        Self::Items,
        Self::Character(CharacterTab::Appearances),
        Self::Mounts,
        Self::Familiars,
        Self::Character(CharacterTab::StoreSummary),
        Self::Character(CharacterTab::Inspection),
        Self::Badges,
        Self::Titles,
    ];
    /// The kind of appearance that the page shows.
    pub(super) fn looks(self) -> Option<Kind> {
        match self {
            Self::Character(CharacterTab::Appearances) => Some(Kind::Outfit),
            Self::Mounts => Some(Kind::Mount),
            Self::Familiars => Some(Kind::Familiar),
            _ => None,
        }
    }
    /// Whether the answered page holds only kinds that come before the wanted one.
    pub(super) fn looks_further(self, panel: &CyclopediaCharacterPanel) -> bool {
        let (Some(wanted), Some(page)) = (self.looks(), &panel.gallery.page) else {
            return false;
        };
        !panel.request_pending()
            && panel.feedback.is_none()
            && panel.gallery.outfit_source.is_none()
            && has_next(page)
            && page.entries.iter().all(|entry| entry.kind < wanted)
    }
    pub(super) fn intent(self) -> Option<Intent> {
        Some(match self {
            Self::General => Intent::SelectTab(CharacterTab::GeneralStats),
            Self::Character(CharacterTab::Appearances) | Self::Mounts | Self::Familiars => {
                Intent::Appearances
            }
            Self::Character(CharacterTab::Inspection) => Intent::ProfileInspection,
            Self::Character(tab) => Intent::SelectTab(tab),
            Self::Items => Intent::Items,
            Self::KillCredits => {
                Intent::KillCredits(oteryn_client_ui::combat_occurrences::Page::First)
            }
            Self::Badges => Intent::Badges,
            Self::Titles => return None,
        })
    }
    pub(super) fn feedback_tab(self) -> FeedbackTab {
        match self {
            Self::General => FeedbackTab::Character(CharacterTab::GeneralStats),
            Self::Character(tab) => FeedbackTab::Character(tab),
            Self::Items => FeedbackTab::Items,
            Self::KillCredits => FeedbackTab::KillCredits,
            Self::Mounts => FeedbackTab::Character(CharacterTab::Appearances),
            Self::Familiars => FeedbackTab::Familiars,
            Self::Badges => FeedbackTab::Badges,
            Self::Titles => FeedbackTab::Titles,
        }
    }

    pub(super) fn label(self) -> &'static str {
        use crate::bevy_shell::gameplay_dialogs::popup::context_caption as localized;
        match self {
            Self::General | Self::Character(CharacterTab::GeneralStats) => {
                localized("General stats", "Statystyki ogólne")
            }
            Self::Character(CharacterTab::Offence) => localized("Offence", "Atak"),
            Self::Character(CharacterTab::Defence) => localized("Defence", "Obrona"),
            Self::Character(CharacterTab::Misc) => localized("Miscellaneous", "Pozostałe"),
            Self::Character(CharacterTab::RecentDeaths) => {
                localized("Recent deaths", "Ostatnie zgony")
            }
            Self::Character(CharacterTab::RecentPvpKills) => {
                localized("Recent PvP kills", "Ostatnie zabójstwa PvP")
            }
            Self::Character(CharacterTab::Achievements) => tr!("Achievements"),
            Self::Character(CharacterTab::Appearances) => localized("Outfits", "Stroje"),
            Self::Character(CharacterTab::StoreSummary) => {
                localized("Store summary", "Podsumowanie sklepu")
            }
            Self::Character(CharacterTab::Inspection) => {
                localized("Character profile", "Profil postaci")
            }
            Self::Items => localized("Item summary", "Zestawienie przedmiotów"),
            Self::KillCredits => localized("Player kill credits", "Punkty za zabójstwa graczy"),
            Self::Mounts => localized("Mounts", "Wierzchowce"),
            Self::Familiars => localized("Familiars", "Chowańce"),
            Self::Badges => localized("Badges", "Odznaki"),
            Self::Titles => tr!("Titles"),
        }
    }
    pub(super) fn can_page(self, next: bool, panel: &CyclopediaCharacterPanel) -> bool {
        if let Some(wanted) = self.looks() {
            return panel.gallery.page.as_ref().is_some_and(|page| {
                if next {
                    has_next(page) && page.entries.last().is_none_or(|row| row.kind <= wanted)
                } else {
                    page.offset > 0 && page.entries.first().is_none_or(|row| row.kind >= wanted)
                }
            });
        }
        if self == Self::Items {
            return panel.items.page.as_ref().is_some_and(|page| {
                if next {
                    usize::from(page.offset) + page.rows.len() < usize::from(page.total)
                } else {
                    page.offset > 0
                }
            });
        }
        if self == Self::KillCredits {
            return panel.kill_credits.can_page(credit_page(next));
        }
        self.page(next, panel).is_some()
    }
    pub(super) fn page(self, next: bool, panel: &CyclopediaCharacterPanel) -> Option<Intent> {
        Some(match self {
            Self::Character(CharacterTab::Offence) if panel.augments.open => {
                let page = panel.augments.page.as_ref()?;
                let intent = if next && page.has_more() {
                    AugmentIntent::Next
                } else if !next && page.query.page > 0 {
                    AugmentIntent::Previous
                } else {
                    return None;
                };
                Intent::SpellAugments(intent)
            }
            Self::KillCredits => Intent::KillCredits(credit_page(next)),
            Self::Character(CharacterTab::Achievements)
                if panel.achievement_completion.is_none() =>
            {
                let page = panel.achievements.page.as_ref()?;
                if next && page.has_more && page.page < u32::from(u8::MAX) {
                    Intent::Next
                } else if !next && page.page > 0 {
                    Intent::Previous
                } else {
                    return None;
                }
            }
            Self::Items => {
                if next {
                    Intent::ItemsNext
                } else {
                    Intent::ItemsPrevious
                }
            }
            Self::Character(CharacterTab::Appearances) | Self::Mounts | Self::Familiars => {
                if next {
                    Intent::GalleryNext
                } else {
                    Intent::GalleryPrevious
                }
            }
            Self::Character(tab @ (CharacterTab::RecentDeaths | CharacterTab::RecentPvpKills)) => {
                let current = panel
                    .displayed_offset
                    .filter(|_| panel.history_tab == Some(tab))?;
                let step = u16::from(panel.limit);
                let offset = if next && panel.history.len() >= usize::from(panel.limit) {
                    current.checked_add(step)?
                } else if !next && current > 0 {
                    current.saturating_sub(step)
                } else {
                    return None;
                };
                Intent::HistoryPage {
                    tab,
                    offset,
                    forward: next,
                }
            }
            _ => return None,
        })
    }
}
fn has_next(page: &Page) -> bool {
    usize::from(page.offset) + page.entries.len() < usize::from(page.total)
}
fn credit_page(next: bool) -> oteryn_client_ui::combat_occurrences::Page {
    use oteryn_client_ui::combat_occurrences::Page;
    if next { Page::Next } else { Page::Previous }
}

impl Group {
    pub fn of(tab: Tab) -> Self {
        match tab {
            Tab::General
            | Tab::Badges
            | Tab::Character(
                CharacterTab::GeneralStats
                | CharacterTab::Offence
                | CharacterTab::Defence
                | CharacterTab::Misc,
            ) => Self::General,
            Tab::KillCredits
            | Tab::Character(CharacterTab::RecentDeaths | CharacterTab::RecentPvpKills) => {
                Self::Battle
            }
            Tab::Mounts | Tab::Familiars | Tab::Character(CharacterTab::Appearances) => {
                Self::Appearances
            }
            Tab::Items
            | Tab::Titles
            | Tab::Character(
                CharacterTab::Achievements | CharacterTab::StoreSummary | CharacterTab::Inspection,
            ) => Self::Closed,
        }
    }
}
