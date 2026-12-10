//! CLIENT-E2E-1 uses protocol-oteryn at the native client's wire boundary. The app and UI
//! remain outside the production server dependency graph. Native-session cases drive the
//! client runtime on a live dispatch connection and apply results to player-facing state.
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
#[path = "client_e2e/m01.rs"]
mod m01;
#[path = "client_e2e/m02.rs"]
mod m02;
#[path = "client_e2e/m03.rs"]
mod m03;
#[path = "client_e2e/m05.rs"]
mod m05;
#[path = "client_e2e/m06.rs"]
mod m06;
#[path = "client_e2e/m07.rs"]
mod m07;
#[path = "client_e2e/m08.rs"]
mod m08;
#[path = "client_e2e/m09.rs"]
mod m09;
#[path = "client_e2e/m10.rs"]
mod m10;
#[path = "client_e2e/m11a.rs"]
mod m11a;
#[path = "client_e2e/m11b.rs"]
mod m11b;
#[path = "client_e2e/p01.rs"]
mod p01;
#[path = "client_e2e/p02.rs"]
mod p02;
#[path = "client_e2e/p03.rs"]
mod p03;
#[path = "client_e2e/p04.rs"]
mod p04;
#[path = "client_e2e/p05.rs"]
mod p05;
#[path = "client_e2e/p06.rs"]
mod p06;
#[path = "client_e2e/p07.rs"]
mod p07;
#[path = "client_e2e/p09.rs"]
mod p09;
#[path = "client_e2e/p10.rs"]
mod p10;
#[path = "client_e2e/p11.rs"]
mod p11;
#[path = "client_e2e/p12a.rs"]
mod p12a;
#[path = "client_e2e/p12b.rs"]
mod p12b;
#[path = "client_e2e/p12c.rs"]
mod p12c;
#[path = "client_e2e/p13.rs"]
mod p13;
#[path = "client_e2e/p14.rs"]
mod p14;
#[path = "client_e2e/p15.rs"]
mod p15;
#[path = "client_e2e/p16.rs"]
mod p16;
#[path = "client_e2e/p17.rs"]
mod p17;
#[path = "client_e2e/p18.rs"]
mod p18;
#[path = "client_e2e/p19.rs"]
mod p19;
#[path = "client_e2e/p21.rs"]
mod p21;
#[path = "client_e2e/p22a.rs"]
mod p22a;
#[path = "client_e2e/p22b.rs"]
mod p22b;
#[path = "client_e2e/p22c.rs"]
mod p22c;
#[path = "client_e2e/store.rs"]
mod store;
#[path = "client_e2e/support.rs"]
mod support;

use super::TestResult;
