# CGAPS-1

```yaml
task_id: CGAPS-1
title: "CGAPS-1: close the remaining native client gaps"
mode: IMPLEMENT
status: completed
repository: Oteryn/Oteryn-Game
base_branch: staging
branch: claude/happy-davinci-ijz3wy-cgaps
pr: 4128
base_sha: f807b679a4a6cdae64dd37fcef5c09265601fc8d
migration: no
created_at: 2026-12-21
updated_at: 2026-12-21
owned_paths:
  - crates/client-ui/**
  - crates/client-runtime/**
  - crates/session/**
  - apps/client/**
  - tools/architecture-check/client-unsupported-baseline.d/** (stale entries removed)
  - docs/agents/tasks/archive/CGAPS-1.md
```

## Result

- 656 rooms, guest speakers and guest speech; 657 activity history; 758 marker; 629 purchase line.
- 575: `Session` reports the notice category, and a Team Finder notice reads the open list again.
- 670 and 671 already worked; 671 gained a test through the client path.
- CTEST-13: seven new tests in `apps/client/src/features/0011-world-interaction/tests/world_use_outcomes.rs`;
  the other eight rows already had one in `apps/client/tests/`.
- 22 registrations became supported; 149 and 656 stay unsupported with their reason.

## Open gaps

- 656 invite and exclude need a character id the server never sends for a non-member. A request by
  name needs a protocol and server change; the Server line was asked for it.
- P3 backlog: when a guest joins that same guild but the server refuses the guild query that
  follows, the guest tab closes and its draft is discarded with the notice.
- P3 backlog: a character with more than 400 open guild chat invitations sees the first 400 as the
  whole list; no real character gets that many, so no further paging was added.

## Validation

- `cargo fmt --all --check`: pass
- `python3 tools/contracts/registry_fragments.py`: pass
- `cargo run --locked -p oteryn-architecture-check -- workspace .`: pass
- `cargo clippy --locked -p <four client crates> --all-targets --quiet -- -D warnings`: pass
- `cargo clippy --locked -p oteryn-client --features bevy-shell --all-targets --quiet -- -D warnings`: pass
- `cargo test --locked -p <four client crates> --quiet`: pass
- `cargo test --locked -p oteryn-client --features bevy-shell --lib --quiet`: pass
- `cargo build --locked -p <four client crates> --quiet`: pass
- `python3 tools/agents/validate_governance.py`: pass
- `python3 -m unittest discover -s tools/agents/tests`: 4 failures and 1 error, all in `test_gpo0_*`,
  about `docs/contracts/admin-control/v1`, which this task does not change.
- PostgreSQL cases: not run, no database in the container; no SQL changed.

## Review and merge

Self-review done; the Codex review is with the coordinator. Merge: squash merge of #4128.
