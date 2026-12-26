//! How an NPC trade command entered.

#[derive(Clone, Copy)]
pub enum Mode {
    Direct,
    Packed,
    SellAll { include_equipped: bool },
}
