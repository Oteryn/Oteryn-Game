# CRV-10

```yaml
task_id: CRV-10
title: "CRV-10: fix the small store, house and wheel findings of the client review"
mode: IMPLEMENT
status: completed
repository: Oteryn/Oteryn-Game
base_branch: staging
branch: claude/happy-davinci-ijz3wy-crvg10
pr: null
base_sha: cada44713e321dee2549c6d25456c6168c437ea0
migration: no
created_at: 2026-12-22
updated_at: 2026-12-22
owned_paths:
  - apps/client/src/bevy_shell/game_ui/feature_dialogs/tests/house_access/sorting.rs
  - apps/client/src/bevy_shell/game_ui/houses.rs
  - apps/client/src/bevy_shell/game_ui/store.rs
  - apps/client/src/bevy_shell/game_ui/store/**
  - apps/client/src/bevy_shell/game_ui/wheel.rs
  - apps/client/src/bevy_shell/game_ui/wheel/**
  - apps/client/src/features/0049-house/**
  - apps/client/src/features/0148-wheel-allocation/**
  - apps/client/src/features/0154-store/**
  - crates/client-ui/src/components/localization/locales/**
  - crates/client-ui/src/features/0049-house/**
  - crates/client-ui/src/features/0148-wheel-allocation/**
  - crates/client-ui/src/features/0154-store/**
  - docs/agents/tasks/archive/CRV-10.md
```

## Result

- After a purchase the Store reads the shown page again and keeps the bought product selected by its
  offer key. When the reply lacks that offer, nothing is selected and nothing can be bought.
- The coin balance is read again after a coin purchase, a paid but undelivered purchase, an answered
  hireling choice, a completed gift and a coin checkout, also one that ends during another request.
  A locked purchase keeps its exact bytes and its quote.
- A left or closed Purchase history does not come back at the next opening.
- The Character Name Change tab loads its own offer and buys the checked name; Products then shows
  the earlier category and search again.
- A search from Store Home looks through all products. Sorting Home without a search still sorts the
  recent offers.
- Details typed for one product are cleared when another product is selected.
- Buttons that would do nothing are disabled: the payment switch of a product that tokens cannot
  buy, and Store, history and gift buttons while a Store or gift request runs.
- A balance read keeps the chosen token payment; when tokens no longer pay, nothing is selected.
- A Store closed during the name lookup reads its products again.
- A purchase result leaves the window with the player's next choice, and a background read keeps an
  earlier message.
- A new purchase that cannot be retained was never sent and is released. A sent purchase stays
  locked. A receipt file that cannot be read is kept and blocks a new purchase.
- A purchase result is applied after an abandoned Store Inbox read.
- House: a saved member list can be followed by a guild list without a reload; a failed background
  reload keeps the accepted bid message; CONFIRM typed while a list loads is dropped, also on a
  refusal; the House sale actions with terms have names.
- Wheel: the preview counts gems in every vessel slot; modifiers 96 to 113 have names; a reshape
  choice waits for unsaved points; a confirmed change reads Gift of Life again; the reshape hint
  survives its refresh; a typed field keeps the keyboard.

## Open gaps

- A refused purchase without a result code and a refused gift keep their lock: the server can still
  settle them, so a release could buy or send twice. Retry uses the same bytes.
- `apps/client/src/features/0579-familiar-appearance/protocol.rs` (familiar pending after a refused
  logout) and `apps/client/src/features/0049-house/input/exchange.rs`: in the open PR #4138.
- The satellite map of the houses is size M and not part of this task.
- Labels of modifiers 82 and 83 differ from `gems.json`; an existing test states that this is
  intended. Not changed.

## Validation

- `cargo fmt --all --check`: clean.
- Not run before the push: none of the 31 `crv10_` tests was seen red or green, and nothing was
  compiled. The queued local run was ended when the owner moved all tests to GitHub CI. The commits
  are split into tests first and fixes second, so a red run is still possible on the first one.

## Review and merge

Merge: squash merge into `staging`, by the coordinator.
