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
    pub page: u32,
    pub has_more: bool,
    pub rows: Vec<stash::StashRow>,
    pub row: Option<usize>,
    /// Live carried inventory and connected bag views, shared with the depot grid.
    pub carried: Vec<oteryn_client_runtime::depot::ItemEntry>,
    pub backpack: Option<oteryn_client_runtime::stash::ItemHandle>,
    pub pending: bool,
    pub feedback: Option<String>,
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
