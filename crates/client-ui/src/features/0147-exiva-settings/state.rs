use super::*;
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExivaPanel {
    pub selected: bool,
    pub open: bool,
    pub list: Option<PlayerList>,
    pub pending: bool,
    pub error: Option<&'static str>,
    /// Names added together whose answers are still to come, in the order they were sent.
    pub adding: Vec<String>,
    /// The names among them that the server refused.
    pub refused: Vec<String>,
    /// Names of the text field that are done: taken by the server, or on the list already when they
    /// were sent. The field keeps its words, so "Apply" must not send them again.
    pub added: Vec<String>,
    /// The permissions the player has marked but not yet applied.
    pub draft: Option<u8>,
    /// The server took the last change.
    pub saved: bool,
}
impl ExivaPanel {
    /// The marked permissions while they differ from the server's.
    #[must_use]
    pub fn unapplied(&self) -> Option<u8> {
        let list = self.list.as_ref()?;
        self.draft.filter(|modes| *modes != list.modes)
    }
    /// An answer has come; the window waits until each of the names has its own.
    pub fn answered(&mut self, accepted: bool) {
        if !self.adding.is_empty() {
            let name = self.adding.remove(0);
            if !accepted {
                self.refused.push(name);
            }
        }
        self.pending = !self.adding.is_empty();
    }
    /// The oldest request ends without an answer; the names behind it still get theirs.
    pub fn dropped(&mut self, text: &'static str) {
        if self.pending {
            self.error = Some(text);
        }
        if !self.adding.is_empty() {
            self.adding.remove(0);
        }
        self.pending = !self.adding.is_empty();
    }
    pub fn apply(&mut self, bytes: &[u8]) -> bool {
        if let Some(list) = PlayerList::decode(bytes) {
            self.list = Some(list);
            self.error = None;
            true
        } else {
            self.error = Some(tr!("Exiva request refused; refresh the list"));
            false
        }
    }
}
