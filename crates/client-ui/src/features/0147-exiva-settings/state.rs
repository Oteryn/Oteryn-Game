use super::*;
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExivaPanel {
    pub selected: bool,
    pub open: bool,
    pub list: Option<PlayerList>,
    pub guilds: bool,
    pub pending: bool,
    pub error: Option<&'static str>,
}
impl ExivaPanel {
    pub fn apply(&mut self, bytes: &[u8]) -> bool {
        let guilds = matches!(bytes, [3, 0 | 1, ..]);
        let mut normalized;
        let payload = if guilds && bytes.len() <= 9203 {
            normalized = bytes.to_vec();
            normalized[0] = 2;
            normalized.as_slice()
        } else {
            bytes
        };
        if let Some(list) = PlayerList::decode(payload) {
            self.guilds = guilds;
            self.list = Some(list);
            self.error = None;
            true
        } else {
            self.error = Some(tr!("Exiva request refused; refresh the list"));
            false
        }
    }
}
