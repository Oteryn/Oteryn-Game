//! The client e2e combat wait helper, mounted once for every PostgreSQL case
//! (clippy::duplicate_mod rejects one `#[path]` mount per case).

include!("../client_e2e/combat_wait.rs");
