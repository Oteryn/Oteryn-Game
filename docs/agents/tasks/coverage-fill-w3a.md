# Wave 3 coverage fill (w3a)

Source lane notes are historical. The regression cases need CI runs on the test-only merge and on the corresponding fix commit. Run dispatch cases once with a configured PostgreSQL route and once with `OTERYN_TEST_POSTGRES_ADMIN_URL` unset.

## ADD-0031

- `crates/gameplay/dispatch/src/gameplay_transport/resume.rs:1422` — Expected the first new-generation STEP after a lost forcefield reply to carry no tutorial notice. It carried the prior connection’s `Hint(2)`. Source fix `87d4495072a2688be44ff0d8191a97bd33d948d7`, integrated at `155972e9d`. Regression: `lost_forcefield_step_ack_resumes_without_replaying_progress_kit_or_hint`.

- `apps/client/src/play/mailbox/operations.rs:90` — Expected the client tutorial history to be empty after disconnect. The composed hole replay left its status hint visible in the ended session. Source fix `6235da46da9dcdd04c18d1be9ddcfeeea9675b6a`, integrated at `703e0de62`. Regression: `recorded_newhaven_hole_hint_follows_step_and_clears_on_disconnect`.

## ADD-0066

- **Open in source lane** `crates/gameplay/dispatch/src/gameplay_transport/connection/serve/command.rs:1325`. For a locked door outside reach with every approach blocked, Crystal 201189f8 returns “There is no way.” (`src/game/game.cpp:4219-4243` and `src/utils/tools.cpp:1449-1450`). The live dispatch test receives `08 05 78 02`, which presents “Too far away.” An exact message would require the wire to distinguish an unreachable route from an out-of-range target.

## ADD-0240

- **Open in source lane** — `apps/client/src/features/0007-chat/console.rs:423` adds Party Chat to the channel dialog for a fresh nonmember. Crystal 201189f8 `src/creatures/interactions/chat.cpp:626-635` only lists the channel for a character in a party. The wire-admitted parity case `party_channel_is_unavailable_to_a_character_without_a_party` expected the entry to be absent and observed `["Party Chat", "Loot: closed", "Server Log: closed", "NPC: closed"]`. The change requires editing the shared channel dialog owned by mechanic 0007.

## ADD-0286

- **Open in source lane** — `crates/gameplay/dispatch/src/gameplay_transport/paced_movement.rs:425`. A first east STEP from a positioned native session with its current durable lease was expected to return `Accepted/Moved`. On the pinned base, the field-step and ordinary bundle routes returned `Rejected` with `step_rejected_operation_deadline` after about five seconds. The attempted walk-into-range and lost STEP-ack replay assertions therefore could not reach name publication. The deadline is in the movement owner's path, outside ADD-0286. The earlier test drafts and reproductions are in branch history, most recently at `4cf0209ef`.

## C17d

- `crates/gameplay/dispatch/src/gameplay_transport/native_combat_cast/prepare.rs:768`. Challenge should leave an adjacent native summon without a focus override. The PostgreSQL case observed the summon forced to the caster until owner time 16,000 ms. The Challenge route now checks the native summon master link when classifying targets. Source fix commit `30cf4a11e8aa36ac48720a942a9180b7fd43708e`. Scoped to Challenge in `b1939c3aa602bffa5e433883694b24be1a444a2a`.
