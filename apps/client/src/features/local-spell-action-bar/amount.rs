//! Counts carried entries the server shows; unopened storage is never inferred.
use crate::play::mailbox::Mailbox;
pub(super) fn visible_count(mailbox: &Mailbox, definition: u32) -> Option<u64> {
    visible_subtype_count(mailbox, definition, None)
}
pub(super) fn visible_subtype_count(
    mailbox: &Mailbox,
    definition: u32,
    sub_type: Option<u32>,
) -> Option<u64> {
    mailbox.inventory.inventory.as_ref()?;
    Some(
        super::item_actions::carried_items(mailbox)
            .iter()
            .filter(|item| {
                item.item_definition_ref.get() == definition
                    && sub_type.is_none_or(|value| item.sub_type == value)
            })
            .map(|item| u64::from(item.count.get()))
            .sum(),
    )
}
