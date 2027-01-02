use oteryn_client_runtime::chat_public_channels::{ChatLine, ChatRoom, ChatRoomSet};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatPanel {
    pub console: crate::chat::Console,
    pub guild_selected: bool,
    pub guild_open: bool,
    pub guild_motd_notice: Option<String>,
    pub guild: oteryn_client_runtime::chat_guild_room::GuildRoomState,
    pub selected: bool,
    pub speech_selected: bool,
    pub open: bool,
    pub rooms: ChatRoomSet,
    pub lines: Vec<ChatLine>,
    /// Received-line count published with this log snapshot.
    pub received: u64,
    /// Received events awaiting the next log snapshot.
    pub pending_lines: u64,
    /// Positional speech invalidation epoch.
    pub scope: u64,
    /// Capability 493: the recipient of each own private echo, in step with `lines`.
    pub recipients: Vec<Option<String>>,
    pub room: ChatRoom,
    pub text: String,
    pub pending: bool,
    /// The room that the server last refused for good, as after a lost role.
    pub refused_open: Option<ChatRoom>,
    pub feedback: Option<String>,
}

impl Default for ChatPanel {
    fn default() -> Self {
        Self {
            console: Default::default(),
            guild_selected: false,
            guild_open: false,
            guild_motd_notice: None,
            guild: Default::default(),
            selected: false,
            speech_selected: false,
            open: false,
            rooms: ChatRoomSet::default(),
            lines: Vec::new(),
            received: 0,
            pending_lines: 0,
            scope: 0,
            recipients: Vec::new(),
            room: ChatRoom::World,
            text: String::new(),
            pending: false,
            refused_open: None,
            feedback: None,
        }
    }
}
