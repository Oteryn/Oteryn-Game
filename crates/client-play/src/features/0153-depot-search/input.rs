use crate::combat_input::PlayCommand;
use crate::play::{PlayLink, mailbox::lock};
impl PlayLink {
    pub fn depot_search_request(&self, payload: Vec<u8>) {
        let mut mailbox = lock(&self.mailbox);
        let command = oteryn_client_ui::depot_search::command(payload);
        if let Some(command) =
            oteryn_client_ui::depot_search::request(&mut mailbox.depot_search, command)
            && self
                .commands
                .send(PlayCommand::ServerMechanic(command))
                .is_err()
        {
            mailbox.depot_search.pending = false;
            mailbox.depot_search.feedback = Some(tr!("The session has ended").into());
        }
    }
    /// The window opened: its list is read from the start.
    pub fn depot_search_read_again(&self) {
        lock(&self.mailbox).depot_search.read_again();
    }
    /// Looks up where an item is stored, once no answer is awaited.
    pub fn depot_search_look(&self, client_id: u32) {
        lock(&self.mailbox).depot_search.look = Some(client_id);
    }
    /// Sends the next request the open window makes by itself.
    pub fn depot_search_read_on(&self) {
        let next = lock(&self.mailbox).depot_search.next_request();
        if let Some(Ok(payload)) =
            next.map(oteryn_client_runtime::cui3::depot_search::encode_request)
        {
            self.depot_search_request(payload);
        }
    }
    pub fn depot_search_input(
        &self,
        events: &[oteryn_input_actions::NormalizedInputEvent],
    ) -> bool {
        if !oteryn_client_ui::depot_search::open_key(events) {
            return false;
        }
        lock(&self.mailbox).depot_search.open = true;
        true
    }
}
