# CRV-1

```yaml
task_id: CRV-1
title: "CRV-1 group 1: client session, combat, dialog and refused-logout findings"
mode: IMPLEMENT
status: completed
repository: Oteryn/Oteryn-Game
base_branch: staging
branch: claude/happy-davinci-ijz3wy-crvg1
pr: null
base_sha: 1103e40832b0f1dd0cbc198c9fb0ee639da2520d
migration: no
created_at: 2026-12-22
updated_at: 2026-12-22
owned_paths:
  - crates/session/src/**
  - crates/client-runtime/src/**
  - crates/client-ui/src/**
  - apps/client/src/**
  - apps/client/tests/**
  - docs/agents/tasks/archive/CRV-1.md
```

## Result

- An actor with an item look no longer ends the session of a client that has no item dictionary:
  the look is accepted and the actor is drawn as the marker. With a dictionary an unknown item is
  still refused, and so is a zero reference.
- An accepted attack waits until its target is announced, the combat state moves on, the target
  leaves the view or five seconds pass. None of these ends the session.
- A `busy` reply to Use is a refusal. It has no Use receipt, so none is decoded.
- After an answer to a server dialog is not accepted, the client asks for the dialog again at once
  and keeps, replaces or closes it, so an expired bed dialog no longer holds the player.
- A refused logout releases every request it dropped: the waiting flags of the features outside the
  exchange registry, the dropped chat lines, the death queries and the house list. A coin market
  order keeps its operation, because it may have committed.

## Open gaps

- `docs/contracts/protocol-oteryn/v1/registry/capabilities/0025-appearance-v1.json` still asks for an
  exact item dictionary; no client-side source binds item references to pixels
  (`apps/client/ITEM_PRESENTATION.md`), so such an actor keeps the marker.
- Data that a refused logout clears without need (section 3 of the finding) is unchanged.
- PR 2 of the refused-logout finding, one owner for the legacy requests, is not started.

## Validation

Builds ran on the owner's PC from the pushed branch, one at a time.

- Red on the base code plus tests (`cc1bc2ea6e`, `b8adfd018d`): 3 session and 12 client tests failed;
  the corrected quest and house rows failed too.
- `cargo test -p oteryn-session -p oteryn-client-runtime -p oteryn-client-ui` and
  `cargo test -p oteryn-client` (all targets) at `41a65fa3cd`: no failures; session lib 392 passed.
  Later commits change only a test file of `apps/client`.
- `cargo test -p oteryn-client --features bevy-shell --lib` at `efe2619960`: 4401 passed, 1 failed,
  2 ignored. The failure is `proficiency_projected_notice_retires_after_options_refused_logout`.
  It is not caused by this change: alone, it and its `marker_failure` twin pass 5 of 5 on the branch
  and on the base; run in parallel, exactly one of the two fails in 4 of 4 runs on both.
- Clippy with `-D warnings` on all targets of the four crates passes, for `oteryn-client` with and
  without `bevy-shell`.
- `cargo fmt --all --check`, the architecture check, `tools/contracts/registry_fragments.py` and
  `tools/agents/validate_governance.py` pass.

## Review and merge

An independent review of `3627d9fc2e` found no P0 or P1 and six P2/P3, which go to the grouped P2/P3 PR.
Merge: squash merge into `staging`.
