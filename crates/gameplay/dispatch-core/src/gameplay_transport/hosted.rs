//! The owners of one admission together with what a feature asks the dispatch for.
use super::AdmissionOwners;
use super::imbuement_clock::ImbuementAvailability;
use super::item_ref_admission::LiveWeightOwner;
use super::spell_premium_coordinator::SpellPremiumCoordinator;
use crate::foundation::GameSessionId;

/// A feature reads the owners through this value and asks `host` for the rest. Both are the
/// same composed admission.
pub struct Hosted<'o, 'a, 'f, 's, H> {
    pub owners: &'o AdmissionOwners<'a, 'f, 's>,
    pub host: &'o H,
}

impl<'a, 'f, 's, H> std::ops::Deref for Hosted<'_, 'a, 'f, 's, H> {
    type Target = AdmissionOwners<'a, 'f, 's>;

    fn deref(&self) -> &Self::Target {
        self.owners
    }
}

/// The timed imbuements that the live weights read.
pub trait ImbuementHost {
    fn imbuement_availability(&self, session: Option<GameSessionId>) -> ImbuementAvailability;
}

impl<'a, H: ImbuementHost> LiveWeightOwner<'a> for Hosted<'_, 'a, '_, '_, H> {
    fn live_premium(&self) -> Option<&'a SpellPremiumCoordinator> {
        self.owners.premium_coordinator
    }

    fn live_imbuements(&self, session: Option<GameSessionId>) -> ImbuementAvailability {
        self.host.imbuement_availability(session)
    }
}
