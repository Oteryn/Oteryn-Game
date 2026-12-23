# CONTENT-REPAIR-1

```yaml
task_id: CONTENT-REPAIR-1
title: "CONTENT-REPAIR-1: content rows of the red staging -> main PostgreSQL run"
mode: IMPLEMENT
status: completed
repository: Oteryn/Oteryn-Game
base_branch: staging
branch: claude/happy-davinci-ijz3wy-ktrain
pr: pending
base_sha: e6ec9e196489c0cddf2a92d1cdd3c8f91034d5f2
migration: no
created_at: 2026-12-23
updated_at: 2026-12-23
owned_paths:
  - content/quests/**
  - content/world/**
  - tools/content-schema/world-authoring/**
  - tools/content-schema/quest-authoring/**
  - crates/gameplay/dispatch/src/gameplay_transport/**
  - docs/agents/tasks/archive/CONTENT-REPAIR-1.md
```

## Result

- 119 startup bindings that the generator listed were missing from its capture; recaptured and
  covered by a test that compares the lists with the capture.
- Three generated World pieces, two kill credits, one boat dialogue, the Pale Worm levers and the
  Tired Tree text are repaired.
- About 166 of the 231 content rows have a repair. They were not run here: by owner decision the
  staging -> main PostgreSQL run is their proof.

## Open

- About 49 rows without an explanation; they need the logs of that run.
- `qready2_claims`: the repair of its fixture waits for a hosted log, because the receipts pin
  the file.
