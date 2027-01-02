#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Intent {
    Preview,
    Refresh,
    Projection,
    Set,
}
/// How far the list of the house's podiums is read; it starts again with each opening.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Listing {
    #[default]
    Due,
    Reading,
    Done,
}
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Panel {
    /// The podiums of the house the player stands in: item and name.
    pub podiums: Vec<([u8; 16], String)>,
    pub listing: Listing,
    /// Why the server gave no list.
    pub list_note: String,
    pub artwork: Option<oteryn_client_runtime::cui3::house_podium::preview::Artwork>,
    pub graphic_worker: bool,
    pub preview_requested: bool,
    pub selected: bool,
    /// Capability 489 is selected: requests and projections carry the display flags.
    pub flagged: bool,
    pub full: bool,
    /// Whether the loaded revision has an explicit Renown appearance.
    pub loaded_appearance: bool,
    /// Outfit sex, addon bits, illumination and optional secondary mount key.
    pub appearance: [String; 4],
    /// The platform, outfit and mount switches of the draft display.
    pub flags: oteryn_client_runtime::cui3::house_podium::DisplayFlags,
    pub open: bool,
    pub pending: bool,
    pub pending_kind: u32,
    pub fields: [String; 4],
    pub feedback: String,
    pub summary: String,
    pub revision: Option<u64>,
    pub loaded_item: String,
    pub projection: String,
}
impl Panel {
    pub fn begin(&mut self, kind: u32) -> bool {
        if !self.selected {
            self.feedback = tr!("Unavailable in this session").into();
            return false;
        }
        if self.pending {
            self.feedback = tr!("Waiting for the server").into();
            return false;
        }
        self.pending = true;
        self.pending_kind = kind;
        self.feedback.clear();
        true
    }
    /// Switch the draft between outfit, mount and creature displays and its facing.
    /// The committed projection is untouched; only the unsaved preview changes.
    pub fn choose_display(&mut self, kind: u8, direction: u8) -> bool {
        if !(1..=3).contains(&kind) || direction > 3 || self.pending {
            return false;
        }
        let (kind, direction) = (kind.to_string(), direction.to_string());
        if self.fields[1] != kind || self.fields[2] != direction {
            self.fields[1] = kind;
            self.fields[2] = direction;
            self.artwork = None;
        }
        true
    }
    pub fn failed(&mut self, message: &str) {
        self.pending = false;
        self.feedback = message.into();
    }
}
