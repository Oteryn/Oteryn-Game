# CGAPS-2

```yaml
task_id: CGAPS-2
title: "CGAPS-2: guild actions by name in the native client, two flaky client tests"
mode: IMPLEMENT
status: completed
repository: Oteryn/Oteryn-Game
base_branch: staging
branch: claude/happy-davinci-ijz3wy-cgaps
pr: pending
base_sha: 1103e40832b0f1dd0cbc198c9fb0ee639da2520d
migration: no
created_at: 2026-12-22
updated_at: 2026-12-22
owned_paths:
  - crates/client-ui/**
  - crates/client-runtime/**
  - crates/session/**
  - apps/client/**
  - tools/architecture-check/client-unsupported-baseline.d/** (stale entries removed)
  - docs/agents/tasks/archive/CGAPS-2.md
```

## Result

- 801: the guild window takes back an invitation and invites or excludes a guild chat guest by
  character name. The server part is #4132.
- 656 and 801 are now supported registrations; their two baseline entries are removed.
- The client log unlocks its lock file explicitly. A child process that is being spawned holds a
  copy of the handle, so closing alone could leave the file locked and drop a log line.
- `proficiency_projected_notice_retires_after_options_*`: the two parallel tests no longer share
  character names; forgetting a character retires its notices in the whole process.

## Open gaps

- The server gives one answer for a missing rank and for a name it cannot use, so the client
  cannot tell them apart in its message.

## Validation

Code head 4e89aed9e00d2cb622c8a953bddcb7c237a9e289; the commit after it changes only this record.

- `cargo fmt --all --check`: pass
- `python3 tools/contracts/registry_fragments.py`: pass
- `python3 tools/agents/validate_governance.py`: pass
- `cargo run --locked -p oteryn-architecture-check -- workspace .`: pass
- `cargo clippy --locked -p <four client crates> --all-targets --quiet -- -D warnings`: pass
- `cargo clippy --locked -p oteryn-client --features bevy-shell --all-targets --quiet -- -D warnings`: pass
- `cargo build --locked -p <four client crates> --quiet`: pass
- `cargo test --locked -p <four client crates> --quiet`: pass
- `cargo test --locked -p oteryn-client --features bevy-shell --lib --quiet`: pass three times in a
  row, 4392 passed and 2 ignored each time
- The causes of the two flaky tests were found by reading the code; the failures were not
  reproduced on demand.
- PostgreSQL cases and the Windows build: not run; no SQL changed.

## Review and merge

Self-review done; the independent review and the merge are with the coordinator.
