# W09

- **NOT FIXED** — `crates/protocol-oteryn/capabilities/0381-potion-durations-v1.json:10`. The requested replay expects an unsolicited potion-duration update after the use result. Capability 381 declares no state domain, and `crates/gameplay/dispatch/src/gameplay_transport/connection/routing/potion_durations.rs:18` supplies durations only in reply to command 662. Supporting an unsolicited update would require a protocol or wire change.
