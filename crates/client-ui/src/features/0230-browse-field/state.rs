use oteryn_client_runtime::cui3::item_view::WorldTilePosition;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FeedbackTarget {
    View(u8),
    Opening(WorldTilePosition),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BrowseFieldPanel {
    pub selected: bool,
    pub views: oteryn_client_runtime::cui3::container_tree::ContainerViews,
    pub inventory: oteryn_client_runtime::cui3::item_view::CharacterInventory,
    pub open: bool,
    pub pending: bool,
    pub x: i32,
    pub y: i32,
    pub floor: i16,
    pub view_id: u8,
    pub index: u16,
    pub response: Vec<u8>,
    pub feedback: Option<String>,
    pub feedback_target: Option<FeedbackTarget>,
}
