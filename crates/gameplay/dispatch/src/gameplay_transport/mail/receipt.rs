//! What the ingress of a session keeps to recover a mail command.
pub(in crate::gameplay_transport) enum Receipt {
    Post { item: [u8; 16], mailbox: u64 },
    Text(crate::durability::item_text::FrozenItemTextWriteBinding),
}
