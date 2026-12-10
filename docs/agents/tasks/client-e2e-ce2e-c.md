# Client E2E ce2e-c

Base `6b1ab3d8ea7fcce052221075f289ea1d6731a564`. The fixture establishes the
PostgreSQL controller and acknowledges bootstrap. The native client session
consumes dispatch's actual join snapshot and later gameplay frames. Each
new test is mounted under its existing PostgreSQL fixture's shard.

| Mechanic | Status | Evidence |
| --- | --- | --- |
| c04 | Covered, unverified, needs CI | `f_c04_native_cast::c04::client_e2e_c04_heals_and_shows_cooldown_without_paying_twice`. Exura updates client health and mana. A repeated cast shows cooldown feedback and leaves one paid receipt. |
| c05 | Covered, unverified, needs CI | `f_c05_find_person::c05::client_e2e_c05_exiva_shows_private_location_and_refuses_while_cooling_down`. Exiva produces the player's private location event and charges mana once. The cooldown refusal reveals no location. |
| c06 | Covered, unverified, needs CI | `f_c06_conjure::c06::client_e2e_c06_conjures_one_rune_and_refuses_a_second_cast`. Client inventory and vitals show one conjure. The cooldown refusal preserves the minted rune and the single durable receipt. |

Run the exact test names in the dispatch PG harness with its PostgreSQL route
configured, then again with `OTERYN_TEST_POSTGRES_ADMIN_URL` unset. Run
`bundle_gates_tests` and the dispatch Clippy test check in CI. Cloud is
restricted to non-dispatch compilation and source checks.
