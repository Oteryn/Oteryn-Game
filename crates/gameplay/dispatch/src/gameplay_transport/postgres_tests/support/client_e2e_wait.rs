//! The shared client e2e waits, mounted once for every PostgreSQL case
//! (clippy::duplicate_mod rejects one `#[path]` mount per case).

include!("../client_e2e/client_wait.rs");
