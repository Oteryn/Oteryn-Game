//! Names of items the client only knows by number, asked of the server one at a time.
use crate::play::{Outbox, mailbox::lock};
use oteryn_client_ui::inspection;
use std::collections::BTreeMap;

#[derive(Debug, Default)]
pub(in crate::play) struct ItemNames {
    /// `None` keeps an item the server gave no name for, so it is not asked again.
    pub(in crate::play) known: BTreeMap<u32, Option<String>>,
    pub(in crate::play) pending: Option<u32>,
}

#[cfg(bevy_shell)]
impl crate::play::PlayLink {
    /// The names known now. The first unknown one is asked for in the background.
    pub fn item_names(&self, items: &[u32]) -> BTreeMap<u32, String> {
        self.names_of(items, false)
    }
    /// The same for a list that is always on screen: nobody waits for its next name, so it is
    /// not asked for ahead of a step.
    pub fn item_names_in_a_gap(&self, items: &[u32]) -> BTreeMap<u32, String> {
        self.names_of(items, true)
    }
    fn names_of(&self, items: &[u32], in_a_gap: bool) -> BTreeMap<u32, String> {
        use oteryn_client_runtime::raw_feature::FeatureCommand;
        let mut mailbox = lock(&self.mailbox);
        let mut names = BTreeMap::new();
        let mut unknown = None;
        for item in items {
            let name = mailbox
                .discovery
                .inspection
                .catalogue
                .get(item)
                .map(|item| item.name.clone())
                .or_else(|| {
                    let info = mailbox.analyser.item_info.get(item)?;
                    Some(info.name.clone())
                })
                .or_else(|| mailbox.item_names.known.get(item).cloned().flatten());
            if let Some(name) = name {
                names.insert(*item, name);
            } else if !mailbox.item_names.known.contains_key(item) {
                unknown = unknown.or(Some(*item));
            }
        }
        let Some(item) = unknown else {
            return names;
        };
        if !mailbox.discovery.inspection.selected || mailbox.item_names.pending.is_some() {
            return names;
        }
        let Ok(payload) = inspection::encode_request(inspection::Request::Catalogue(item)) else {
            return names;
        };
        if in_a_gap && !mailbox.take_quiet_read() {
            return names;
        }
        let query = FeatureCommand {
            capability: 132,
            kind: 153,
            payload,
        };
        if self
            .commands
            .send(crate::combat_input::PlayCommand::Feature(query))
            .is_ok()
        {
            mailbox.item_names.pending = Some(item);
        }
        names
    }
}

impl Outbox {
    /// As if the server had named the item.
    #[cfg(all(any(test, feature = "test-support"), bevy_shell))]
    pub fn bevy_item_named(&self, definition: u32, name: &str) {
        let mut mailbox = lock(&self.0);
        mailbox
            .item_names
            .known
            .insert(definition, Some(name.to_owned()));
    }
    pub(in crate::play) fn item_name_result(
        &self,
        definition: u32,
        result: &oteryn_session::GatedCommandResult,
    ) {
        let mut mailbox = lock(&self.0);
        let names = &mut mailbox.item_names;
        if names.pending != Some(definition) {
            return;
        }
        names.pending = None;
        let name = (result.status == oteryn_session::CommandStatus::Accepted)
            .then(|| inspection::decode_reply(&result.payload).ok())
            .flatten()
            .filter(|reply| reply.status == 1)
            .and_then(|reply| {
                let [item] = <[_; 1]>::try_from(reply.items).ok()?;
                (item.definition_ref == definition && !item.name.is_empty()).then_some(item.name)
            });
        names.known.insert(definition, name);
    }
}
