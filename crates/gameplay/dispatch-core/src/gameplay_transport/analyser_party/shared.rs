//! Core part of `gameplay_transport::analyser_party::shared`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::Totals;
use crate::content::item_ref::ItemDefinitionIndex;
use crate::foundation::ExactActorRef;
use crate::foundation::GameSessionId;
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Boundary {
    pub party: [u8; 16],
    pub interval: u64,
    pub membership_order: u64,
}

impl Boundary {
    pub(in crate::gameplay_transport) fn same_membership(self, other: Self) -> bool {
        self.party == other.party && self.membership_order == other.membership_order
    }
}

#[derive(Clone, Copy)]
pub struct LocalMember {
    pub actor: ExactActorRef,
    pub session: GameSessionId,
    pub boundary: Boundary,
}

pub type Measurement = (Totals, Option<Arc<ItemDefinitionIndex>>);
