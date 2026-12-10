//! Admitted dispatch and PostgreSQL fixtures for the native client.
//! The S-series cases send through the public client runtime and check projected client state.
#[path = "client_e2e/browse_field.rs"]
mod browse_field;
#[path = "client_e2e/daily_boost.rs"]
mod daily_boost;
#[path = "client_e2e/depot_search.rs"]
mod depot_search;
#[path = "client_e2e/hireling.rs"]
mod hireling;
#[path = "client_e2e/hotkey_equip.rs"]
mod hotkey_equip;
#[path = "client_e2e/item_forge.rs"]
mod item_forge;
#[path = "client_e2e/s01.rs"]
mod s01;
#[path = "client_e2e/s02.rs"]
mod s02;
#[path = "client_e2e/s03.rs"]
mod s03;
#[path = "client_e2e/s04a.rs"]
mod s04a;
#[path = "client_e2e/s04b.rs"]
mod s04b;
#[path = "client_e2e/s04c.rs"]
mod s04c;
#[path = "client_e2e/s05.rs"]
mod s05;
#[path = "client_e2e/s06.rs"]
mod s06;
#[path = "client_e2e/s07.rs"]
mod s07;
#[path = "client_e2e/s08.rs"]
mod s08;
#[path = "client_e2e/s09.rs"]
mod s09;
#[path = "client_e2e/s10.rs"]
mod s10;
#[path = "client_e2e/s11.rs"]
mod s11;
#[path = "client_e2e/s12.rs"]
mod s12;
#[path = "client_e2e/s13a.rs"]
mod s13a;
#[path = "client_e2e/s13c.rs"]
mod s13c;
#[path = "client_e2e/s14a.rs"]
mod s14a;
#[path = "client_e2e/s18.rs"]
mod s18;
#[path = "client_e2e/s19.rs"]
mod s19;
#[path = "client_e2e/store.rs"]
mod store;
#[path = "client_e2e/support.rs"]
mod support;

use super::TestResult;
