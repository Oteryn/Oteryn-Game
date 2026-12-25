//! Game's Prey Store v2 catalogue bindings.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PreyOffer {
    pub key: &'static str,
    pub title: &'static str,
    pub unit_price: u64,
    pub product: &'static str,
    pub unit_kind: &'static str,
    pub grant: &'static str,
    pub quantity: u16,
}

pub const PREY_OFFERS: [PreyOffer; 3] = [
    PreyOffer {
        key: "store:permanent-prey-slot",
        title: "Permanent Prey Slot",
        unit_price: 900,
        product: "oteryn.prey.permanent_slot",
        unit_kind: "PREY_PERMANENT_SLOT",
        grant: "permanent-prey-slot",
        quantity: 1,
    },
    PreyOffer {
        key: "store:prey-wildcard",
        title: "Prey Wildcard",
        unit_price: 10,
        product: "oteryn.prey.wildcard",
        unit_kind: "PREY_WILDCARD",
        grant: "prey-wildcard",
        quantity: 1,
    },
    PreyOffer {
        key: "store:prey-wildcard-pack-5",
        title: "Prey Wildcard (5)",
        unit_price: 50,
        product: "oteryn.prey.wildcard",
        unit_kind: "PREY_WILDCARD",
        grant: "prey-wildcard",
        quantity: 5,
    },
];

pub fn prey_offer(key: &str) -> Option<&'static PreyOffer> {
    PREY_OFFERS.iter().find(|offer| offer.key == key)
}
