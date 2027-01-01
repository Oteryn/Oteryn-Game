use oteryn_client_runtime::cui3::depot_search::{Reply, Request, SearchResult};
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DepotSearchPanel {
    pub selected: bool,
    pub open: bool,
    pub pending: bool,
    pub item_id: u32,
    pub tier: u8,
    pub reply: Option<Reply>,
    pub feedback: Option<String>,
    /// Every item of the list read so far, page after page.
    pub listed: Vec<SearchResult>,
    /// Where the item looked up last is stored.
    pub located: Option<SearchResult>,
    /// The item to look up, and the id after which the list reads on, as soon as no answer is
    /// awaited.
    pub look: Option<u32>,
    /// The tiers of the item looked up last whose places are still to be asked.
    pub details: Vec<(u32, u8)>,
    pub next_page: Option<u32>,
    pub asked: Option<Request>,
}
impl DepotSearchPanel {
    /// The window opened: the list is read from its start.
    pub fn read_again(&mut self) {
        self.next_page = Some(0);
        self.located = None;
        self.look = None;
        self.details.clear();
    }
    /// The next request the window makes by itself.
    pub fn next_request(&mut self) -> Option<Request> {
        if !self.selected || self.pending {
            return None;
        }
        self.look
            .take()
            .map(|client_id| Request::Search { client_id })
            .or_else(|| {
                let (client_id, tier) = self.details.pop()?;
                Some(Request::Detail { client_id, tier })
            })
            .or_else(|| self.next_page.take().map(|after| Request::Open { after }))
    }
}
