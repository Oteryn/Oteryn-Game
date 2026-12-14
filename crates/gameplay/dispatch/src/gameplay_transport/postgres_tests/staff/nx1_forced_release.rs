//! A signed kick is a saved terminal release, never ordinary reconnect grace.
use super::*;
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::GameSessionState;
use crate::gameplay_transport::connection::GraceExpiryResult;

use super::super::staff_fixtures::authorized_kick;

include!("nx1_forced_release/active.rs");
include!("nx1_forced_release/activity.rs");
include!("nx1_forced_release/lost.rs");
include!("nx1_forced_release/lost_activity.rs");
