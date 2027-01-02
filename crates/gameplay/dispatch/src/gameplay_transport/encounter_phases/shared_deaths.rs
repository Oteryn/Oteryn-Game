//! The shared encounter registry counts canonical native deaths for two independent windows.
#[cfg(test)]
use super::*;
#[cfg(test)]
#[allow(unused_imports)]
use crate::foundation::CharacterId;
#[cfg(test)]
#[allow(unused_imports)]
use std::collections::BTreeMap;

#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_dispatch_core::gameplay_transport::encounter_phases::shared_deaths::{
    Counter, has_share,
};

#[cfg(test)]
#[path = "shared_deaths_tests.rs"]
mod tests;
