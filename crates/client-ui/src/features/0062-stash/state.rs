use super::*;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct StashPanel {
    pub query: String,
    pub server_filtered: bool,
    pub category: String,
    pub trader: String,
    pub sort: Sort,
    pub reverse: bool,
    pub last_server_page: Option<u32>,
    pub preferences_edit: u64,
    pub return_from_market: bool,
    pub selected: bool,
    pub actions_selected: bool,
    pub container_selected: bool,
    pub container_stow: ContainerStow,
    /// The running preview was asked for with the stow prompt off.
    pub container_unprompted: bool,
    pub container_stowed: Option<u32>,
    pub row_action: Option<stash::StashRowIntent>,
    /// The window was closed since the row action was sent, so its answer opens nothing.
    pub row_abandoned: bool,
    pub market_definition: Option<std::num::NonZeroU32>,
    /// The item of a row whose Cyclopedia page opens next.
    pub cyclopedia_definition: Option<std::num::NonZeroU32>,
    pub open: bool,
    /// The last page read so far; `rows` holds every page up to it.
    pub page: u32,
    /// Where each page read so far starts in `rows`.
    pub starts: Vec<usize>,
    /// What the running request does to the list.
    pub asks: Asks,
    /// Rows moved between the pages before the changed one, so the list is read anew.
    pub stale: bool,
    pub has_more: bool,
    pub rows: Vec<stash::StashRow>,
    pub row: Option<usize>,
    /// Live carried inventory and connected bag views, shared with the depot grid.
    pub carried: Vec<oteryn_client_runtime::depot::ItemEntry>,
    pub backpack: Option<oteryn_client_runtime::stash::ItemHandle>,
    pub pending: bool,
    pub feedback: Option<String>,
}

/// What the answer to a request does to the pages read so far.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Asks {
    /// The answer is the list.
    #[default]
    List,
    /// The answer continues the list by itself, without the player.
    More,
    /// The answer is a page of the list again.
    Change,
}

impl StashPanel {
    /// The page that the row was read with.
    pub fn page_of(&self, handle: [u8; 16]) -> u32 {
        self.rows
            .iter()
            .position(|row| row.handle == handle)
            .map(|index| self.starts.partition_point(|start| *start <= index))
            .and_then(|pages| u32::try_from(pages.checked_sub(1)?).ok())
            .unwrap_or(self.page)
    }

    /// Nothing more is read by itself after a request that brought no page.
    pub fn end_request(&mut self) {
        if std::mem::take(&mut self.asks) == Asks::More {
            self.has_more = false;
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ContainerStow {
    #[default]
    Idle,
    Previewing {
        source: std::num::NonZeroU64,
        show_quote: bool,
    },
    Quoted {
        id: std::num::NonZeroU64,
        quantity: u32,
    },
    Confirming(std::num::NonZeroU64),
}

impl ContainerStow {
    pub fn discard_quote(&mut self) {
        if let Self::Previewing { show_quote, .. } = self {
            *show_quote = false;
        } else if matches!(self, Self::Quoted { .. }) {
            *self = Self::Idle;
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Sort {
    #[default]
    Name,
    Stock,
}
