//! Seeds the server's channel list for shared frontend caller tests only.
use crate::play::{Outbox, mailbox::lock};

impl Outbox {
    pub(crate) fn bevy_public_rooms_listed(&self, public_rooms: oteryn_session::ChatRoomSet) {
        lock(&self.0).chat_private.list = Some(oteryn_session::ChatChannelList {
            public_rooms,
            own_channel: None,
            invited: Vec::new(),
        });
    }
}
