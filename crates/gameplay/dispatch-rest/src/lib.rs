//! Store catalogue, purchase, delivery and receipt dispatch.

use oteryn_gameplay_content::content;
use oteryn_gameplay_dispatch_core::capabilities;
use oteryn_gameplay_domain::domain;
use oteryn_gameplay_durability::durability;
use oteryn_gameplay_entities as foundation;
use oteryn_gameplay_native_admission_source as native_admission_source;

#[path = "gameplay_transport/store.rs"]
pub mod store;
