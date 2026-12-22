# CRV-5

```yaml
task_id: CRV-5
title: "CRV-5: client review fixes, window positions, Options OK, Containers widget, quick login"
mode: IMPLEMENT
status: completed
repository: Oteryn/Oteryn-Game
base_branch: staging
branch: claude/happy-davinci-ijz3wy-crvg5
pr: null
base_sha: 026b90359ff5a94c6b2f083895c20b235a30f59a
migration: no
created_at: 2026-12-22
updated_at: 2026-12-22
owned_paths:
  - apps/client/src/bevy_shell/window_drag.rs
  - apps/client/src/bevy_shell/window_drag/tests.rs
  - apps/client/src/bevy_shell/owner/options_draft.rs
  - apps/client/src/bevy_shell/game_ui/hud_panes.rs
  - apps/client/src/bevy_shell/game_ui/hud_panes_tests.rs
  - apps/client/src/bevy_shell/game_ui/options/frame_tests.rs
  - apps/client/src/features/local-reference-preferences/settings_actions.rs
  - apps/client/src/native_entry/authorize.rs
  - apps/client/src/device_login/attempt.rs
  - apps/client/src/device_login/tests.rs
  - docs/agents/tasks/archive/CRV-5.md
```

## Result

- A window keeps its saved position across a game window resize, login or channel change.
- Options OK closes after a graphics engine change or a new impact record.
- A closed Containers widget opens again for a container, a corpse or the Inventory button.
- Quick login enters the last World and Channel; if they or the character are gone, the normal
  choosers appear without a second sign-in. A file saved before this change has no World, so the
  topology chooser appears once, as before.

## Open gaps

- P3 backlog: a reveal marks the dock layout changed even when Containers is already open, so each
  opened container or corpse costs one layout write.
- No test covers a saved closed Containers flag staying closed across a login.

## Validation

- Red run (tests only, `32dbbdd38e`): 5 of the new cases failed, the option-off case passed.
- Focused run (`696dece260`): 549 passed, 1 failed (`close_flushes_unsettled_dock`: the new code
  marked the dock layout changed every frame); repaired (`37d892708e`), `hud_panes` cases rerun: 32 passed, 0 failed.
- `cargo fmt --all --check`: pass
- Full crate tests, Clippy and the architecture check: not run here; the lead runs them on the
  merged branches.

## Review and merge

No PR from this branch; review and merge are with the lead.
