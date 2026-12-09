# C19b defects found during coverage

- `crates/gameplay/dispatch/src/gameplay_transport/composed_admission/first_entry.rs:232` at `cb75fecacb0fce140a1d111804f3f0ad32fe6ff5`. Expected `RefusedStaleAuthority` when no compatible starter interpretation exists. Equipment setup returned `RefusedUnavailable` before first entry could classify the stale interpretation. Fixed in `234758ecbd0276374038897fdb4a50ad15cb6fdd`.
