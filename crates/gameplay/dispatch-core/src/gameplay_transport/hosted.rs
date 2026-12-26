//! The owners of one admission together with what a feature asks the dispatch for.
use super::AdmissionOwners;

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
