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
  - apps/client/src/bevy_shell/game_ui/hud_panes.rs
  - apps/client/src/bevy_shell/game_ui/hud_panes_tests.rs
  - apps/client/src/bevy_shell/game_ui/options/frame_tests.rs
  - apps/client/src/bevy_shell/owner.rs
  - apps/client/src/bevy_shell/owner/device_sign_out.rs
  - apps/client/src/bevy_shell/owner/options_draft.rs
  - apps/client/src/bevy_shell/owner/selection_return_tests.rs
  - apps/client/src/bevy_shell/owner/web_link.rs
  - apps/client/src/bevy_shell/selection.rs
  - apps/client/src/bevy_shell/selection/bridge.rs
  - apps/client/src/bevy_shell/selection/picker_lifecycle_tests.rs
  - apps/client/src/bevy_shell/ui/toolbar/grid.rs
  - apps/client/src/bevy_shell/ui/toolbar/manager.rs
  - apps/client/src/bevy_shell/ui/toolbar/manager_tests.rs
  - apps/client/src/bevy_shell/window_drag.rs
  - apps/client/src/bevy_shell/window_drag/tests.rs
  - apps/client/src/device_login.rs
  - apps/client/src/device_login/attempt.rs
  - apps/client/src/device_login/tests.rs
  - apps/client/src/device_login/vault_secret_service.rs
  - apps/client/src/features/0014-container-tree/protocol.rs
  - apps/client/src/features/local-reference-preferences/settings_actions.rs
  - apps/client/src/native_entry.rs
  - apps/client/src/native_entry/admitted.rs
  - apps/client/src/native_entry/authorize.rs
  - apps/client/src/native_entry/tests.rs
  - apps/client/src/native_entry/topology.rs
  - apps/client/src/reentry.rs
  - crates/client-ui/src/features/0014-container-tree/state.rs
  - docs/agents/tasks/archive/CRV-5.md
  - apps/client/src/device_login/revocation_intent.rs
  - apps/client/src/device_login/vault.rs
  - apps/client/src/device_login/vault_windows.rs
  - crates/client-ui/src/components/localization/locales/de.json
  - crates/client-ui/src/components/localization/locales/en.json
  - crates/client-ui/src/components/localization/locales/es.json
  - crates/client-ui/src/components/localization/locales/pl.json
  - crates/client-ui/src/components/localization/locales/pt.json
  - crates/client-ui/src/components/localization/locales/sv.json
```

## Result

- A window keeps its saved position across a game window resize, login or channel change.
- Options OK closes after a graphics engine change or a new impact record.
- A closed Containers widget opens again for a container, a corpse or the Inventory button.
- Quick login enters the last World and Channel; if they or the character are gone, the normal
  choosers appear without a second sign-in. A file saved before this change has no World, so the
  topology chooser appears once, as before.

Round 2 (review findings and small client P2 findings):

- A reopened container or corpse opens the Containers widget; a failed quick entry shows the chooser;
  a typed World wins over the saved one. The layout is written only when the widget was closed.
- Sign-out, web link, World names, outfit choice, toolbar manager scroll and boss slots findings.
- A failed remembered login goes to the browser, except when the Platform throttles it (429);
  an unreadable vault keeps the stored item; remembering is offered only when removal can be proven; the last entry is saved without a device
  attempt.
- A headless entry takes the only Channel of its World, a Channel switch keeps its character, and
  reconnect honours "optimise connection".

## Open gaps

- No test covers a saved closed Containers flag staying closed across a login.
- No test covers the reconnect route. The unreadable-vault test is not red on Linux (the change is
  in the non-Linux branch), and Cancel with an unreadable vault is non-Linux code with no test.
- Skipped: crash log redaction per line (needs a design decision; per line is weaker for multiline
  records); second pending crash report (a test pins the refusal, delivery reads one fixed name,
  Windows-only caller); `config.rs` findings (one not real, one taste); confirm-logout off with a
  stalled logout (`controls.rs` belongs to CRV-3).

## Validation

- Red run (tests only, `32dbbdd38e`): 5 of the new cases failed, the option-off case passed.
- Focused run (`696dece260`): 549 passed, 1 failed (`close_flushes_unsettled_dock`: the new code
  marked the dock layout changed every frame); repaired (`37d892708e`), `hud_panes` cases rerun: 32
  passed, 0 failed.
- Round 2: nothing after `37d892708e` has been built or run; only `cargo fmt --all --check` and
  `git diff --check` pass. CI runs it on the merged package.

## Review and merge

No PR from this branch; review and merge are with the lead.
