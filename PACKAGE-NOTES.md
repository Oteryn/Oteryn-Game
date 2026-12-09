# Fix package

Base `5d3d301f9c8036bb981e48b2cb075c38b4fa9f8d` from `origin/staging`.

## f-c04

- Kept `crates/session/src/session_exchange.rs`. Decode the existing negotiated spell-refusal payload so a refusal completes the indexed spell exchange. `indexed_cast_releases_the_exchange_and_reconnect_preserves_the_countdown` failed with `ActorSpell(Malformed)` with the decoder change removed.
- Open in [BUGS.md](BUGS.md). The server still omits protection-zone detail from indexed cast refusals.
- Verification. The indexed cast replay and all 360 session library tests passed. `cargo check --all-targets` passed for `oteryn-session`, `oteryn-client-runtime`, and `oteryn-gameplay-dispatch`.
- All 5 local PostgreSQL cases passed. The premium cast returns `Rejected` on the wire when the projection is missing. A current projection with `value: false`, supplied through the native access-owner test port, returns `NotAvailable`. Both paths preserve resources. The fixture qualifies the world-item room to reach the existing soul gate and seeds the already-admitted premium state before the strike snapshot.
- The first C04 push followed a zero-test run after the fixture changed partitions. The PostgreSQL count above comes from the rerun with all five completion markers.

## f-c05

- Kept `crates/gameplay/spell/src/spell/find_person_execution.rs`. Normalize both floor conventions before locating another player. The PostgreSQL case `exiva_reports_distance_and_floor_boundaries_and_withholds_protected_locations` reproduced “below you” before the fix and passed with “above you” after it.
- All-targets check passed for client, spell, and dispatch. All 6 PostgreSQL cases, 2 client replays, and 3 existing Find Person tests passed.

## f-c06

- Kept `crates/gameplay/dispatch/src/gameplay_transport/ordinary_combat.rs`. Allow Intense Healing rune 3152 to resolve an explicit caster target so the normal healing and access checks apply. `healing_rune_restores_health_once_and_fences_the_old_controller` returned `TargetIllegal` before the fix and `Committed` afterward, with the exact heal and charge assertions passing.
- All-targets check passed for client and dispatch. All 7 PostgreSQL cases, 1 client replay, and 19 existing ordinary combat tests passed.
