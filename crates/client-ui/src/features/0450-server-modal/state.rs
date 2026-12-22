use oteryn_client_runtime::server_modal::{Answer, Dialog};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pending {
    Query,
    Answer(Answer),
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum TerminalReplies {
    #[default]
    Probing,
    Enabled,
    Unsupported,
}
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Panel {
    pub selected: bool,
    /// Capability 490 is selected: dialogs carry an input block and answers a value.
    pub input: bool,
    pub defaults: bool,
    pub active_input: Option<oteryn_client_runtime::server_modal::input::DialogInput>,
    pub pending: Option<Pending>,
    pub active: Option<Dialog>,
    pub feedback: Option<&'static str>,
    /// An answer was not accepted, so the shown dialog may no longer exist on the server: the
    /// next query is sent although one is active, and replaces or closes it.
    pub recheck: bool,
    pub terminal_replies: TerminalReplies,
    pub logged_out: bool,
}
