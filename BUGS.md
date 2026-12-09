# W15b bugs

- `crates/gameplay/dispatch/src/gameplay_transport/composed_admission/objects.rs:439` — With an open trade and room in the backpack, expected `Rejected` with zero mints. Actual `Committed`. Fix `0a98226fae1908aea32e46e866093ca17cb243da` checks the open trade before dispatching the mint.
