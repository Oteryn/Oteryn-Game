//! What the server told the client about each player in the battle list.
use oteryn_client_runtime::{cui3::battle_metadata::PlayerMetadata, party_skull::PartyIcon};
use oteryn_session::EntityRef;

impl crate::play::Outbox {
    /// Party shields and skulls, vocations and guilds, and one summon with its master.
    pub(crate) fn bevy_battle_facts(
        &self,
        players: Vec<(PartyIcon, PlayerMetadata)>,
        (summon, master): (EntityRef, EntityRef),
    ) {
        let mut mailbox = crate::play::mailbox::lock(&self.0);
        for (icon, metadata) in players {
            mailbox.properties.party_skull.icons.push(icon);
            mailbox
                .battle
                .metadata
                .values
                .insert(metadata.entity, metadata);
        }
        std::sync::Arc::make_mut(&mut mailbox.party_summons).insert(summon, master);
    }
}
