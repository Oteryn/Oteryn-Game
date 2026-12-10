# Wave 3 coverage fill

## M10

- The original M10 lane reported that a PG-backed STEP closed blade 2145 to 2146, but advancing the owner by 10,000,000 µs left it closed. The failure was recorded in `28a4f7212ed8dd57b25f03daf88429b59c880279`. The w3c regression covers two transitions at each deadline for 2145/2146, 2147/2148 and 44529/44530. The fix arms and re-arms a revision-fenced base item timer on each transform. The w3c red and green runs require CI.

## P03 Prey

- **NOT FIXED — paid reroll cannot resume after loss of the commit acknowledgement.** `crates/gameplay/dispatch/src/gameplay_transport/connection/routing/prey.rs:13` routes the command without registering an owner for its pending receipt, and `crates/gameplay/dispatch/src/gameplay_transport/prey.rs:144` returns unavailable on the unknown commit outcome. Expected the valid replacement connection to replay the original paid-reroll reply and preserve slot 2 at 7,140 hunting seconds. PostgreSQL contained the paid receipt at level × 200 and control loss was recorded. Actual result was `replacement transport admission: ResumeUnavailable`. Recovery checks the pending command in `crates/gameplay/dispatch/src/gameplay_transport/resume.rs:747`. Fixing the handoff requires a Prey receipt binding and recovery in the shared Item Use receipt files, which is outside the permitted production fix scope for this task. Reproducer: `paid_prey_reroll_with_lost_commit_ack_replays_once_and_preserves_other_slots_time`.

## P08 coverage findings

- **Nonretryable shaping refusal leaves an obsolete draft.** Submit reshape choice 2
  and apply the recorded one-byte modification refusal payloads for StaleRevision
  (`05`) and NoOffer (`0f`) to independent panels. Expected the choice values
  `[2, 0]`: retain the draft for retry after revision refresh and clear it when
  the offer is gone. Actual `[2, 2]`: both responses invalidate the revision
  and schedule a refresh, but the nonretryable response retains the choice.
  `crates/client-ui/src/features/0195-weapon-proficiency/protocol.rs:308-324`.
  Fixed by `5b903f27b7a90b9f7e45e9728b5fbc6c7e2241e2`.

The w3c replay asserted `[2, 0]` and failed with `[2, 2]` on the coverage merge before the standalone fix.

## P15 bugs

- apps/client/src/features/0054-training/view.rs:26 — Expected Stop to be unavailable after reconnect reports a settled run with zero charges. The form still offered Stop. Fix commit: `9697a0b692831f694c403cffb9cb382f470ba1aa`.
