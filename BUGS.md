# S09

- `crates/gameplay/dispatch/src/gameplay_transport/connection/serve/inbound.rs:272` — Expected idle logout to return `Busy` while the durability holder was checked out, keep the session active, and retry with the original warning and deadline. The probe timed out after two seconds and the peer received `unexpected end of file`. Fix commit `b791a160b8ef1335f45a0b7d42ec357673e285df` defers idle release when the durability holder is busy.
