# Client E2E coverage for E and I mechanics

Base commit `6b1ab3d8ea7fcce052221075f289ea1d6731a564`. The mechanic definitions are in [the Crystal re-audit](../../architecture/reviews/OTERYN_GAME_CRYSTAL_REAUDIT_2026-10-28.md#b-mechanic-by-mechanic).

The owner directed Codex Cloud to leave dispatch compilation and PostgreSQL validation to CI. Coverage in this record means a case was authored. Dispatch compilation, PostgreSQL results and the route-less run remain unverified until CI executes them.

| Mechanic | Status | Evidence |
| --- | --- | --- |
| I18a | Covered, needs CI | `client_e2e_i18a_browse_walks_to_tile_and_refuses_other_floor` opens the distant tile, checks the live view, refuses another floor and checks unchanged custody. |
| I18b | Covered, needs CI | `client_e2e_i18b_ground_round_trip_and_locked_window_refusal` checks the locked destination refusal and both directions of the real item move against the live view, ground row, backpack row and move receipts. |
| I18c | Covered, needs CI | `client_e2e_i18c_ground_bag_up_keeps_window_and_root_up_refuses` checks both field windows, refuses Up at the root, and checks the ground bag row and unchanged receipt count. |

CI should run the named cases with a PostgreSQL admin route and again with `OTERYN_TEST_POSTGRES_ADMIN_URL` unset, plus `bundle_gates_tests`. Re-run the five `browse_field_postgres_*` cases because the three client cases share their PostgreSQL setup.
