# Core test coverage

- Base SHA: `bde1d5c5f6d22531482dc2eaa6ad156f3fe912a4`
- PostgreSQL: **on** (authenticated preflight and test admin URL exported)
- Toolchain: retained Cloud Rust `1.100.0` with `cargo-llvm-cov 0.9.4`
- Coverage command wall time: **00:07:15**
- Line coverage: **87.31%** (65,212/74,690 lines)
- Function coverage: **66.02%** (9,242/13,999 functions)
- Failed tests: **1**

The test command used `--no-fail-fast`. After its nonzero exit, LCOV was exported from the collected profiles with `cargo llvm-cov --no-run`.

Counts come from the scoped LCOV Rust source records. Function totals and file counts include every reported function in those files.

## Packages

| Package | Line coverage | Function coverage | Covered / total functions |
| --- | ---: | ---: | ---: |
| `oteryn-protocol-oteryn` | 91.10% | 69.79% | 4,992/7,153 |
| `oteryn-session` | 89.74% | 68.99% | 1,159/1,680 |
| `oteryn-session-tcp` | 31.17% | 29.73% | 11/37 |
| `oteryn-identity` | 88.74% | 95.56% | 43/45 |
| `oteryn-platform-client` | 76.41% | 45.90% | 308/671 |
| `oteryn-platform-contracts` | 100.00% | 30.30% | 10/33 |
| `oteryn-foundation` | 57.87% | 54.74% | 75/137 |
| `oteryn-world-bundle` | 39.52% | 24.62% | 96/390 |
| `oteryn-admin-agent` | 79.54% | 62.07% | 1,044/1,682 |
| `oteryn-admin-contracts` | 91.17% | 70.77% | 995/1,406 |
| `oteryn-diagnostics` | 39.36% | 19.81% | 21/106 |
| `oteryn-error-codes` | 89.93% | 72.46% | 242/334 |
| `oteryn-task-supervisor` | 93.51% | 87.29% | 206/236 |
| `oteryn-ntp-clock` | 100.00% | 100.00% | 6/6 |
| `oteryn-simulation-determinism` | 78.63% | 40.96% | 34/83 |

Work in progress. The per-file results and uncovered function list are pending.

## Failed tests

- `tests::postgres::adm_g18_migrations::postgres_adm_g18_migrations_through_signed_agent_caller` — No panic line was recorded. The test returned `Error: "AdmTargetUnavailable"`.
