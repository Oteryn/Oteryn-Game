# P04 Task Board

- `crates/gameplay/dispatch/src/gameplay_transport/task_board.rs:311` and `crates/gameplay/dispatch/src/gameplay_transport/use_receipt_recovery.rs:92` — Losing the pending ingress entry after the talisman fee read began produced command status `Accepted` with refusal 4. Expected `Rejected` with an empty payload and no durable receipt. The live Task Board commands were missing the original-wire context that makes binding failure observable. Fix verification pending.
