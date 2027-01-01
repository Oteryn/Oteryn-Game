use super::NoticePanel;
use oteryn_client_runtime::tutorial_notices::Notice;
/// The most lines that are kept.
const LINES: usize = 32;
impl NoticePanel {
    pub fn apply(&mut self, notice: Notice) {
        match notice {
            Notice::Tutorial(text) => self.hint(0, text),
            Notice::ServerSave { minutes } => self.save_minutes = Some(minutes),
        }
    }
    /// Adds the line of the hint with this number.
    pub fn hint(&mut self, id: u8, text: String) {
        if self.tutorial.len() == LINES {
            self.tutorial.pop_front();
            self.tutorial_ids.pop_front();
        }
        self.tutorial.push_back(text);
        self.tutorial_ids.push_back(id);
    }
    /// The kept lines with their numbers, oldest first.
    pub fn hints(&self) -> impl Iterator<Item = (u8, &str)> {
        let ids = self.tutorial_ids.iter().copied();
        let lines = self.tutorial.iter().map(String::as_str);
        ids.chain(std::iter::repeat(0)).zip(lines)
    }
    /// Takes every line out, to add them to another panel.
    pub fn take_hints(&mut self) -> Vec<(u8, String)> {
        let ids = std::mem::take(&mut self.tutorial_ids).into_iter();
        let lines = std::mem::take(&mut self.tutorial);
        ids.chain(std::iter::repeat(0)).zip(lines).collect()
    }
}

pub fn apply(panel: &mut NoticePanel, notice: Notice) {
    panel.apply(notice);
}
