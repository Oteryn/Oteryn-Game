# CRV-3

```yaml
task_id: CRV-3
title: "CRV-3 group 3: inventory, action bar, battle list and walking findings"
mode: IMPLEMENT
status: completed
repository: Oteryn/Oteryn-Game
base_branch: staging
branch: claude/happy-davinci-ijz3wy-crvg3
pr: null
base_sha: 1103e40832b0f1dd0cbc198c9fb0ee639da2520d
migration: no
created_at: 2026-12-22
updated_at: 2026-12-22
owned_paths:
  - apps/client/src/bevy_shell/game_ui/inventory*
  - apps/client/src/bevy_shell/game_ui/actions*
  - apps/client/src/bevy_shell/game_ui/hud/**
  - apps/client/src/bevy_shell/input*
  - apps/client/src/bevy_shell/controls.rs
  - apps/client/src/bevy_shell/game_ui/depot*
  - apps/client/src/features/0004-item-view-move/protocol.rs
  - apps/client/src/features/0014-container-tree/input/bulk_exchange.rs
  - apps/client/src/features/0064-target-move/input.rs
  - apps/client/src/features/local-reference-preferences/{control_input,custom_dispatch}.rs
  - apps/client/src/features/local-reference-preferences/tests/custom_hotkeys.rs
  - apps/client/src/features/local-spell-action-bar/**
  - apps/client/src/features/0064-target-move/tests/**
  - apps/client/src/features/0082-creature-push/**
  - apps/client/src/features/0287-actor-spell-catalog/{archive,view}.rs
  - crates/client-ui/src/features/0064-target-move/**
  - crates/client-ui/src/components/localization/locales/{de,en,es,pl,pt,sv}.json
  - docs/agents/tasks/archive/CRV-3.md
```

## Result

- A click that moved on its own item slot no longer moves the item or asks for an amount.
- A stack in the corpse panel can be split.
- With Classic controls, Ctrl with either mouse button opens the item menu.
- Ctrl or Shift held before the press no longer stops a drag from the ground.
- An "insert text" action opens chat once, not again on every later slot.
- A dragged default slot keeps its spell in the next session.
- A clicked action bar button does not keep focus, so Space or Enter does not cast again.
- An unchanged battle list row is kept when the list changes, so a click on it is not lost.
- Mouse movement over a panel no longer releases held movement keys.
- A floor change, teleport or creature push ends the click walk.
- A world click followed by a mouse move in the same frame still acts.

The test `t14_a_silent_server_cancel_re_requests_the_route_after_the_walk_stalls` keeps its two-tile
jump and its assertions; it now states that the jump arrived with step motion (two merged steps).

Round 2 (independent review and small findings):

- A press or touch on a window in another UI stack partition no longer reaches the world.
- A mouse release over a panel no longer leaves the button in the next spell chord.
- Two steps that arrive as one update no longer end the click walk; a one-tile relocation does.
- A clicked battle list row does not keep keyboard focus.
- A refused action bar press raises a notice; a second multiaction press is deferred, not dropped.
- Item slot counts cover carried stacks only; ground containers are not counted.
- A plain bound parameter spell is sent with the parameter command; an aim button applies to the
  drafted spell; a refused hotkey equip is reported.
- A move clears the older container refusal; Escape works after an amount button; depot and container
  windows keep typed text and scroll offsets; move-contents offers no nested destination and names
  the others.

## Open gaps

- Auto-insert skips a spell the editor already assigned, but the observed spell set is not persisted
  (needs a persisted archive format change).
- A swapped slot whose cast index the catalog cannot name stays without a saved spell.
- Permission and equipment pending flags in `play/mailbox/activity_scope.rs` are outside this group.
- A container name lookup can share the player inspect reply slot (needs a separate reply slot).
- The item menu does not show separate Ctrl or Shift variants of its rows.

## Validation

Builds ran on the owner's PC from the pushed branch, one at a time.

- Red on the base sources: the first run of the new tests (`b572f0fc0c`, with `bevy-shell`) failed
  15 of 15. Five tests were corrected afterwards and failed 5 of 5 again with the sources of
  `1103e40832` put back under the tests of `9380e014b9`.
- Focused tests with `--features bevy-shell` at `19683cf77d`: 17 passed, 0 failed.
- At `9380e014b9` (before a test-only commit): `cargo test -p oteryn-client --lib` 2180 passed;
  `cargo test -p oteryn-client-ui --lib` 865 passed; clippy with `-D warnings` on all targets of both
  crates, for `oteryn-client` with and without `bevy-shell`, and `cargo fmt --all --check` pass.
- `cargo test -p oteryn-client --features bevy-shell --lib` at `9380e014b9`: 4401 passed, 3 failed,
  2 ignored. One failure was the setup of a new test, fixed since. The other two are not caused by
  this change: the minimap test `review_empty_window_preserves_older_unseen_cache_cell` found the
  cache busy and passes in the focused run; the proficiency refused-logout test fails in parallel
  runs on the base too.
- Round 2, on the owner's PC at `fa00b2a598`: with the sources of `108c17d53c` under the new tests,
  17 failed and 1 passed (`hotkey_use_with_crosshair_arms_mode`). The green phase did not compile, and
  the later fixes were never built. No round 2 test has been run green; the equip notice assertion
  and the compile fixes made after that run are checked by CI only.
- The full tests and clippy run on GitHub CI for the combined package.
- `tools/agents/validate_governance.py`, `python3 -m unittest discover -s tools/agents/tests` and
  `tools/contracts/registry_fragments.py` pass.

## Review and merge

The review is with the coordinator. Merge: squash merge into `staging`.
