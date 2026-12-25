# CRV-2

```yaml
task_id: CRV-2
title: "CRV-2: fix the house, store, market, analyser and gem findings of the client review"
mode: IMPLEMENT
status: completed
repository: Oteryn/Oteryn-Game
base_branch: staging
branch: claude/happy-davinci-ijz3wy-crvg2
pr: null
base_sha: 1103e40832b0f1dd0cbc198c9fb0ee639da2520d
migration: no
created_at: 2026-12-22
updated_at: 2026-12-22
owned_paths:
  - apps/client/src/bevy_shell/game_ui/feature_dialogs/tests/house_access.rs
  - apps/client/src/bevy_shell/game_ui/feature_dialogs/tests/house_access/**
  - apps/client/src/bevy_shell/game_ui/houses.rs
  - apps/client/src/bevy_shell/game_ui/market/**
  - apps/client/src/bevy_shell/game_ui/store.rs
  - apps/client/src/bevy_shell/game_ui/store/**
  - apps/client/src/bevy_shell/game_ui/wheel/tests.rs
  - apps/client/src/features/0010-analyser/**
  - apps/client/src/features/0049-house/**
  - apps/client/src/features/0063-market/**
  - apps/client/src/features/0081-npc-shop/**
  - apps/client/src/features/0148-wheel-allocation/**
  - crates/client-ui/src/components/localization/locales/**
  - crates/client-ui/src/features/0049-house/**
  - crates/client-ui/src/features/0063-market/**
  - crates/client-ui/src/features/0148-wheel-allocation/**
  - docs/agents/tasks/archive/CRV-2.md
```

## Result

- House list: a sort, or a reply that puts another house at the typed row, clears the row and
  CONFIRM; a bid names the house chosen afterwards.
- A loaded access list stays with its house: a sort, a reload or another typed row clears the
  members, guild rules, CONFIRM and the snapshot, and a save on another house is refused.
- House ownership actions read only the terms they send, not a loaded access list.
- Hireling hire: the player chooses Male (1) or Female (2); without a choice nothing can be bought.
- Market offers use the item whose offers are open, whatever the catalogue page or filter shows.
  Choosing Sell for an item outside the page loads its depot stock; a blocked sale says why.
- Party split: extra costs and exclusions survive a price update of a server-valued hunt.
- Gem review: an expired review closes once and is not quoted again; a new review clears
  the expiry notice.
- The market offer side buttons use the player's language, as the stock hint does.

## Open gaps

- Without the party interval capability a price update still clears the party rows, as before.
- A member list typed by hand, not loaded, stays when the player types another row; a sort or a
  reload that moves the row clears it.
- `apps/client/src/features/0195-weapon-proficiency/tests/options_forget.rs`: fails on the base
  commit too, in 4 of 4 filtered runs; likely parallel tests sharing one receipt store. Not changed.

## Validation

- New tests before the fixes: 7 failed, 2 guards passed; after them: 9 passed.
- Review follow-up tests on the code before the follow-up: 3 failed; after it: 3 passed.
- `cargo test --locked -p oteryn-client-ui --quiet`: pass
- `cargo test --locked -p oteryn-client --features bevy-shell --lib --quiet`: 4399 passed, 1 failed
  (the base failure named above), 2 ignored
- `cargo clippy --locked -p oteryn-client -p oteryn-client-ui --all-targets --quiet -- -D warnings`: pass
- `cargo clippy --locked -p oteryn-client --features bevy-shell --all-targets --quiet -- -D warnings`: pass
- `cargo run --locked -p oteryn-architecture-check -- workspace .`: pass
- `cargo fmt --all --check`: pass
- `python3 tools/agents/validate_governance.py`: pass
- `python3 -m unittest discover -s tools/agents/tests`: 303 passed
- PostgreSQL cases: not run; no SQL or server code changed.

## Review and merge

An independent review of `6fec63a449` found no P0 or P1; its three smaller findings are fixed. The delta review
of `b7f351e1e4` found one narrow P2 (a refused list load can leave an empty list with CONFIRM typed), which goes
to the grouped P2/P3 PR. Merge: squash merge into `staging`, by the coordinator.
