# Channel lane and durability holder

1. The Channel lane is never held across SQL or a holder wait.
   Item and player inspection capture a spell-lane predecessor in
   `InspectionRead::begin`. Equipped lookup and metadata reads run outside
   the lane. Publication rechecks the predecessor, target and item fence.
   `step_with_field_ingress` captures the source step and actor facts.
   Source-tile reads and initial player-field staging run with the guards
   released. The owner re-proves the lane predecessor, actor, session,
   scope generation and position before translating. The receipt marker
   fences publication through COMMIT and retains the exact attempt on
   cancellation. `paced_movement` emits a closed event for each rejection.

2. Every holder waiter gets one FIFO ticket, including the kept-logout
   handoff. `AdmissionRetryBudget::retries_unavailable` and
   `finish_kept_logout` use the root's existing holder queue. The owner
   keeps its place across wakeups and related passes until completion,
   cancellation or deadline. At capacity, a new waiter refuses promptly.
   A kept logout retries the fenced session read before terminal release.

3. Every HolderBusy is retryable from the foreground loop with a bound.
   House `effects` invokes a required `spatial` refresh after dispatch.
   Appearance observation retries the refresh within one deadline, leaving
   the command and any emitted frames out of the retry. Periodic refreshes
   keep their opportunistic behavior. SQL retains its own deadline error.

Verify the House ACL lock conflict, kept-logout contention, field-step
fence after a detached read, overlapping carried and equipped inspection,
and the closed movement rejection schema.
