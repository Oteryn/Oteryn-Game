# Wave 3 coverage fill

## M10

- **NOT FIXED** `crates/gameplay/dispatch/src/gameplay_transport/paced_movement/special_movement.rs:948`. Crystal 201189f8 `data/items/items.xml:4473-4491,77102-77110` and `src/game/game.cpp:3079,3144,13035` specify the recurring trap transforms. After a PostgreSQL-backed STEP closed blade 2145 to 2146, it was expected to reopen to 2145 at 10,000,000 µs. Advancing the movement owner to that deadline left 2146 closed. The routed transform arms no decay. Full recurring parity requires changing the quest movement timer in `crates/gameplay/world/src/map/facts/quest_callbacks.rs:1281`, whose expiration is one-shot and also owns other mechanics' timed items. The failing regression is preserved in commit `28a4f7212ed8dd57b25f03daf88429b59c880279` as `m10_traps_timed_blades_and_spikes_cycle_at_crystal_deadlines`. The run stopped at the first deadline, before the next blade transition and the spike deadlines.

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
