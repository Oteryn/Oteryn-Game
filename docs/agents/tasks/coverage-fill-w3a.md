# Wave 3 coverage fill (w3a)

Source lane notes are historical. The regression cases need CI runs on the test-only merge and on the corresponding fix commit. Run dispatch cases once with a configured PostgreSQL route and once with `OTERYN_TEST_POSTGRES_ADMIN_URL` unset.

## ADD-0031

- `crates/gameplay/dispatch/src/gameplay_transport/resume.rs:1422` — Expected the first new-generation STEP after a lost forcefield reply to carry no tutorial notice. It carried the prior connection’s `Hint(2)`. Source fix `87d4495072a2688be44ff0d8191a97bd33d948d7`, integrated at `155972e9d`. Regression: `lost_forcefield_step_ack_resumes_without_replaying_progress_kit_or_hint`.

- `apps/client/src/play/mailbox/operations.rs:90` — Expected the client tutorial history to be empty after disconnect. The composed hole replay left its status hint visible in the ended session. Source fix `6235da46da9dcdd04c18d1be9ddcfeeea9675b6a`, integrated at `703e0de62`. Regression: `recorded_newhaven_hole_hint_follows_step_and_clears_on_disconnect`.

## ADD-0066

- **Open in source lane** `crates/gameplay/dispatch/src/gameplay_transport/connection/serve/command.rs:1325`. For a locked door outside reach with every approach blocked, Crystal 201189f8 returns “There is no way.” (`src/game/game.cpp:4219-4243` and `src/utils/tools.cpp:1449-1450`). The live dispatch test receives `08 05 78 02`, which presents “Too far away.” An exact message would require the wire to distinguish an unreachable route from an out-of-range target.
