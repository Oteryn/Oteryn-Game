//! Bounded authenticated wait leases, scoped to the actual runtime owner.
#[cfg(test)]
#[allow(unused_imports)]
use super::connection::AdmissionRefusal;
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_protocol_oteryn::admission_queue::MAX_QUEUE_POSITION;

#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::admission_queue::AdmissionWaitQueue;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests;
