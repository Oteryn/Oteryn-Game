# C17a defects found by the PostgreSQL cases

- `crates/gameplay/dispatch/src/gameplay_transport/native_combat_cast.rs:1376` requested an unregistered green effect. Expected `Cast` for qualified Haste, actual `Rejected` after staged payment at cue preflight. Fix `936fdb01f84a4046b5ca9cde26eb352109b89c26` uses the registered Canary alias. The lost-result case subsequently completed against PostgreSQL.
